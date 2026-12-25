//! Moving, unpublishing, deleting and restoring entries through the router
//! (DEC-35; 01 §5.1, §6.1; 02 J3.6, J3.9; D13; 04 M1, M8, T6.9).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use api::changes::Page;
use axum::body::Body;
use axum::http::{Method, StatusCode};
use common::{ORIGIN, Session, Svc, header, json, req};
use model::{EntryId, EntryPath};
use serde_json::{Value, json};

/// An entry with these header lines and this body.
fn entry(id: &str, header: &str, body: &str) -> String {
    format!(
        "+++\nid = \"{id}\"\nmodule = \"t.page@1\"\n{header}+++\n::: title\nThe {id}\n:::\n::: body\n{body}\n:::\n"
    )
}

async fn svc(files: &[(&str, &str)]) -> Svc {
    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, s)| (*p, s.as_bytes())).collect();
    Svc::with_files(&files).await
}

/// These entries are on the site at these addresses (decision A: phase 24
/// fills this in the shipped service).
fn live(svc: &Svc, at: &[(&str, &str)]) {
    svc.state.live.set(
        at.iter()
            .map(|(id, path)| (EntryId::parse(id).unwrap(), EntryPath::parse(path).unwrap()))
            .collect(),
    );
}

async fn post(svc: &Svc, s: &Session, path: &str, body: &Value) -> (StatusCode, Value) {
    let res = svc
        .send(s.json(Method::POST, &format!("/api/v1{path}"), body))
        .await;
    (res.status(), json(res).await)
}

async fn delete(svc: &Svc, s: &Session, id: &str, query: &str) -> (StatusCode, Value) {
    let req = s
        .api(Method::DELETE, &format!("/api/v1/entries/{id}{query}"))
        .header("content-type", "application/json")
        .body(Body::empty())
        .unwrap();
    let res = svc.send(req).await;
    (res.status(), json(res).await)
}

async fn get(svc: &Svc, s: &Session, path: &str) -> (StatusCode, Value) {
    let res = svc.send(s.get(&format!("/api/v1{path}"))).await;
    (res.status(), json(res).await)
}

/// Every file below `dir` in the data folder, with its text.
fn files(svc: &Svc, dir: &str) -> BTreeMap<String, String> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeMap<String, String>) {
        for e in std::fs::read_dir(at).into_iter().flatten() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let name = p.strip_prefix(root).unwrap().to_str().unwrap();
                out.insert(
                    name.replace('\\', "/"),
                    std::fs::read_to_string(&p).unwrap(),
                );
            }
        }
    }
    let root = svc.data().join(dir);
    let mut out = BTreeMap::new();
    walk(&root, &root, &mut out);
    out
}

/// The files below `_source/`.
fn source(svc: &Svc) -> BTreeMap<String, String> {
    files(svc, "workspace/_source")
}

fn names(files: &BTreeMap<String, String>) -> Vec<&str> {
    files.keys().map(String::as_str).collect()
}

/// The view's paths, entries and files: they follow every move.
async fn view(svc: &Svc) -> BTreeSet<String> {
    let v = svc.state.workspace.view().await;
    v.entries
        .keys()
        .chain(v.files.keys())
        .map(|p| p.trim_start_matches("_source/").to_owned())
        .collect()
}

/// The `origin` of every `snapshot.delta` since `rev` (01 §7.2).
async fn origins(svc: &Svc, rev: &str) -> Vec<Value> {
    match svc.state.changes.wait(Some(rev), Duration::ZERO).await {
        Page::Events { events, .. } => events
            .iter()
            .filter(|e| e["type"] == "snapshot.delta")
            .map(|e| e["origin"].clone())
            .collect(),
        Page::Reset { .. } => panic!("unexpected reset"),
    }
}

// --- Move --------------------------------------------------------------------------

