#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Moving an entry with its media (R6, DEC-35, 01 §5.1; 04 M8).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bytes::Bytes;
use engine::relocate::{
    EntryFile, Failed, MoveError, Moved, Place, Plan, Shows, Site, copy, plan, references, run,
};
use futures::stream::BoxStream;
use model::{EntryId, EntryPath};
use serde_json::{Value, json};
use store::{Change, ETag, Key, LocalFs, Meta, Object, Precondition, Store};

/// A workspace of files, and what its entries show.
struct Fixture {
    dir: tempfile::TempDir,
    store: Failing,
    /// Entry file → its model; `None` for an entry with errors.
    entries: BTreeMap<String, Option<Value>>,
    default_image: Option<String>,
    unsure: bool,
}

/// A `LocalFs` whose `fail_at`-th write or delete fails (0: none): before it
/// does anything, or with `after` when it is done, as when the folder can't
/// be synced. With `blind` nothing can be looked up from then on.
struct Failing {
    inner: LocalFs,
    calls: AtomicUsize,
    fail_at: AtomicUsize,
    after: AtomicBool,
    blind: AtomicBool,
}

impl Failing {
    async fn step<T>(
        &self,
        key: &Key,
        step: impl Future<Output = store::Result<T>>,
    ) -> store::Result<T> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let fails = n == self.fail_at.load(Ordering::SeqCst);
        if !fails || self.after.load(Ordering::SeqCst) {
            let done = step.await;
            if !fails {
                return done;
            }
        }
        Err(store::Error::Symlink { key: key.clone() })
    }
}

#[async_trait::async_trait]
impl Store for Failing {
    async fn get(&self, key: &Key) -> store::Result<Option<Object>> {
        self.inner.get(key).await
    }
    async fn head(&self, key: &Key) -> store::Result<Option<Meta>> {
        let n = self.calls.load(Ordering::SeqCst);
        if self.blind.load(Ordering::SeqCst) && n >= self.fail_at.load(Ordering::SeqCst) {
            return Err(store::Error::Symlink { key: key.clone() });
        }
        self.inner.head(key).await
    }
    async fn put(&self, key: &Key, body: Bytes, pre: Precondition) -> store::Result<ETag> {
        self.step(key, self.inner.put(key, body, pre)).await
    }
    async fn delete(&self, key: &Key, pre: Precondition) -> store::Result<()> {
        self.step(key, self.inner.delete(key, pre)).await
    }
    async fn list(&self, prefix: &Key) -> store::Result<Vec<Meta>> {
        self.inner.list(prefix).await
    }
    fn watch(&self, prefix: &Key) -> BoxStream<'static, Change> {
        self.inner.watch(prefix)
    }
}

fn key(path: &str) -> Key {
    Key::parse(&format!("workspace/_source/{path}")).unwrap()
}

/// A model with these pictures in its body.
fn shows(pictures: &[&str]) -> Value {
    let body: Vec<Value> = pictures
        .iter()
        .map(|src| json!({"type": "picture", "src": src, "alt": "", "ann": []}))
        .collect();
    json!({"front_matter": "id = \"e\"", "title": [], "body": body, "excerpts": null})
}

fn names(files: &BTreeMap<String, String>) -> Vec<&str> {
    files.keys().map(String::as_str).collect()
}

fn post(path: &str) -> Place {
    Place::Address(EntryPath::parse(path).unwrap())
}

fn draft(id: &str) -> Place {
    Place::Draft(EntryId::parse(id).unwrap())
}

impl Fixture {
    /// `entries` below `_source/` with their models (their file holds
    /// `text`), and `files` with their bytes.
    async fn new(entries: &[(&str, Option<Value>)], files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let inner = LocalFs::open(dir.path().join("data")).unwrap();
        let mut texts: Vec<(&str, &str)> = files.to_vec();
        texts.extend(entries.iter().map(|(f, _)| (*f, "text with fig.png")));
        for (path, text) in texts {
            inner
                .put(
                    &key(path),
                    Bytes::copy_from_slice(text.as_bytes()),
                    Precondition::None,
                )
                .await
                .unwrap();
        }
        Self {
            dir,
            store: Failing {
                inner,
                calls: AtomicUsize::new(0),
                fail_at: AtomicUsize::new(0),
                after: AtomicBool::new(false),
                blind: AtomicBool::new(false),
            },
            entries: entries
                .iter()
                .map(|(f, m)| (format!("_source/{f}"), m.clone()))
                .collect(),
            default_image: None,
            unsure: false,
        }
    }

