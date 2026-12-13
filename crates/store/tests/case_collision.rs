//! 04 M8 (T5.3; D3, D4): case-fold and normalization collisions within a
//! folder, for files and folders, and the exact-name rule that keeps
//! case-insensitive file systems from mapping a key onto another file.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::fs;

use store::{Error, Key, LocalFs, Precondition, RefusedReason, Store};

fn open() -> (tempfile::TempDir, LocalFs) {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    (dir, fs)
}

fn key(s: &str) -> Key {
    Key::parse(s).unwrap()
}

fn assert_collision<T: std::fmt::Debug>(result: store::Result<T>, expected_existing: &str) {
    assert!(
        matches!(&result, Err(Error::CaseCollision { existing, .. }) if existing == expected_existing),
        "expected CaseCollision with {expected_existing}, got {result:?}"
    );
}

#[tokio::test]
async fn m8_file_names_differing_in_case_collide() {
    let (_dir, fs) = open();
    fs.put(
        &key("workspace/_source/Blog.md"),
        "upper".into(),
        Precondition::None,
    )
    .await
    .unwrap();
    for pre in [Precondition::None, Precondition::IfNoneMatch] {
        assert_collision(
            fs.put(&key("workspace/_source/blog.md"), "lower".into(), pre)
                .await,
            "workspace/_source/Blog.md",
        );
    }
    let body = fs.get(&key("workspace/_source/Blog.md")).await.unwrap();
    assert_eq!(&body.unwrap().body[..], b"upper");
}

#[tokio::test]
async fn m8_folder_names_differing_in_case_collide() {
    let (_dir, fs) = open();
    fs.put(&key("workspace/A/x"), "x".into(), Precondition::None)
        .await
        .unwrap();
    assert_collision(
        fs.put(&key("workspace/a/y"), "y".into(), Precondition::None)
            .await,
        "workspace/A",
    );
    // Nothing was created under either spelling.
    let listed: Vec<String> = fs
        .list(&key("workspace"))
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.key.to_string())
        .collect();
    assert_eq!(listed, ["workspace/A/x"]);
}

#[tokio::test]
async fn m8_unicode_case_pairs_collide() {
    let (_dir, fs) = open();
    fs.put(&key("workspace/\u{c4}.md"), "x".into(), Precondition::None)
        .await
        .unwrap();
    assert_collision(
        fs.put(&key("workspace/\u{e4}.md"), "y".into(), Precondition::None)
            .await,
        "workspace/\u{c4}.md",
    );
}

#[tokio::test]
async fn m8_case_variant_keys_never_reach_the_other_file() {
    // On a case-insensitive file system, the OS would open `Blog.md` for
    // `blog.md`; the exact-name rule makes every platform behave alike.
    let (_dir, fs) = open();
    fs.put(&key("workspace/Blog.md"), "keep".into(), Precondition::None)
        .await
        .unwrap();
    assert!(fs.get(&key("workspace/blog.md")).await.unwrap().is_none());
    assert!(fs.head(&key("workspace/blog.md")).await.unwrap().is_none());
    fs.delete(&key("workspace/blog.md"), Precondition::None)
        .await
        .unwrap();
    assert!(fs.root().join("workspace/Blog.md").is_file());
    let body = fs.get(&key("workspace/Blog.md")).await.unwrap();
    assert_eq!(&body.unwrap().body[..], b"keep");
}

#[tokio::test]
async fn d4_nfd_names_on_disk_are_refused_and_block_their_nfc_twin() {
    let (_dir, fs) = open();
    // Written behind the store's back, as a clone from HFS+ might.
    let nfd = "cafe\u{301}.md";
    fs::write(fs.root().join("workspace").join(nfd), b"nfd").unwrap();

    let listing = fs.scan(&key("workspace")).await.unwrap();
    assert!(listing.items.is_empty(), "{:?}", listing.items);
    assert_eq!(listing.refused.len(), 1);
    assert_eq!(listing.refused[0].path, format!("workspace/{nfd}"));
    assert!(matches!(
        &listing.refused[0].reason,
        RefusedReason::InvalidName(e) if e.class() == "not-nfc"
    ));

    // The NFC spelling folds to the same name: refused, not created.
    let nfc = key("workspace/caf\u{e9}.md");
    assert!(fs.get(&nfc).await.unwrap().is_none());
    assert_collision(
        fs.put(&nfc, "nfc".into(), Precondition::None).await,
        &format!("workspace/{nfd}"),
    );
}