/// DEC-35, 01 §5.1: a post moves with the files it shows and keeps its id
/// and every byte. A file another entry shows, or that nothing shows,
/// stays; the first is copied.
#[tokio::test]
async fn dec35_move_takes_media_along() {
    let a = entry(
        "a",
        "image = \"cover.jpg\"\n",
        "![x](img/fig.png) ![y](both.png)",
    );
    let svc = svc(&[
        ("_source/blog/a.md", &a),
        ("_source/blog/b.md", &entry("b", "", "![y](both.png)")),
        ("_source/blog/both.png", "both"),
        ("_source/blog/cover.jpg", "cover"),
        ("_source/blog/img/fig.png", "fig"),
        ("_source/blog/unused.png", "unused"),
    ])
    .await;
    let s = svc.session().await;
    let rev = svc.state.changes.rev();
    let (status, b) = post(
        &svc,
        &s,
        "/entries/a/move",
        &json!({ "path": "notes/new", "change": "c-move" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(b["path"], "notes/new");
    assert_eq!(b["file"], "_source/notes/new.md");
    let now = source(&svc);
    assert_eq!(
        names(&now),
        [
            "blog/b.md",
            "blog/both.png",
            "blog/unused.png",
            "notes/both.png",
            "notes/cover.jpg",
            "notes/img/fig.png",
            "notes/new.md",
        ]
    );
    assert_eq!(now["notes/new.md"], a, "byte for byte");
    assert_eq!(view(&svc).await, now.keys().cloned().collect());
    assert_eq!(origins(&svc, &rev).await, [json!("c-move")]);
    let (_, got) = get(&svc, &s, "/entries/a").await;
    assert_eq!(
        (&got["path"], &got["etag"]),
        (&json!("notes/new"), &b["etag"])
    );
}

/// DEC-35, 01 §5.1: when the new folder has another file with the name, the
/// moved one gets a number and the entry's addresses for it follow.
#[tokio::test]
async fn r6_move_with_a_name_clash_rewrites_the_entry() {
    let svc = svc(&[
        (
            "_source/blog/a.md",
            &entry("a", "image = \"fig.png\" # mine\n", "![x](fig.png)"),
        ),
        ("_source/blog/fig.png", "mine"),
        ("_source/notes/fig.png", "theirs"),
    ])
    .await;
    let s = svc.session().await;
    let (status, b) = post(&svc, &s, "/entries/a/move", &json!({ "path": "notes/a" })).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let now = source(&svc);
    assert_eq!(
        names(&now),
        ["notes/a.md", "notes/fig-2.png", "notes/fig.png"]
    );
    assert_eq!(now["notes/fig.png"], "theirs");
    assert_eq!(now["notes/fig-2.png"], "mine");
    let text = &now["notes/a.md"];
    assert!(text.contains("image = \"fig-2.png\" # mine\n"), "{text}");
    assert!(text.contains("![x](fig-2.png)"), "{text}");
    let (_, got) = get(&svc, &s, "/entries/a").await;
    assert_eq!(got["diagnostics"], json!([]));
}

/// DEC-35, replacing DEC-31's L6: entries that link to a post or show part
/// of it, and entries under its folder, don't stop a move.
#[tokio::test]
async fn dec35_move_isnt_refused_for_dependents() {
    let svc = svc(&[
        (
            "_source/blog.md",
            &entry("blog", "", "[]{anchor-block=x}Kept."),
        ),
        ("_source/blog/x.md", &entry("x1", "", "![](tx:blog#x)")),
        ("_source/y.md", &entry("y1", "", "[a](entry:blog)")),
    ])
    .await;
    let s = svc.session().await;
    let (status, b) = post(
        &svc,
        &s,
        "/entries/blog/move",
        &json!({ "path": "archive" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(names(&source(&svc)), ["archive.md", "blog/x.md", "y.md"]);
    // `force` is gone with the refusal.
    let (status, _) = post(
        &svc,
        &s,
        "/entries/blog/move",
        &json!({ "path": "b", "force": true }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// 01 §6.1: an address that forwards to another post is taken over only
/// when the request names that post, and the post keeps it in its header.
#[tokio::test]
async fn dec35_move_needs_over_for_a_forwarding_address() {
    let holder = entry("p", "aliases = [\"old\"]\n", "P.");
    let svc = svc(&[
        ("_source/a.md", &entry("a", "", "A.")),
        ("_source/p.md", &holder),
    ])
    .await;
    let s = svc.session().await;
    let (status, e) = post(&svc, &s, "/entries/a/move", &json!({ "path": "old" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["error"]["code"], "address");
    assert_eq!(e["error"]["state"], "forwards");
    assert_eq!(
        e["error"]["entry"],
        json!({ "id": "p", "path": "p", "title": "The p" })
    );
    assert_eq!(names(&source(&svc)), ["a.md", "p.md"], "nothing moved");
    let (status, b) = post(
        &svc,
        &s,
        "/entries/a/move",
        &json!({ "path": "old", "over": "p" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let now = source(&svc);
    assert_eq!(names(&now), ["old.md", "p.md"]);
    assert_eq!(
        now["p.md"], holder,
        "02 J3.9: it forwards there again later"
    );
}

/// 01 §5.1, §6.1: so is one a draft remembers. A draft made by hand is at
/// that address, so it moves to its own folder with its files.
#[tokio::test]
async fn dec35_move_needs_over_for_a_remembered_address() {
    let folder = entry("d", "aliases = [\"one\"]\n", "D.");
    let svc = svc(&[
        ("_source/_drafts/d/entry.md", &folder),
        ("_source/a.md", &entry("a", "", "![x](fig.png)")),
        ("_source/fig.png", "a's"),
        (
            "_source/two/h.md",
            &entry("h", "draft = true\n", "![x](fig.png)"),
        ),
        ("_source/two/fig.png", "h's"),
    ])
    .await;
    let s = svc.session().await;
    let mv = |body: Value| {
        let (svc, s) = (&svc, &s);
        async move { post(svc, s, "/entries/a/move", &body).await }
    };
    let (status, e) = mv(json!({ "path": "one" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["error"]["state"], "remembered");
    assert_eq!(
        e["error"]["entry"],
        json!({ "id": "d", "path": null, "title": "The d" }),
        "its folder isn't its address"
    );
    let (status, b) = mv(json!({ "path": "one", "over": "d" })).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(source(&svc)["_drafts/d/entry.md"], folder, "not changed");

    let (status, e) = mv(json!({ "path": "two/h" })).await;
    assert_eq!(
        (status, &e["error"]["state"]),
        (StatusCode::CONFLICT, &json!("remembered"))
    );
    assert_eq!(e["error"]["entry"]["path"], "two/h");
    let (status, b) = mv(json!({ "path": "two/h", "over": "h" })).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let now = source(&svc);
    assert_eq!(
        names(&now),
        [
            "_drafts/d/entry.md",
            "_drafts/h/entry.md",
            "_drafts/h/fig.png",
            "two/fig.png",
            "two/h.md",
        ]
    );
    assert_eq!(now["_drafts/h/fig.png"], "h's");
    assert_eq!(now["two/fig.png"], "a's");
    assert!(now["two/h.md"].contains("id = \"a\""));
    assert!(!now["_drafts/h/entry.md"].contains("aliases"), "never live");
    assert_eq!(view(&svc).await, now.keys().cloned().collect());
}

/// 01 §6.1: `over` stands for the entry the author was told about; when it
/// is another one by now, the answer says which.
#[tokio::test]
async fn dec35_over_naming_another_entry_is_409() {
    let svc = svc(&[
        ("_source/a.md", &entry("a", "", "A.")),
        ("_source/p.md", &entry("p", "aliases = [\"old\"]\n", "P.")),
        ("_source/q.md", &entry("q", "", "Q.")),
    ])
    .await;
    let s = svc.session().await;
    let body = json!({ "path": "old", "over": "q" });
    let (status, e) = post(&svc, &s, "/entries/a/move", &body).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["error"]["code"], "address");
    assert_eq!(e["error"]["entry"]["id"], "p");
    // A free address needs no `over`; one that is sent does no harm.
    let body = json!({ "path": "new", "over": "q" });
    let (status, _) = post(&svc, &s, "/entries/a/move", &body).await;
    assert_eq!(status, StatusCode::OK);
}

/// 01 §5.1: a post's own address can't be taken, `over` or not; nor can one
/// that isn't an address, or a file no entry path can name (04 M8).
#[tokio::test]
async fn dec35_move_in_use_is_409() {
    let svc = svc(&[
        ("_source/Notes/A.md", "not an entry"),
        ("_source/_drafts/d/entry.md", &entry("d", "", "D.")),
        ("_source/a.md", &entry("a", "", "A.")),
        ("_source/blog/p.md", &entry("p", "", "P.")),
        ("_source/hand.md", &entry("h", "draft = true\n", "H.")),
    ])
    .await;
    let s = svc.session().await;
    let before = source(&svc);
    for (id, body, status, code) in [
        ("a", json!({ "path": "blog/p" }), 409, "address"),
        (
            "a",
            json!({ "path": "blog/p", "over": "p" }),
            409,
            "address",
        ),
        ("a", json!({ "path": "notes/a" }), 409, "exists"),
        ("a", json!({ "path": "a" }), 400, "path"),
        ("a", json!({ "path": "" }), 400, "path"),
        ("a", json!({ "path": "_drafts/a" }), 400, "path"),
        ("a", json!({ "path": "../a" }), 400, "path"),
        ("a", json!({ "path": "Blog" }), 400, "path"),
        ("a", json!({ "path": "shared/x" }), 400, "path"),
        ("d", json!({ "path": "new" }), 409, "draft"),
        ("h", json!({ "path": "new" }), 409, "draft"),
        ("none", json!({ "path": "new" }), 404, "not-found"),
    ] {
        let (got, e) = post(&svc, &s, &format!("/entries/{id}/move"), &body).await;
        assert_eq!(
            (got.as_u16(), &e["error"]["code"]),
            (status, &json!(code)),
            "{id} {body} {e}"
        );
        if code == "address" {
            assert_eq!(e["error"]["state"], "in-use");
            assert_eq!(e["error"]["entry"]["id"], "p");
        }
    }
    assert_eq!(source(&svc), before);
}

/// 01 §5.1: an address becomes a former one only if the entry was live
/// there; the shipped service knows of none yet (decision A).
#[tokio::test]
async fn dec35_alias_added_only_when_live() {
    let a = entry("a", "", "A.");
    let svc = svc(&[("_source/a.md", &a)]).await;
    let s = svc.session().await;
    let mv = |to: &'static str| {
        let (svc, s) = (&svc, &s);
        async move {
            let (status, b) = post(svc, s, "/entries/a/move", &json!({ "path": to })).await;
            assert_eq!(status, StatusCode::OK, "{b}");
            source(svc)[&format!("{to}.md")].clone()
        }
    };
    assert_eq!(mv("b").await, a, "nothing is live");
    live(&svc, &[("a", "b")]);
    let c = mv("c").await;
    assert!(c.contains("\naliases = [\"b\"]\n+++\n"), "{c}");
    assert_eq!(mv("d").await, c, "it was never live at c");
}

/// 01 §5.1: an address the entry returns to is no former one any more.
#[tokio::test]
async fn dec35_alias_removed_on_return() {
    let svc = svc(&[(
        "_source/c.md",
        &entry("a", "aliases = [\"a\", \"b\"] # former\n", "A."),
    )])
    .await;
    let s = svc.session().await;
    live(&svc, &[("a", "c")]);
    let (status, _) = post(&svc, &s, "/entries/a/move", &json!({ "path": "a" })).await;
    assert_eq!(status, StatusCode::OK);
    let text = source(&svc)["a.md"].clone();
    assert!(
        text.contains("\naliases = [\"b\", \"c\"] # former\n"),
        "{text}"
    );
    // A header field that can't be read is never written over.
    let wrong = entry("w", "aliases = [\"ok\", 7]\n", "W.");
    let svc = svc_with_live(&wrong).await;
    let s = svc.session().await;
    let (status, e) = post(&svc, &s, "/entries/w/move", &json!({ "path": "x" })).await;
    assert_eq!(
        (status, &e["error"]["code"]),
        (StatusCode::BAD_REQUEST, &json!("invalid-entry"))
    );
    assert_eq!(source(&svc)["w.md"], wrong);
}

async fn svc_with_live(w: &str) -> Svc {
    let svc = svc(&[("_source/w.md", w)]).await;
    live(&svc, &[("w", "w")]);
    svc
}

// --- Unpublish -----------------------------------------------------------------------

/// 02 J3.9, DEC-35: Unpublish names the entries that link to the entry or
/// show part of it, drafts included, and goes ahead with `force`.
#[tokio::test]
async fn dec35_unpublish_names_linking_entries() {
    let svc = svc(&[
        (
            "_source/_drafts/d/entry.md",
            &entry("d", "", "[a](entry:a#x)"),
        ),
        (
            "_source/a.md",
            &entry("a", "", "[]{anchor-block=x}Kept. [me](entry:a)"),
        ),
        ("_source/b.md", &entry("b", "", "![](tx:a#x)")),
    ])
    .await;
    let s = svc.session().await;
    let (status, e) = post(&svc, &s, "/entries/a/unpublish", &json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["error"]["code"], "dependents");
    assert_eq!(
        e["error"]["dependents"],
        json!({ "inbound": [
            { "path": "b", "id": "b", "title": "The b", "kind": "embed", "anchor": "x" },
            { "path": null, "id": "d", "title": "The d", "kind": "link", "anchor": null },
        ] })
    );
    assert!(source(&svc).contains_key("a.md"));
    let rev = svc.state.changes.rev();
    let (status, b) = post(
        &svc,
        &s,
        "/entries/a/unpublish",
        &json!({ "force": true, "change": "c-un" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(b["file"], "_source/_drafts/a/entry.md");
    assert_eq!((&b["path"], &b["remembered"]), (&Value::Null, &Value::Null));
    assert_eq!(origins(&svc, &rev).await, [json!("c-un")]);
    let (status, e) = post(&svc, &s, "/entries/a/unpublish", &json!({ "force": true })).await;
    assert_eq!(
        (status, &e["error"]["code"]),
        (StatusCode::CONFLICT, &json!("draft"))
    );
}

/// 01 §5.1, DEC-35: an unpublished entry is a draft with its files beside
/// it, by its folder and by `draft = true`, and remembers a live address.
#[tokio::test]
async fn dec35_unpublish_remembers_a_live_address() {
    let svc = svc(&[
        (
            "_source/blog/a.md",
            &entry("a", "aliases = [\"older\"]\n", "![x](fig.png)"),
        ),
        ("_source/blog/fig.png", "fig"),
    ])
    .await;
    live(&svc, &[("a", "blog/a")]);
    let s = svc.session().await;
    let (status, b) = post(&svc, &s, "/entries/a/unpublish", &json!({})).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(b["remembered"], "blog/a");
    let now = source(&svc);
    assert_eq!(names(&now), ["_drafts/a/entry.md", "_drafts/a/fig.png"]);
    assert_eq!(
        now["_drafts/a/entry.md"],
        entry(
            "a",
            "aliases = [\"older\", \"blog/a\"]\ndraft = true\n",
            "![x](fig.png)"
        )
    );
    let (_, list) = get(&svc, &s, "/entries").await;
    assert_eq!(list[0]["group"], "draft");
    assert_eq!(list[0]["remembered"], "blog/a");
    assert_eq!(view(&svc).await, now.keys().cloned().collect());
}

/// DEC-35: the home page can't be moved, unpublished or deleted.
#[tokio::test]
async fn dec35_home_page_is_400() {
    let svc = svc(&[("_source/index.md", &entry("home", "", "Hi."))]).await;
    let s = svc.session().await;
    let force = json!({ "force": true });
    let answers = [
        post(&svc, &s, "/entries/home/move", &json!({ "path": "a" })).await,
        post(&svc, &s, "/entries/home/unpublish", &force).await,
        delete(&svc, &s, "home", "?force=true").await,
    ];
    for (status, e) in answers {
        assert_eq!(
            (status, &e["error"]["code"]),
            (StatusCode::BAD_REQUEST, &json!("home"))
        );
    }
    assert_eq!(names(&source(&svc)), ["index.md"]);
}

/// 04 M8: Unpublish never writes over another draft with the folder.
#[tokio::test]
async fn m8_unpublish_into_a_taken_folder_is_409() {
    let other = entry("other", "", "Mine.");
    let svc = svc(&[
        ("_source/_drafts/a/entry.md", &other),
        ("_source/a.md", &entry("a", "", "![x](fig.png)")),
        ("_source/fig.png", "fig"),
    ])
    .await;
    let s = svc.session().await;
    let before = source(&svc);
    let (status, e) = post(&svc, &s, "/entries/a/unpublish", &json!({})).await;
    assert_eq!(
        (status, &e["error"]["code"]),
        (StatusCode::CONFLICT, &json!("exists"))
    );
    assert_eq!(source(&svc), before);
}

// --- Delete ----------------------------------------------------------------------------

/// The one deletion's folder below `state/deleted/<id>/`, and its files.
fn kept(svc: &Svc, id: &str) -> (String, BTreeMap<String, String>) {
    let dir = format!("state/deleted/{id}");
    let mut times: Vec<String> = std::fs::read_dir(svc.data().join(&dir))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(times.len(), 1, "{times:?}");
    let folder = format!("{dir}/{}", times.remove(0));
    let files = files(svc, &folder);
    (folder, files)
}

/// D13, 02 §2.1, DEC-35: a deleted entry is kept with its files, its text
/// as it was, and leaves the workspace. Its address is free again.
#[tokio::test]
async fn d13_delete_keeps_the_entry_and_its_media() {
    let a = entry("a", "", "![x](fig.png)");
    let svc = svc(&[
        ("_source/blog/a.md", &a),
        ("_source/blog/b.md", &entry("b", "", "B.")),
        ("_source/blog/fig.png", "fig"),
    ])
    .await;
    let s = svc.session().await;
    let rev = svc.state.changes.rev();
    let (status, b) = delete(&svc, &s, "a", "?change=c-del").await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(
        (&b["path"], &b["days-left"]),
        (&json!("blog/a"), &json!(30))
    );
    assert_eq!(names(&source(&svc)), ["blog/b.md"]);
    assert_eq!(view(&svc).await, BTreeSet::from(["blog/b.md".to_owned()]));
    assert_eq!(origins(&svc, &rev).await, [json!("c-del")]);
    let (_, files) = kept(&svc, "a");
    assert_eq!(
        names(&files),
        ["files/entry.md", "files/fig.png", "record.json"]
    );
    assert_eq!(files["files/entry.md"], a);
    assert_eq!(files["files/fig.png"], "fig");
    let (status, _) = get(&svc, &s, "/entries/a").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, list) = get(&svc, &s, "/deleted").await;
    assert_eq!(
        list,
        json!([{
            "id": "a",
            "title": "The a",
            "module": "t.page@1",
            "deleted-at": b["deleted-at"],
            "days-left": 30,
        }])
    );
    // 01 §5.1: its address is free.
    let (status, _) = post(&svc, &s, "/entries/b/move", &json!({ "path": "blog/a" })).await;
    assert_eq!(status, StatusCode::OK);
}

/// Decision B: a picture another entry shows stays, and a copy is kept, so
/// a restored draft is whole. A live address is kept in the header.
#[tokio::test]
async fn d13_delete_leaves_shared_media() {
    let svc = svc(&[
        ("_source/a.md", &entry("a", "", "![x](both.png)")),
        ("_source/b.md", &entry("b", "", "![x](both.png)")),
        ("_source/both.png", "both"),
    ])
    .await;
    live(&svc, &[("a", "a")]);
    let s = svc.session().await;
    let (status, _) = delete(&svc, &s, "a", "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(names(&source(&svc)), ["b.md", "both.png"]);
    let (_, files) = kept(&svc, "a");
    assert_eq!(files["files/both.png"], "both");
    assert!(files["files/entry.md"].contains("aliases = [\"a\"]"));
}

/// 01 §6.1: Delete is 409 with the entries that link to this one or show
/// part of it, then `force` deletes it; an entry's own links don't count.
#[tokio::test]
async fn d13_delete_needs_force_with_dependents() {
    let svc = svc(&[
        ("_source/a.md", &entry("a", "", "[me](entry:a)")),
        ("_source/b.md", &entry("b", "", "[a](../a/)")),
        ("_source/c.md", &entry("c", "", "[me](entry:c)")),
    ])
    .await;
    let s = svc.session().await;
    let (status, e) = delete(&svc, &s, "a", "").await;
    assert_eq!(
        (status, &e["error"]["code"]),
        (StatusCode::CONFLICT, &json!("dependents"))
    );
    assert_eq!(
        e["error"]["dependents"],
        json!({ "inbound": [
            { "path": "b", "id": "b", "title": "The b", "kind": "link", "anchor": null },
        ] })
    );
    assert!(!svc.data().join("state/deleted").exists());
    assert_eq!(delete(&svc, &s, "a", "?force=true").await.0, StatusCode::OK);
    assert_eq!(delete(&svc, &s, "c", "").await.0, StatusCode::OK);
    assert_eq!(names(&source(&svc)), ["b.md"]);
}

/// Phase 14's security review: an `If-Match` on DELETE must name the
/// current version (412 with it otherwise).
#[tokio::test]
async fn g_delete_with_if_match_checks_the_version() {
    let svc = svc(&[("_source/a.md", &entry("a", "", "A."))]).await;
    let s = svc.session().await;
    let got = svc.send(s.get("/api/v1/entries/a")).await;
    let etag = header(got.headers(), "etag").to_owned();
    let del = |tag: &str| {
        s.api(Method::DELETE, "/api/v1/entries/a")
            .header("content-type", "application/json")
            .header("if-match", tag)
            .body(Body::empty())
            .unwrap()
    };
    let res = svc.send(del("\"0000\"")).await;
    assert_eq!(res.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(json(res).await["error"]["etag"], etag.trim_matches('"'));
    assert_eq!(names(&source(&svc)), ["a.md"]);
    assert_eq!(svc.send(del(&etag)).await.status(), StatusCode::OK);
    assert!(source(&svc).is_empty());
}

/// 04 T6.9, 02 §2.1: a deleted entry is outside the workspace, so nothing
/// a build reads has it.
#[tokio::test]
async fn t6_9_deleted_entries_are_never_carried() {
    let svc = svc(&[
        ("_source/a.md", &entry("a", "", "SECRET ![x](fig.png)")),
        ("_source/b.md", &entry("b", "", "B.")),
        ("_source/fig.png", "fig"),
    ])
    .await;
    let s = svc.session().await;
    assert_eq!(delete(&svc, &s, "a", "").await.0, StatusCode::OK);
    svc.state.workspace.reload().await;
    let (_, snapshot) = svc.state.workspace.snapshot().await;
    let text = snapshot.to_string();
    assert!(
        !text.contains("SECRET") && !text.contains("fig.png"),
        "{text}"
    );
    assert!(text.contains("_source/b.md"));
    let registry = svc.state.workspace.registry().await;
    let inputs = engine::gather(
        engine::Workspace::Store(svc.state.workspace.store()),
        svc.state.workspace.store(),
        &registry,
        svc.state.workspace.engine(),
    )
    .await
    .unwrap();
    assert_eq!(inputs.files.keys().collect::<Vec<_>>(), ["_source/b.md"]);
}

// --- Restore ---------------------------------------------------------------------------

/// D13, DEC-35: a restored entry is a draft with its id, its files beside
/// it and its live address remembered; then it isn't a deleted one.
#[tokio::test]
async fn d13_restore_is_a_draft_with_its_id() {
    let svc = svc(&[
        ("_source/blog/a.md", &entry("a", "", "![x](img/fig.png)")),
        ("_source/blog/img/fig.png", "fig"),
    ])
    .await;
    live(&svc, &[("a", "blog/a")]);
    let s = svc.session().await;
    assert_eq!(delete(&svc, &s, "a", "").await.0, StatusCode::OK);
    let rev = svc.state.changes.rev();
    let (status, b) = post(&svc, &s, "/deleted/a/restore", &json!({ "change": "c-re" })).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(b["id"], "a");
    assert_eq!(b["path"], Value::Null);
    assert_eq!(b["remembered"], "blog/a");
    assert_eq!(origins(&svc, &rev).await, [json!("c-re")]);
    let now = source(&svc);
    assert_eq!(names(&now), ["_drafts/a/entry.md", "_drafts/a/img/fig.png"]);
    assert_eq!(
        now["_drafts/a/entry.md"],
        entry(
            "a",
            "aliases = [\"blog/a\"]\ndraft = true\n",
            "![x](img/fig.png)"
        )
    );
    assert!(files(&svc, "state/deleted").is_empty());
    assert_eq!(get(&svc, &s, "/deleted").await.1, json!([]));
    let (status, got) = get(&svc, &s, "/entries/a").await;
    assert_eq!((status, &got["etag"]), (StatusCode::OK, &b["etag"]));
    // A draft is deleted with all its files, and comes back with them.
    assert_eq!(delete(&svc, &s, "a", "").await.0, StatusCode::OK);
    assert!(source(&svc).is_empty());
    let (status, _) = post(&svc, &s, "/deleted/a/restore", &json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(source(&svc), now);
}

/// D13: an id is used once: a copy that has it again stays, and so does the
/// deleted entry.
#[tokio::test]
async fn d13_restore_when_the_id_exists_is_409() {
    let svc = svc(&[("_source/a.md", &entry("a", "", "Old."))]).await;
    let s = svc.session().await;
    assert_eq!(delete(&svc, &s, "a", "").await.0, StatusCode::OK);
    let copy = svc.data().join("workspace/_source/copy.md");
    std::fs::write(&copy, entry("a", "", "New.")).unwrap();
    svc.state
        .workspace
        .refresh(&["_source/copy.md".to_owned()], None)
        .await
        .unwrap();
    let (status, e) = post(&svc, &s, "/deleted/a/restore", &json!({})).await;
    assert_eq!(
        (status, &e["error"]["code"]),
        (StatusCode::CONFLICT, &json!("exists"))
    );
    assert_eq!(e["error"]["path"], "copy");
    assert_eq!(names(&source(&svc)), ["copy.md"]);
    // Deleted as well, both are kept, and the later one comes back first.
    tokio::time::sleep(Duration::from_millis(2)).await;
    assert_eq!(delete(&svc, &s, "a", "").await.0, StatusCode::OK);
    for want in ["New.", "Old."] {
        let (_, list) = get(&svc, &s, "/deleted").await;
        assert_eq!(
            list.as_array().unwrap().len(),
            1,
            "each id's latest: {list}"
        );
        assert_eq!(
            post(&svc, &s, "/deleted/a/restore", &json!({})).await.0,
            StatusCode::OK
        );
        assert!(source(&svc)["_drafts/a/entry.md"].contains(want), "{want}");
        std::fs::remove_file(svc.data().join("workspace/_source/_drafts/a/entry.md")).unwrap();
        svc.state
            .workspace
            .refresh(&["_source/_drafts/a/entry.md".to_owned()], None)
            .await
            .unwrap();
    }
}

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Moves a kept entry's folder `days` back in time.
fn age(svc: &Svc, id: &str, days: i64) {
    let (folder, _) = kept(svc, id);
    let (parent, at) = folder.rsplit_once('/').unwrap();
    let at: i64 = at.parse().unwrap();
    let old = format!("{parent}/{}", at - days * DAY_MS);
    std::fs::rename(svc.data().join(&folder), svc.data().join(old)).unwrap();
}

/// Makes a kept entry's note say that it was overdue on six days, the last
/// one a day ago.
fn a_week_passes(svc: &Svc, id: &str) {
    let note = svc.data().join(kept(svc, id).0).join("overdue.json");
    let mut v: Value = serde_json::from_slice(&std::fs::read(&note).unwrap()).unwrap();
    v["last"] = json!(v["last"].as_i64().unwrap() - DAY_MS);
    v["days"] = json!(6);
    std::fs::write(note, v.to_string()).unwrap();
}

/// 04 M8, D13: an entry that seemed overdue because the clock was ahead is
/// listed again once the clock is right, and comes back whole.
#[tokio::test]
async fn m8_a_wrong_clock_loses_no_deleted_entry() {
    let svc = svc(&[
        ("_source/a.md", &entry("a", "", "![x](fig.png)")),
        ("_source/fig.png", "fig"),
    ])
    .await;
    let s = svc.session().await;
    assert_eq!(delete(&svc, &s, "a", "").await.0, StatusCode::OK);
    let before = kept(&svc, "a");
    // To the editor, a clock 40 days ahead and a deletion 40 days ago look
    // the same.
    age(&svc, "a", 40);
    for _ in 0..2 {
        assert_eq!(get(&svc, &s, "/deleted").await.1, json!([]));
    }
    age(&svc, "a", -40);
    let (_, list) = get(&svc, &s, "/deleted").await;
    assert_eq!(
        (&list[0]["id"], &list[0]["days-left"]),
        (&json!("a"), &json!(30))
    );
    assert_eq!(kept(&svc, "a"), before);
    let (status, _) = post(&svc, &s, "/deleted/a/restore", &json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        names(&source(&svc)),
        ["_drafts/a/entry.md", "_drafts/a/fig.png"]
    );
    assert!(files(&svc, "state/deleted").is_empty());
}

/// 04 M8: restored before the list was read again, it leaves nothing behind.
#[tokio::test]
async fn m8_a_restore_takes_the_note_along() {
    let svc = svc(&[("_source/a.md", &entry("a", "", "A."))]).await;
    let s = svc.session().await;
    assert_eq!(delete(&svc, &s, "a", "").await.0, StatusCode::OK);
    age(&svc, "a", 40);
    assert_eq!(get(&svc, &s, "/deleted").await.1, json!([]));
    age(&svc, "a", -40);
    let (status, _) = post(&svc, &s, "/deleted/a/restore", &json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert!(files(&svc, "state/deleted").is_empty());
}

/// D13, 02 §2.1: after 30 days a deleted entry is off the list, and a week
/// later its files are gone, when the list is read and when the service
/// starts.
#[tokio::test]
async fn d13_pruned_after_30_days() {
    let svc = svc(&[
        ("_source/a.md", &entry("a", "", "![x](fig.png)")),
        ("_source/b.md", &entry("b", "", "B.")),
        ("_source/fig.png", "fig"),
    ])
    .await;
    let s = svc.session().await;
    for id in ["a", "b"] {
        assert_eq!(delete(&svc, &s, id, "").await.0, StatusCode::OK);
    }
    age(&svc, "a", 30);
    age(&svc, "b", 28);
    // Restoring it is refused even before the list is read.
    assert_eq!(
        post(&svc, &s, "/deleted/a/restore", &json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, list) = get(&svc, &s, "/deleted").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(
        (&list[0]["id"], &list[0]["days-left"]),
        (&json!("b"), &json!(2))
    );
    assert_eq!(files(&svc, "state/deleted/a").len(), 4, "hidden");
    a_week_passes(&svc, "a");
    assert_eq!(get(&svc, &s, "/deleted").await.1, list);
    assert!(files(&svc, "state/deleted/a").is_empty(), "its files too");

    age(&svc, "b", 2);
    assert_eq!(get(&svc, &s, "/deleted").await.1, json!([]));
    a_week_passes(&svc, "b");
    let engine = module_host::HostEngine::new().unwrap();
    let pool = module_host::pool::CallPool::with_workers(1).unwrap();
    api::workspace::Workspace::open(
        svc.state.workspace.store().clone(),
        engine,
        std::sync::Arc::new(pool),
        std::sync::Arc::new(api::changes::ChangeLog::new().unwrap()),
        &common::render_core(),
    )
    .await
    .unwrap();
    assert!(files(&svc, "state/deleted").is_empty(), "at the start");
}

/// D13: a copy without its record is a delete that didn't finish. Its entry
/// is still in the workspace, so it isn't listed, and it is cleaned up.
/// What isn't the editor's stays.
#[tokio::test]
async fn d13_unfinished_delete_isnt_listed() {
    let svc = svc(&[("_source/a.md", &entry("a", "", "A."))]).await;
    let s = svc.session().await;
    let state = svc.data().join("state/deleted");
    let left = state.join("a/1700000000000/files");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("entry.md"), entry("a", "", "A.")).unwrap();
    std::fs::write(state.join("notes.txt"), "mine").unwrap();
    assert_eq!(
        post(&svc, &s, "/deleted/a/restore", &json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get(&svc, &s, "/deleted").await.1, json!([]));
    assert_eq!(names(&files(&svc, "state/deleted")), ["notes.txt"]);
    assert_eq!(names(&source(&svc)), ["a.md"]);
}

/// 04 M8: an id from the URL is checked before it names a folder.
#[tokio::test]
async fn m8_deleted_id_is_checked() {
    let svc = svc(&[("_source/a.md", &entry("a", "", "A."))]).await;
    let s = svc.session().await;
    std::fs::create_dir_all(svc.data().join("state/deleted")).unwrap();
    for id in [
        "..",
        "%2e%2e",
        "a%2Fb",
        "..%2F..%2Fworkspace",
        "A",
        "con",
        "none",
        "%00",
    ] {
        let res = svc
            .send(s.json(
                Method::POST,
                &format!("/api/v1/deleted/{id}/restore"),
                &json!({}),
            ))
            .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{id}");
    }
    assert_eq!(names(&source(&svc)), ["a.md"]);
    // An id that no folder can have, by hand in a header: refused, not a
    // crash or a file elsewhere.
    let svc = svc_with("con").await;
    let s = svc.session().await;
    let (status, e) = delete(&svc, &s, "con", "").await;
    assert_eq!(
        (status, &e["error"]["code"]),
        (StatusCode::CONFLICT, &json!("id"))
    );
    assert_eq!(names(&source(&svc)), ["a.md"]);
}

async fn svc_with(id: &str) -> Svc {
    svc(&[("_source/a.md", &entry(id, "", "A."))]).await
}

/// DEC-31, DEC-35: of two files with one id, the API acts on the one at an
/// address, as render-core does, not on the draft in its folder.
#[tokio::test]
async fn dec35_a_duplicate_id_means_the_entry_at_an_address() {
    let svc = svc(&[
        ("_source/_drafts/a/entry.md", &entry("a", "", "Copy.")),
        ("_source/z.md", &entry("a", "", "Post.")),
    ])
    .await;
    let s = svc.session().await;
    let (_, got) = get(&svc, &s, "/entries/a").await;
    assert_eq!(got["path"], "z");
    let (status, _) = post(&svc, &s, "/entries/a/move", &json!({ "path": "y" })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(names(&source(&svc)), ["_drafts/a/entry.md", "y.md"]);
}

// --- Nothing is lost (04 M8, the security review of DEC-35) -------------------------

const CONFIG: &str = "url = \"https://example.org/\"\ntitle = \"T\"\nlang = \"en\"\n\
                      citation-style = \"apa\"\ndefault-image = \"cover.png\"\n";

/// A post at the top that shows the site's default image, and `config`.
async fn svc_with_cover(config: &str) -> (Svc, Session) {
    let svc = svc(&[
        ("_source/_site/config.toml", config),
        ("_source/a.md", &entry("a", "", "![x](cover.png)")),
        ("_source/cover.png", "cover"),
    ])
    .await;
    let s = svc.session().await;
    (svc, s)
}

/// 04 M8, R6, DEC-20 D10: the site's default image never leaves its place,
/// and neither does any file while the config can't be read.
#[tokio::test]
async fn m8_the_default_image_stays() {
    let broken = CONFIG.replace("title =", "title");
    for config in [CONFIG, &broken] {
        for step in ["move", "unpublish", "delete"] {
            let (svc, s) = svc_with_cover(config).await;
            let (status, b) = match step {
                "move" => post(&svc, &s, "/entries/a/move", &json!({ "path": "x/a" })).await,
                "unpublish" => post(&svc, &s, "/entries/a/unpublish", &json!({})).await,
                _ => delete(&svc, &s, "a", "").await,
            };
            assert_eq!(status, StatusCode::OK, "{step}: {b}");
            let now = source(&svc);
            assert_eq!(now["cover.png"], "cover", "{step}, {config}");
            assert!(!now.contains_key("a.md"), "{step}");
        }
    }
}

/// 04 M8: an entry that started to show a picture a moment ago, before the
/// watcher told of it, keeps the picture; so does one that can't be read.
#[tokio::test]
async fn m8_a_fresh_outside_edit_keeps_its_picture() {
    for (file, text) in [
        ("blog/in/b.md", entry("b", "", "![x](fig.png)").into_bytes()),
        ("blog/c.md", entry("c", "", "![x](in/fig.png)").into_bytes()),
        ("blog/in/d.md", b"\xff\xfe".to_vec()),
    ] {
        let svc = svc(&[
            ("_source/blog/in/a.md", &entry("a", "", "![x](fig.png)")),
            ("_source/blog/in/b.md", &entry("b", "", "B.")),
            ("_source/blog/in/fig.png", "fig"),
        ])
        .await;
        let s = svc.session().await;
        std::fs::write(svc.data().join("workspace/_source").join(file), text).unwrap();
        let (status, b) = delete(&svc, &s, "a", "").await;
        assert_eq!(status, StatusCode::OK, "{file}: {b}");
        let fig = svc.data().join("workspace/_source/blog/in/fig.png");
        assert!(fig.exists(), "{file}");
        assert_eq!(kept(&svc, "a").1["files/fig.png"], "fig");
    }
}

/// 04 M8: the store reads nothing through a link, so what a linked entry or
/// config uses isn't known, and every picture stays. A linked picture hides
/// nothing.
#[cfg(unix)]
#[tokio::test]
async fn m8_a_refused_entry_or_config_keeps_the_pictures() {
    for (link, stays) in [
        ("blog/b.md", true),
        ("blog/more", true),
        ("_site/config.toml", true),
        ("other/b.md", false),
        ("blog/b.png", false),
    ] {
        let svc = svc(&[
            ("_source/blog/a.md", &entry("a", "", "![x](fig.png)")),
            ("_source/blog/fig.png", "fig"),
        ])
        .await;
        let s = svc.session().await;
        let link_at = svc.data().join("workspace/_source").join(link);
        std::fs::create_dir_all(link_at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("/dev/null", link_at).unwrap();
        let (status, b) = delete(&svc, &s, "a", "").await;
        assert_eq!(status, StatusCode::OK, "{link}: {b}");
        let fig = svc.data().join("workspace/_source/blog/fig.png");
        assert_eq!(fig.exists(), stays, "{link}");
    }
}

/// 04 M9, M8: an entry file too large to read isn't read, and as nobody
/// knows what it shows, the pictures stay.
#[tokio::test]
async fn m9_a_huge_entry_file_keeps_the_pictures() {
    let svc = svc(&[
        ("_source/blog/a.md", &entry("a", "", "![x](fig.png)")),
        ("_source/blog/fig.png", "fig"),
    ])
    .await;
    let s = svc.session().await;
    let blog = svc.data().join("workspace/_source/blog");
    let huge = std::fs::File::create(blog.join("dump.md")).unwrap();
    huge.set_len(engine::media::REFUSE_BYTES).unwrap();
    let (status, b) = delete(&svc, &s, "a", "").await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert!(blog.join("fig.png").exists());
    assert!(!blog.join("a.md").exists());
}

/// 04 M8: the service doesn't stop in the middle of a move, and none starts
/// once it is stopping.
#[tokio::test]
async fn m8_stopping_waits_for_a_move() {
    let svc = svc(&[("_source/a.md", &entry("a", "", "A."))]).await;
    let s = svc.session().await;
    let ws = &svc.state.workspace;
    let view = ws.view().await;
    let body = json!({ "path": "x/a" });
    let wait = Duration::from_millis(300);
    let gone = tokio::time::timeout(wait, post(&svc, &s, "/entries/a/move", &body)).await;
    assert!(gone.is_err());
    assert!(ws.wind_down(wait).await.is_none(), "the move is running");
    drop(view);
    let still = ws.wind_down(Duration::from_secs(20)).await.unwrap();
    assert_eq!(names(&source(&svc)), ["x/a.md"]);
    let body = json!({ "path": "y/a" });
    let late = tokio::time::timeout(wait, post(&svc, &s, "/entries/a/move", &body)).await;
    assert!(late.is_err());
    assert_eq!(names(&source(&svc)), ["x/a.md"]);
    drop(still);
}

/// 04 M8: a client that goes away doesn't stop a step half way.
#[tokio::test]
async fn m8_a_dropped_request_is_finished() {
    let svc = svc(&[
        ("_source/a.md", &entry("a", "", "![x](fig.png)")),
        ("_source/fig.png", "fig"),
    ])
    .await;
    let s = svc.session().await;
    // The move waits for the view, and its request ends meanwhile.
    let view = svc.state.workspace.view().await;
    let body = json!({ "path": "x/a" });
    let gone = tokio::time::timeout(
        Duration::from_millis(300),
        post(&svc, &s, "/entries/a/move", &body),
    )
    .await;
    assert!(gone.is_err(), "the move had to wait");
    drop(view);
    // It is done once nothing holds the places any more.
    let done = async {
        while names(&source(&svc)) != ["x/a.md", "x/fig.png"] {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), done)
        .await
        .expect("the move is finished");
}

/// 04 M8, 01 §5.1: the author is told about the draft that is at the
/// address, not about one that remembers it, and the draft stays when the
/// post can't move there.
#[tokio::test]
async fn m8_a_draft_gives_way_only_when_named_and_needed() {
    let files = [
        (
            "_source/_drafts/z/entry.md",
            entry("z", "aliases = [\"x/h\"]\n", "Z."),
        ),
        // An unknown citation: the entry has errors, so its text can't change.
        (
            "_source/a.md",
            entry("a", "", "![x](fig.png) ![](cite:none)"),
        ),
        ("_source/fig.png", "a's".to_owned()),
        ("_source/x/h.md", entry("h", "draft = true\n", "H.")),
        ("_source/x/fig.png", "x's".to_owned()),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let svc = svc(&files).await;
    let s = svc.session().await;
    let before = source(&svc);
    let (status, e) = post(&svc, &s, "/entries/a/move", &json!({ "path": "x/h" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["error"]["entry"]["id"], "h", "{e}");
    assert_eq!(e["error"].get("gives-way"), None);
    let body = json!({ "path": "x/h", "over": "z" });
    let (status, _) = post(&svc, &s, "/entries/a/move", &body).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let body = json!({ "path": "x/h", "over": "h" });
    let (status, e) = post(&svc, &s, "/entries/a/move", &body).await;
    assert_eq!(
        (status, &e["error"]["code"]),
        (StatusCode::BAD_REQUEST, &json!("invalid-entry")),
        "{e}"
    );
    assert_eq!(source(&svc), before);
}

/// 04 M8, 01 §5.1: at an address that forwards to a post, the author is told
/// about the draft that is there too.
#[tokio::test]
async fn m8_a_draft_at_a_forwarding_address_is_named() {
    let svc = svc(&[
        ("_source/a.md", &entry("a", "", "A.")),
        ("_source/p.md", &entry("p", "aliases = [\"x\"]\n", "P.")),
        ("_source/x.md", &entry("h", "draft = true\n", "H.")),
    ])
    .await;
    let s = svc.session().await;
    let (status, e) = post(&svc, &s, "/entries/a/move", &json!({ "path": "x" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["error"]["state"], "forwards");
    assert_eq!(e["error"]["entry"]["id"], "p");
    assert_eq!(
        e["error"]["gives-way"],
        json!({ "id": "h", "path": "x", "title": "The h" })
    );
    let body = json!({ "path": "x", "over": "p" });
    let (status, b) = post(&svc, &s, "/entries/a/move", &body).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(names(&source(&svc)), ["_drafts/h/entry.md", "p.md", "x.md"]);
}

/// 04 M8, D13: an original that can't be removed stays the entry, and a
/// record that can't be removed keeps the deleted one.
#[cfg(unix)]
#[tokio::test]
async fn m8_what_cant_be_removed_stays() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |dir: &Path, mode| {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let svc = svc(&[
        ("_source/blog/a.md", &entry("a", "", "![x](fig.png)")),
        ("_source/blog/fig.png", "fig"),
    ])
    .await;
    let s = svc.session().await;
    let before = source(&svc);
    let blog = svc.data().join("workspace/_source/blog");
    mode(&blog, 0o500);
    let deleted = delete(&svc, &s, "a", "").await;
    let moved = post(&svc, &s, "/entries/a/move", &json!({ "path": "x/a" })).await;
    mode(&blog, 0o700);
    assert!(deleted.0.is_server_error(), "{deleted:?}");
    assert!(moved.0.is_server_error(), "{moved:?}");
    assert_eq!(source(&svc), before);
    assert!(
        files(&svc, "state/deleted").is_empty(),
        "no record, no copy"
    );

    let (status, b) = delete(&svc, &s, "a", "").await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let all = files(&svc, "state/deleted");
    let folder = svc
        .data()
        .join(format!("state/deleted/a/{}", b["deleted-at"]));
    mode(&folder, 0o500);
    let restored = post(&svc, &s, "/deleted/a/restore", &json!({})).await;
    mode(&folder, 0o700);
    assert!(restored.0.is_server_error(), "{restored:?}");
    assert!(source(&svc).is_empty());
    assert_eq!(files(&svc, "state/deleted"), all);
    let (status, _) = post(&svc, &s, "/deleted/a/restore", &json!({})).await;
    assert_eq!(status, StatusCode::OK);
}

/// 04 M8: a folder whose name only reads like a time isn't the editor's.
#[tokio::test]
async fn m8_only_the_editors_deleted_folders_are_pruned() {
    let svc = svc(&[("_source/b.md", &entry("b", "", "B."))]).await;
    let s = svc.session().await;
    let mine = ["a/007/x.txt", "a/+7/x.txt", "a/7a/x.txt", "no id/7/x.txt"];
    for f in mine {
        let f = svc.data().join("state/deleted").join(f);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, "mine").unwrap();
    }
    assert_eq!(get(&svc, &s, "/deleted").await.1, json!([]));
    assert_eq!(files(&svc, "state/deleted").len(), mine.len());
}

// --- The routes' guards ------------------------------------------------------------------

/// 04 M1: the new routes need the cookie and the header token; the ones
/// that change something, the exact Origin and JSON as well.
#[tokio::test]
async fn m1_place_routes_need_the_session_and_the_origin() {
    let svc = svc(&[("_source/a.md", &entry("a", "", "A."))]).await;
    let s = svc.session().await;
    let routes = [
        (Method::POST, "/api/v1/entries/a/move"),
        (Method::POST, "/api/v1/entries/a/unpublish"),
        (Method::DELETE, "/api/v1/entries/a"),
        (Method::POST, "/api/v1/deleted/a/restore"),
        (Method::GET, "/api/v1/deleted"),
    ];
    for (method, path) in routes {
        let ask = |cookie: bool, token: bool, origin: Option<&str>, json: bool| {
            let mut r = req(method.clone(), path).header("sec-fetch-site", "same-origin");
            if cookie {
                r = r.header("cookie", &s.cookie);
            }
            if token {
                r = r.header("x-camilla-token", &s.token);
            }
            if let Some(o) = origin {
                r = r.header("origin", o);
            }
            if json {
                r = r.header("content-type", "application/json");
            }
            svc.send(r.body(Body::from("{\"path\":\"b\"}")).unwrap())
        };
        for (cookie, token) in [(false, true), (true, false)] {
            let res = ask(cookie, token, Some(ORIGIN), true).await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{method} {path}");
        }
        if method != Method::GET {
            for origin in [None, Some("http://127.0.0.1:1"), Some("null")] {
                let res = ask(true, true, origin, true).await;
                assert_eq!(
                    res.status(),
                    StatusCode::FORBIDDEN,
                    "{method} {path} {origin:?}"
                );
            }
            let res = ask(true, true, Some(ORIGIN), false).await;
            assert_eq!(
                res.status(),
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "{method} {path}"
            );
        }
    }
    assert_eq!(names(&source(&svc)), ["a.md"], "nothing happened");
}

/// DEC-35, 04 M8: moves of entries happen one at a time, and an upload that
/// arrives during one lands beside the entry.
#[tokio::test]
async fn m8_writes_and_moves_dont_interleave() {
    let svc = svc(&[
        ("_source/blog/a.md", &entry("a", "", "![x](f0.png)")),
        ("_source/blog/f0.png", "0"),
    ])
    .await;
    let s = svc.session().await;
    let mv = |to: &'static str| {
        let (svc, s) = (&svc, &s);
        async move {
            post(svc, s, "/entries/a/move", &json!({ "path": to }))
                .await
                .0
        }
    };
    let up = |name: &'static str| {
        let r = s
            .api(
                Method::POST,
                &format!("/api/v1/entries/a/assets?name={name}"),
            )
            .header("content-type", "application/octet-stream")
            .body(Body::from("png"))
            .unwrap();
        let svc = &svc;
        async move { svc.send(r).await.status() }
    };
    let (m1, u1, m2, u2) = tokio::join!(mv("x/a"), up("f1.png"), mv("y/a"), up("f2.png"));
    assert_eq!([m1, m2], [StatusCode::OK; 2]);
    assert_eq!([u1, u2], [StatusCode::CREATED; 2]);
    let now = source(&svc);
    let at = now.keys().find(|f| f.ends_with(".md")).unwrap();
    let folder = at.trim_end_matches("a.md");
    assert!(now.contains_key(&format!("{folder}f0.png")), "{now:?}");
    assert_eq!(now.len(), 4, "nothing doubled or lost: {now:?}");
    assert_eq!(view(&svc).await, now.keys().cloned().collect());
}