    /// Every file below `_source/`, with its text.
    async fn files(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for ns in ["workspace", "state"] {
            for m in self
                .store
                .inner
                .list(&Key::parse(ns).unwrap())
                .await
                .unwrap()
            {
                let body = self.store.inner.get(&m.key).await.unwrap().unwrap().body;
                let path = m.key.as_str();
                out.insert(
                    path.strip_prefix("workspace/_source/")
                        .unwrap_or(path)
                        .to_owned(),
                    String::from_utf8(body.to_vec()).unwrap(),
                );
            }
        }
        out
    }

    async fn plan(&self, from: &str, to: &Place) -> Result<Plan, MoveError> {
        let from = format!("_source/{from}");
        let refs: BTreeMap<&String, Option<BTreeSet<String>>> = self
            .entries
            .iter()
            .map(|(f, m)| (f, m.as_ref().map(references)))
            .collect();
        let entry = |f: &'_ String| -> Shows<'_> {
            let (file, references) = refs.get_key_value(f).unwrap();
            Shows {
                file,
                source: "text with fig.png",
                references: references.as_ref(),
            }
        };
        let others: Vec<Shows<'_>> = self
            .entries
            .keys()
            .filter(|f| **f != from)
            .map(entry)
            .collect();
        let all = self.files().await;
        let all: Vec<String> = all.keys().map(|f| format!("_source/{f}")).collect();
        let files: BTreeSet<&str> = all
            .iter()
            .filter(|f| !self.entries.contains_key(*f))
            .map(String::as_str)
            .collect();
        plan(
            &self.store,
            entry(&from),
            None,
            to,
            Site {
                files: &files,
                others: &others,
                default_image: self.default_image.as_deref(),
                unsure: self.unsure,
            },
        )
        .await
    }

    /// Plans and runs the move; the entry's new text is `moved`.
    async fn go(&self, from: &str, to: &Place) -> Result<(Plan, Moved), Failed> {
        let plan = self.plan(from, to).await?;
        let from = key(from);
        let etag = self.store.head(&from).await.unwrap().unwrap().etag.unwrap();
        let entry = EntryFile {
            from,
            etag,
            to: to.entry().unwrap(),
            text: Bytes::from_static(b"moved"),
        };
        let media = plan.media.clone();
        Ok((plan, run(&self.store, entry, media).await?))
    }
}

/// `files` as a map.
fn want(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
        .collect()
}

/// R6, DEC-35: the pictures the entry shows, its header's `image` and its
/// excerpts' files move with it, subfolders and all; other files stay.
#[tokio::test]
async fn r6_media_move_with_the_entry() {
    let mut model = shows(&["fig.png", "img/a%20b.png#x", "https://example.org/x.png"]);
    model["title"] = json!([{"type": "image", "src": "t.png", "alt": ""}]);
    model["notes"] = json!({"n": [{"type": "image", "src": "n.png", "alt": ""}]});
    model["front_matter"] = json!("id = \"e\"\nimage = \"cover.jpg\"");
    model["excerpts"] =
        json!("[q]\nmedia = [{src = \"s\", choice = \"copy\", file = \"q/ex.png\"}]\n");
    let f = Fixture::new(
        &[("blog/a.md", Some(model)), ("blog/b.md", Some(shows(&[])))],
        &[
            ("blog/fig.png", "1"),
            ("blog/img/a b.png", "2"),
            ("blog/t.png", "3"),
            ("blog/n.png", "4"),
            ("blog/cover.jpg", "5"),
            ("blog/q/ex.png", "6"),
            ("blog/other.png", "7"),
        ],
    )
    .await;
    let (plan, moved) = f.go("blog/a.md", &post("notes/x/a")).await.unwrap();
    assert!(plan.renamed.is_empty());
    assert!(moved.left.is_empty());
    assert_eq!(
        f.files().await,
        want(&[
            ("blog/b.md", "text with fig.png"),
            ("blog/other.png", "7"),
            ("notes/x/a.md", "moved"),
            ("notes/x/cover.jpg", "5"),
            ("notes/x/fig.png", "1"),
            ("notes/x/img/a b.png", "2"),
            ("notes/x/n.png", "4"),
            ("notes/x/q/ex.png", "6"),
            ("notes/x/t.png", "3"),
        ])
    );
}