#[tokio::test]
async fn d4_case_twins_on_disk_list_the_first_and_refuse_the_rest() {
    let (_dir, fs) = open();
    let ws = fs.root().join("workspace");
    // On a case-insensitive file system the second write reuses the first
    // file; on a case-sensitive one both exist.
    fs::write(ws.join("Notes.md"), b"1").unwrap();
    fs::write(ws.join("notes.md"), b"2").unwrap();
    let both_exist = fs::read_dir(&ws).unwrap().count() == 2;

    let listing = fs.scan(&key("workspace")).await.unwrap();
    let listed: Vec<String> = listing.items.iter().map(|m| m.key.to_string()).collect();
    assert_eq!(listed, ["workspace/Notes.md"]);
    let folds: BTreeSet<String> = listed.iter().map(|k| model::fold(k)).collect();
    assert_eq!(folds.len(), listed.len());
    if both_exist {
        assert_eq!(listing.refused.len(), 1);
        assert_eq!(listing.refused[0].path, "workspace/notes.md");
        assert_eq!(
            listing.refused[0].reason,
            RefusedReason::CaseCollision {
                existing: "workspace/Notes.md".to_owned()
            }
        );
        // Reads agree with the listing: the refused twin is refused.
        assert_collision(
            fs.get(&key("workspace/notes.md")).await,
            "workspace/Notes.md",
        );
        // Deleting the exact refused name is how the author repairs it.
        fs.delete(&key("workspace/notes.md"), Precondition::None)
            .await
            .unwrap();
        assert!(fs.scan(&key("workspace")).await.unwrap().refused.is_empty());
    } else {
        assert!(listing.refused.is_empty());
    }
}

#[tokio::test]
async fn m8_final_sigma_and_long_s_collide() {
    // Real case folding (model::fold): `ς` folds to `σ`, `ſ` to `s`.
    let (_dir, fs) = open();
    for (first, second) in [("\u{3c3}.md", "\u{3c2}.md"), ("s.md", "\u{17f}.md")] {
        fs.put(
            &key(&format!("workspace/{first}")),
            "first".into(),
            Precondition::None,
        )
        .await
        .unwrap();
        assert_collision(
            fs.put(
                &key(&format!("workspace/{second}")),
                "second".into(),
                Precondition::None,
            )
            .await,
            &format!("workspace/{first}"),
        );
    }
}

/// Whether the file system resolves `alias` to the existing file `real` in
/// `dir` (a case-insensitive volume, such as default APFS).
fn fs_aliases(dir: &std::path::Path, real: &str, alias: &str) -> bool {
    dir.join(real).exists() && dir.join(alias).exists()
}

#[tokio::test]
async fn m8_file_system_aliases_are_refused() {
    // Default APFS treats `ß` and `ẞ` as the same name; `model::fold` maps
    // them to "ss" and "ß". The file system's own answer closes the gap.
    let (_dir, fs) = open();
    let ws = fs.root().join("workspace");
    fs.put(
        &key("workspace/\u{df}.md"),
        "real".into(),
        Precondition::None,
    )
    .await
    .unwrap();
    fs.put(
        &key("workspace/\u{df}/x.md"),
        "x".into(),
        Precondition::None,
    )
    .await
    .unwrap();
    if !fs_aliases(&ws, "\u{df}.md", "\u{1e9e}.md") {
        // A case-sensitive file system: no alias to refuse here.
        return;
    }
    let alias = key("workspace/\u{1e9e}.md");
    assert!(fs.get(&alias).await.unwrap().is_none());
    assert!(fs.head(&alias).await.unwrap().is_none());
    assert!(matches!(
        fs.put(&alias, "alias".into(), Precondition::None).await,
        Err(Error::CaseCollision { .. })
    ));
    assert!(matches!(
        fs.put(&alias, "alias".into(), Precondition::IfNoneMatch)
            .await,
        Err(Error::CaseCollision { .. })
    ));
    // The same for a folder component.
    assert!(matches!(
        fs.put(
            &key("workspace/\u{1e9e}/y.md"),
            "y".into(),
            Precondition::None
        )
        .await,
        Err(Error::CaseCollision { .. })
    ));
    let body = fs.get(&key("workspace/\u{df}.md")).await.unwrap();
    assert_eq!(&body.unwrap().body[..], b"real");
    assert!(!ws.join("\u{df}/y.md").exists());
}