/// DEC-35: within one folder nothing moves but the entry.
#[tokio::test]
async fn r6_media_stay_when_the_folder_does() {
    let f = Fixture::new(
        &[("blog/a.md", Some(shows(&["fig.png"])))],
        &[("blog/fig.png", "1")],
    )
    .await;
    f.go("blog/a.md", &post("blog/b")).await.unwrap();
    assert_eq!(
        f.files().await,
        want(&[("blog/b.md", "moved"), ("blog/fig.png", "1")])
    );
}

/// 01 §5.1: a file another entry shows is copied instead, a draft's and an
/// entry's with errors included.
#[tokio::test]
async fn r6_shared_media_are_copied() {
    let both = |other: (&'static str, Option<Value>)| async move {
        let f = Fixture::new(
            &[("blog/a.md", Some(shows(&["img/fig.png"]))), other],
            &[("blog/img/fig.png", "1")],
        )
        .await;
        f.go("blog/a.md", &post("x/a")).await.unwrap();
        let files = f.files().await;
        assert_eq!(files.get("x/img/fig.png").unwrap(), "1");
        files.contains_key("blog/img/fig.png")
    };
    assert!(both(("blog/b.md", Some(shows(&["./img/fig%2Epng?v"])))).await);
    assert!(both(("blog/b.md", Some(shows(&["img/Fig.png"])))).await);
    assert!(both(("blog/img/b.md", Some(shows(&["fig.png"])))).await);
    assert!(both(("blog/b.md", None)).await);
    // Not theirs: another file of the name, another folder.
    assert!(!both(("blog/b.md", Some(shows(&["fig.png"])))).await);
    assert!(!both(("notes/b.md", None)).await);
    // A top-level entry can't show a file in a folder (DEC-20 L5).
    assert!(!both(("b.md", Some(shows(&["blog/img/fig.png"])))).await);
    assert!(!both(("b.md", None)).await);
}

/// DEC-20 D10: the site's default image stays where the config names it.
#[tokio::test]
async fn r6_default_image_is_copied() {
    let mut f = Fixture::new(
        &[("a.md", Some(shows(&["cover.png"])))],
        &[("cover.png", "1"), ("_site/config.toml", "c")],
    )
    .await;
    f.default_image = Some("_source/cover.png".to_owned());
    f.go("a.md", &post("blog/a")).await.unwrap();
    assert_eq!(
        f.files().await,
        want(&[
            ("_site/config.toml", "c"),
            ("blog/a.md", "moved"),
            ("blog/cover.png", "1"),
            ("cover.png", "1"),
        ])
    );
}

/// 01 §5.1, 04 M8: another file with the name stays as it is; the moved one
/// gets a number, and the entry's addresses for it follow, each written as
/// before (a query or fragment stays).
#[tokio::test]
async fn r6_clash_gets_a_number_and_references_follow() {
    let mut model = shows(&["fig.png", "./fig.png#x", "a%20b.png", "ok.png"]);
    model["front_matter"] = json!("id = \"e\" # mine\nimage = \"fig.png\"");
    model["excerpts"] =
        json!("[q]\n# kept\nmedia = [{src = \"s\", choice = \"copy\", file = \"fig.png\"}]\n");
    let f = Fixture::new(
        &[("blog/a.md", Some(model.clone()))],
        &[
            ("blog/fig.png", "mine"),
            ("blog/a b.png", "mine 2"),
            ("blog/ok.png", "3"),
            ("x/fig.png", "theirs"),
            ("x/fig-2.png", "theirs 2"),
            ("x/a b.png", "theirs 3"),
        ],
    )
    .await;
    let (plan, _) = f.go("blog/a.md", &post("x/a")).await.unwrap();
    plan.rewrite(&mut model).unwrap();
    let srcs: Vec<&str> = model["body"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["src"].as_str().unwrap())
        .collect();
    assert_eq!(srcs, ["fig-3.png", "fig-3.png#x", "a%20b-2.png", "ok.png"]);
    assert_eq!(
        model["front_matter"],
        "id = \"e\" # mine\nimage = \"fig-3.png\""
    );
    assert_eq!(
        model["excerpts"],
        "[q]\n# kept\nmedia = [{src = \"s\", choice = \"copy\", file = \"fig-3.png\"}]\n"
    );
    let files = f.files().await;
    assert_eq!(files["x/fig.png"], "theirs");
    assert_eq!(files["x/fig-2.png"], "theirs 2");
    assert_eq!(files["x/a b.png"], "theirs 3");
    assert_eq!(files["x/fig-3.png"], "mine");
    assert_eq!(files["x/a b-2.png"], "mine 2");
    assert!(!files.contains_key("blog/fig.png"));
}

/// 01 §5.1: the same file under the same name is used as it is.
#[tokio::test]
async fn r6_same_file_is_reused() {
    let f = Fixture::new(
        &[("blog/a.md", Some(shows(&["fig.png"])))],
        &[("blog/fig.png", "same"), ("x/fig.png", "same")],
    )
    .await;
    let (plan, _) = f.go("blog/a.md", &post("x/a")).await.unwrap();
    assert!(plan.renamed.is_empty());
    assert_eq!(
        f.files().await,
        want(&[("x/a.md", "moved"), ("x/fig.png", "same")])
    );
}

/// 04 M8: a name that differs only in case is taken too, on every system,
/// and so is a subfolder's.
#[tokio::test]
async fn m8_case_twin_is_a_clash() {
    let f = Fixture::new(
        &[("blog/a.md", Some(shows(&["fig.png", "img/b.png"])))],
        &[
            ("blog/fig.png", "mine"),
            ("blog/img/b.png", "mine 2"),
            ("x/Fig.png", "theirs"),
            ("x/IMG/c.png", "theirs 2"),
        ],
    )
    .await;
    let (plan, _) = f.go("blog/a.md", &post("x/a")).await.unwrap();
    assert_eq!(
        plan.renamed,
        BTreeMap::from([
            ("fig.png".to_owned(), "fig-2.png".to_owned()),
            ("img/b.png".to_owned(), "b.png".to_owned()),
        ])
    );
    let files = f.files().await;
    assert_eq!(files["x/Fig.png"], "theirs");
    assert_eq!(files["x/fig-2.png"], "mine");
    assert_eq!(files["x/b.png"], "mine 2");
}

/// DEC-20 L5: a top-level entry shows only files right beside it, so files
/// of a subfolder move up, with a number when two have one name.
#[tokio::test]
async fn l5_media_move_up_beside_a_top_level_entry() {
    let f = Fixture::new(
        &[("blog/a.md", Some(shows(&["img/f.png", "f.png", "_u.png"])))],
        &[
            ("blog/img/f.png", "1"),
            ("blog/f.png", "2"),
            ("blog/_u.png", "3"),
        ],
    )
    .await;
    let (plan, _) = f.go("blog/a.md", &post("a")).await.unwrap();
    assert_eq!(
        plan.renamed,
        BTreeMap::from([
            ("_u.png".to_owned(), "u.png".to_owned()),
            ("img/f.png".to_owned(), "f-2.png".to_owned()),
        ])
    );
    assert_eq!(
        f.files().await,
        want(&[
            ("a.md", "moved"),
            ("f-2.png", "1"),
            ("f.png", "2"),
            ("u.png", "3"),
        ])
    );
}

/// DEC-35: at the first publish every file of the draft's folder moves to
/// the address, except a Markdown file, which would become an entry there
/// and be published (04 M12(a), T6.9), and hidden files.
#[tokio::test]
async fn dec35_first_publish_moves_a_draft() {
    let f = Fixture::new(
        &[("_drafts/e/entry.md", Some(shows(&["fig.png"])))],
        &[
            ("_drafts/e/fig.png", "1"),
            ("_drafts/e/img/unused.png", "2"),
            ("_drafts/e/private.md", "3"),
            ("_drafts/e/img/more.MD", "4"),
            ("_drafts/e/.hidden", "5"),
            ("_drafts/ee/fig.png", "6"),
        ],
    )
    .await;
    f.go("_drafts/e/entry.md", &post("blog/a")).await.unwrap();
    assert_eq!(
        f.files().await,
        want(&[
            ("_drafts/e/.hidden", "5"),
            ("_drafts/e/img/more.MD", "4"),
            ("_drafts/e/private.md", "3"),
            ("_drafts/ee/fig.png", "6"),
            ("blog/a.md", "moved"),
            ("blog/fig.png", "1"),
            ("blog/img/unused.png", "2"),
        ])
    );
}

/// DEC-35: Unpublish takes an entry and its media to the draft's folder,
/// Delete to the kept entries. A draft takes all its files there.
#[tokio::test]
async fn dec35_to_a_draft_folder_and_to_the_kept_entries() {
    let f = Fixture::new(
        &[("a.md", Some(shows(&["fig.png"])))],
        &[("fig.png", "1"), ("other.png", "2")],
    )
    .await;
    f.go("a.md", &draft("e")).await.unwrap();
    assert_eq!(
        f.files().await,
        want(&[
            ("_drafts/e/entry.md", "moved"),
            ("_drafts/e/fig.png", "1"),
            ("other.png", "2"),
        ])
    );
    let f = Fixture::new(
        &[("_drafts/e/entry.md", None)],
        &[("_drafts/e/n.md", "1"), ("_drafts/e/img/x.png", "2")],
    )
    .await;
    let kept = Place::Kept(Key::parse("state/deleted/e/files").unwrap());
    f.go("_drafts/e/entry.md", &kept).await.unwrap();
    assert_eq!(
        f.files().await,
        want(&[
            ("state/deleted/e/files/entry.md", "moved"),
            ("state/deleted/e/files/img/x.png", "2"),
            ("state/deleted/e/files/n.md", "1"),
        ])
    );
}

/// D13, DEC-35: an entry comes back from the kept ones with all its files.
/// A file that is in the draft's folder now stays, and the entry's own gets
/// a number.
#[tokio::test]
async fn d13_back_from_the_kept_entries() {
    let f = Fixture::new(&[], &[("_drafts/e/fig.png", "newer")]).await;
    let folder = Key::parse("state/deleted/e/1/files").unwrap();
    for (name, text) in [("entry.md", "text"), ("fig.png", "1"), ("img/x.png", "2")] {
        let key = Key::parse(&format!("{}/{name}", folder.as_str())).unwrap();
        f.store
            .inner
            .put(
                &key,
                Bytes::from_static(text.as_bytes()),
                Precondition::None,
            )
            .await
            .unwrap();
    }
    let refs = references(&shows(&["fig.png", "img/x.png"]));
    let names = ["fig.png", "img/x.png"].map(|n| format!("_source/_drafts/e/{n}"));
    let to = draft("e");
    let plan = plan(
        &f.store,
        Shows {
            file: "_source/_drafts/e/entry.md",
            source: "text",
            references: Some(&refs),
        },
        Some(&folder),
        &to,
        Site {
            files: &names.iter().map(String::as_str).collect(),
            others: &[],
            default_image: None,
            unsure: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        plan.renamed,
        BTreeMap::from([("fig.png".to_owned(), "fig-2.png".to_owned())])
    );
    let from = Key::parse("state/deleted/e/1/files/entry.md").unwrap();
    let entry = EntryFile {
        etag: f.store.head(&from).await.unwrap().unwrap().etag.unwrap(),
        from,
        to: to.entry().unwrap(),
        text: Bytes::from_static(b"moved"),
    };
    run(&f.store, entry, plan.media).await.unwrap();
    assert_eq!(
        f.files().await,
        want(&[
            ("_drafts/e/entry.md", "moved"),
            ("_drafts/e/fig-2.png", "1"),
            ("_drafts/e/fig.png", "newer"),
            ("_drafts/e/img/x.png", "2"),
        ])
    );
}

/// An entry with errors: the files its text names are copied and the
/// originals stay; when one needs another name, the move is refused, since
/// the text can't be changed.
#[tokio::test]
async fn r6_entry_with_errors() {
    let f = Fixture::new(
        &[("blog/a.md", None)],
        &[("blog/fig.png", "1"), ("blog/other.png", "2")],
    )
    .await;
    let before = f.files().await;
    f.go("blog/a.md", &draft("e")).await.unwrap();
    let files = f.files().await;
    assert_eq!(files["_drafts/e/fig.png"], "1");
    assert!(files.contains_key("blog/fig.png"));
    assert!(!files.contains_key("_drafts/e/other.png"));
    assert_eq!(files.len(), before.len() + 1);

    let f = Fixture::new(
        &[("blog/a.md", None)],
        &[("blog/fig.png", "1"), ("x/fig.png", "2")],
    )
    .await;
    let before = f.files().await;
    let e = f.go("blog/a.md", &post("x/a")).await.unwrap_err();
    assert!(matches!(e.why, MoveError::Unreadable(_)), "{e:?}");
    assert_eq!(f.files().await, before);
}

/// R6: a store that fails at each step in turn. Until the old entry is
/// deleted, everything is as before; after it, the entry is whole at its
/// new place, and an old file that couldn't be deleted is named.
#[tokio::test]
async fn r6_failed_move_leaves_everything() {
    let entries = [("blog/a.md", Some(shows(&["f.png", "g.png"])))];
    let files = [("blog/f.png", "1"), ("blog/g.png", "2")];
    // Two copies, the entry, its deletion, two deletions.
    for step in 1..=6 {
        let f = Fixture::new(&entries, &files).await;
        let before = f.files().await;
        f.store.fail_at.store(step, Ordering::SeqCst);
        let r = f.go("blog/a.md", &post("x/a")).await;
        let after = f.files().await;
        if step <= 4 {
            let e = r.unwrap_err();
            assert!(matches!(e.why, MoveError::Store(_)), "{step}: {e:?}");
            assert!(e.left.is_empty(), "{step}: {e:?}");
            assert_eq!(after, before, "{step}");
        } else {
            let left = r.unwrap().1.left;
            let kept = if step == 5 {
                "blog/f.png"
            } else {
                "blog/g.png"
            };
            assert_eq!(left, [key(kept)], "{step}");
            assert_eq!(after["x/a.md"], "moved");
            assert_eq!(after["x/f.png"], "1");
            assert_eq!(after["x/g.png"], "2");
            assert!(!after.contains_key("blog/a.md"));
            assert_eq!(after.len(), 4, "{step}");
        }
    }
}

/// 04 M8: a step that is done although the store reports an error, as when
/// the folder can't be synced. Once the original is gone, the copy is the
/// entry and nothing is undone; before that, nothing is left behind.
#[tokio::test]
async fn m8_a_step_that_worked_and_reported_an_error() {
    let entries = [("blog/a.md", Some(shows(&["f.png", "g.png"])))];
    let files = [("blog/f.png", "1"), ("blog/g.png", "2")];
    for step in 1..=6 {
        let f = Fixture::new(&entries, &files).await;
        let before = f.files().await;
        f.store.fail_at.store(step, Ordering::SeqCst);
        f.store.after.store(true, Ordering::SeqCst);
        let r = f.go("blog/a.md", &post("x/a")).await;
        let after = f.files().await;
        if step <= 3 {
            let e = r.unwrap_err();
            assert!(!e.unsure && e.left.is_empty(), "{step}: {e:?}");
            assert_eq!(after, before, "{step}");
        } else {
            assert_eq!(r.unwrap().1.left, [], "{step}");
            assert_eq!(
                after.keys().collect::<Vec<_>>(),
                ["x/a.md", "x/f.png", "x/g.png"],
                "{step}"
            );
        }
    }
}

/// 04 M8: when the store can't say whether the original is gone, the copy
/// stays: it may be the only one.
#[tokio::test]
async fn m8_an_unknown_end_keeps_the_copy() {
    for applied in [false, true] {
        let entries = [("blog/a.md", Some(shows(&["f.png"])))];
        let f = Fixture::new(&entries, &[("blog/f.png", "1")]).await;
        f.store.fail_at.store(3, Ordering::SeqCst); // the old entry's deletion
        f.store.after.store(applied, Ordering::SeqCst);
        f.store.blind.store(true, Ordering::SeqCst);
        let e = f.go("blog/a.md", &post("x/a")).await.unwrap_err();
        assert!(e.unsure);
        assert_eq!(e.left, [key("x/f.png"), key("x/a.md")]);
        let after = f.files().await;
        assert_eq!(after["x/a.md"], "moved");
        assert_eq!(after["x/f.png"], "1");
        assert_eq!(after["blog/f.png"], "1");
        assert_eq!(after.contains_key("blog/a.md"), !applied);
    }
}

/// 04 M8: an original someone else deletes during the move doesn't take the
/// copy with it.
#[tokio::test]
async fn m8_an_original_that_went_away_leaves_the_copy() {
    let f = Fixture::new(&[("blog/a.md", Some(shows(&[])))], &[]).await;
    let from = key("blog/a.md");
    let entry = EntryFile {
        etag: f.store.head(&from).await.unwrap().unwrap().etag.unwrap(),
        from: from.clone(),
        to: key("x/a.md"),
        text: Bytes::from_static(b"moved"),
    };
    let copied = copy(&f.store, entry, vec![]).await.unwrap();
    f.store
        .inner
        .delete(&from, Precondition::None)
        .await
        .unwrap();
    copied.finish(&f.store).await.unwrap();
    assert_eq!(names(&f.files().await), ["x/a.md"]);
}

/// 04 M8: while the config or another entry can't be read, any file may be
/// in use, so each is copied.
#[tokio::test]
async fn m8_unsure_site_keeps_every_original() {
    let entries = [("blog/a.md", Some(shows(&["f.png"])))];
    let mut f = Fixture::new(&entries, &[("blog/f.png", "1")]).await;
    f.unsure = true;
    f.go("blog/a.md", &post("x/a")).await.unwrap();
    assert_eq!(names(&f.files().await), ["blog/f.png", "x/a.md", "x/f.png"]);
}

/// R6, spec §7.6: a module can ask for a file its entry's header names, so
/// such a file goes along, gets its new name in the header, and stays for
/// another entry that names it.
#[tokio::test]
async fn r6_files_named_by_module_keys() {
    let named = |file: &str| {
        json!({"front_matter": format!("id = \"e\"\n[hero]\nbackground = \"{file}\""),
               "title": [], "body": [], "excerpts": null})
    };
    // A text that only equals the name of another kind of file means nothing.
    assert_eq!(references(&named("todo.txt")), BTreeSet::new());
    let entries = [
        ("blog/a.md", Some(named("f.png"))),
        ("blog/b.md", Some(named("both.png"))),
        ("blog/c.md", Some(shows(&["both.png"]))),
    ];
    let files = [
        ("blog/f.png", "1"),
        ("blog/both.png", "2"),
        ("x/f.png", "3"),
    ];
    let f = Fixture::new(&entries, &files).await;
    let (plan, _) = f.go("blog/a.md", &post("x/a")).await.unwrap();
    let mut model = named("f.png");
    plan.rewrite(&mut model).unwrap();
    assert_eq!(model, named("f-2.png"));
    f.go("blog/c.md", &post("x/c")).await.unwrap();
    assert_eq!(
        names(&f.files().await),
        [
            "blog/b.md",
            "blog/both.png",
            "x/a.md",
            "x/both.png",
            "x/c.md",
            "x/f-2.png",
            "x/f.png"
        ]
    );
}

/// 04 M8: no write goes over a newer version, an entry or a file that
/// appeared meanwhile.
#[tokio::test]
async fn m8_different_file_is_never_overwritten() {
    let f = Fixture::new(
        &[("blog/a.md", Some(shows(&["f.png"])))],
        &[("blog/f.png", "1")],
    )
    .await;
    let to = post("x/a");
    let plan = f.plan("blog/a.md", &to).await.unwrap();
    let etag = f.store.head(&key("blog/a.md")).await.unwrap().unwrap().etag;
    let entry = EntryFile {
        from: key("blog/a.md"),
        etag: etag.unwrap(),
        to: to.entry().unwrap(),
        text: Bytes::from_static(b"moved"),
    };
    let put = |path: &'static str, text: &'static str| {
        f.store.inner.put(
            // The test's own edit, whatever is there.
            Box::leak(Box::new(key(path))),
            Bytes::from_static(text.as_bytes()),
            Precondition::None,
        )
    };
    // Another picture took the name after the plan.
    put("x/f.png", "theirs").await.unwrap();
    let before = f.files().await;
    let e = run(&f.store, entry.clone(), plan.media.clone())
        .await
        .unwrap_err();
    assert!(matches!(e.why, MoveError::Changed(_)), "{e:?}");
    assert_eq!(f.files().await, before);
    f.store
        .inner
        .delete(&key("x/f.png"), Precondition::None)
        .await
        .unwrap();
    // Another entry did.
    put("x/a.md", "theirs").await.unwrap();
    let before = f.files().await;
    let e = run(&f.store, entry.clone(), plan.media.clone())
        .await
        .unwrap_err();
    assert!(matches!(e.why, MoveError::Taken), "{e:?}");
    assert_eq!(f.files().await, before);
    f.store
        .inner
        .delete(&key("x/a.md"), Precondition::None)
        .await
        .unwrap();
    // The entry was saved, or the picture changed, since they were read.
    for path in ["blog/a.md", "blog/f.png"] {
        let old = f.files().await[path].clone();
        put(path, "newer").await.unwrap();
        let before = f.files().await;
        let e = run(&f.store, entry.clone(), plan.media.clone())
            .await
            .unwrap_err();
        assert!(matches!(e.why, MoveError::Changed(_)), "{path}: {e:?}");
        assert_eq!(f.files().await, before, "{path}");
        f.store
            .inner
            .put(&key(path), Bytes::from(old), Precondition::None)
            .await
            .unwrap();
    }
    run(&f.store, entry, plan.media).await.unwrap();
}

/// 04 M8: nothing is read or written through a link, wherever it is.
#[cfg(unix)]
#[tokio::test]
async fn m8_linked_media_refused() {
    use std::os::unix::fs::symlink;
    let entries = [("blog/a.md", Some(shows(&["f.png"])))];
    let f = Fixture::new(&entries, &[("blog/f.png", "1")]).await;
    let source = f.dir.path().join("data/workspace/_source");
    let outside = f.dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("secret"), "secret").unwrap();
    // The new folder is a link out of the workspace.
    symlink(&outside, source.join("x")).unwrap();
    let e = f.go("blog/a.md", &post("x/a")).await.unwrap_err();
    assert!(
        matches!(e.why, MoveError::Store(store::Error::Symlink { .. })),
        "{e:?}"
    );
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    // The picture became a link after the plan.
    let to = post("y/a");
    let plan = f.plan("blog/a.md", &to).await.unwrap();
    std::fs::remove_file(source.join("blog/f.png")).unwrap();
    symlink(outside.join("secret"), source.join("blog/f.png")).unwrap();
    let from = key("blog/a.md");
    let entry = EntryFile {
        etag: f.store.head(&from).await.unwrap().unwrap().etag.unwrap(),
        from,
        to: to.entry().unwrap(),
        text: Bytes::from_static(b"moved"),
    };
    let e = run(&f.store, entry, plan.media).await.unwrap_err();
    assert!(
        matches!(e.why, MoveError::Store(store::Error::Symlink { .. })),
        "{e:?}"
    );
    assert!(source.join("blog/a.md").exists());
    assert!(!source.join("y/f.png").exists());
    assert!(!source.join("y/a.md").exists());
}

/// 04 M9: a file too large to publish stops the move before it is read.
#[tokio::test]
async fn m9_huge_media_refused_unread() {
    let entries = [("blog/a.md", Some(shows(&["f.png"])))];
    let f = Fixture::new(&entries, &[("blog/f.png", "1")]).await;
    let big = f.dir.path().join("data/workspace/_source/blog/f.png");
    std::fs::OpenOptions::new()
        .write(true)
        .open(big)
        .unwrap()
        .set_len(engine::media::REFUSE_BYTES)
        .unwrap();
    let e = f.go("blog/a.md", &draft("e")).await;
    // The fixture reads files only to compare them, so only the error here.
    assert!(matches!(e.unwrap_err().why, MoveError::TooLarge(_)));
}
