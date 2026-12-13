//! 04 M8 verification (T4.2, T5.3; D4): the symlinked-clone fixture. A
//! workspace holds a folder link and a file link that point outside the
//! data folder; no operation may read, write or delete through them, `list`
//! hides them and `scan` reports them.
//!
//! Windows junctions get the same fixture in CI from phase 30.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use store::{Error, Key, LocalFs, Precondition, RefusedReason, Store};

const SECRET: &[u8] = b"outside secret";

/// A temp folder holding `outside/` (the link targets) and the data folder.
struct Fixture {
    _tmp: tempfile::TempDir,
    outside: PathBuf,
    fs: LocalFs,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.md"), SECRET).unwrap();
    fs::write(outside.join("file.md"), SECRET).unwrap();

    let data = tmp.path().join("data");
    let fs_ = LocalFs::open(&data).unwrap();
    let source = fs_.root().join("workspace/_source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("index.md"), b"inside").unwrap();
    symlink(&outside, source.join("blog")).unwrap();
    symlink(outside.join("file.md"), source.join("link.md")).unwrap();
    Fixture {
        _tmp: tmp,
        outside,
        fs: fs_,
    }
}

fn key(s: &str) -> Key {
    Key::parse(s).unwrap()
}

/// The outside folder's names and contents, to prove nothing changed.
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut entries: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    entries.sort();
    entries
}

fn assert_symlink<T: std::fmt::Debug>(result: store::Result<T>, what: &str) {
    assert!(
        matches!(result, Err(Error::Symlink { .. })),
        "{what}: expected Error::Symlink, got {result:?}"
    );
}

#[tokio::test]
async fn m8_reads_through_links_are_refused() {
    let f = fixture();
    for k in [
        "workspace/_source/blog/secret.md",
        "workspace/_source/link.md",
    ] {
        assert_symlink(f.fs.get(&key(k)).await, k);
        assert_symlink(f.fs.head(&key(k)).await, k);
    }
    // A missing file behind a folder link is refused too, not "absent".
    assert_symlink(
        f.fs.get(&key("workspace/_source/blog/none.md")).await,
        "missing",
    );
    // The fixture's real file still reads.
    let index = f.fs.get(&key("workspace/_source/index.md")).await.unwrap();
    assert_eq!(&index.unwrap().body[..], b"inside");
}

#[tokio::test]
async fn m8_writes_through_links_are_refused_and_change_nothing_outside() {
    let f = fixture();
    let before = snapshot(&f.outside);
    for k in [
        "workspace/_source/blog/secret.md",
        "workspace/_source/blog/new.md",
        "workspace/_source/blog/sub/new.md",
        "workspace/_source/link.md",
    ] {
        for pre in [Precondition::None, Precondition::IfNoneMatch] {
            assert_symlink(f.fs.put(&key(k), "pwned".into(), pre).await, k);
        }
        let etag = store::ETag::new("0".repeat(64));
        assert_symlink(
            f.fs.put(&key(k), "pwned".into(), Precondition::IfMatch(etag))
                .await,
            k,
        );
    }
    assert_eq!(snapshot(&f.outside), before, "the outside folder changed");
    // The link itself was not replaced either.
    let link = f.fs.root().join("workspace/_source/link.md");
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[tokio::test]
async fn m8_deletes_through_links_are_refused_and_delete_nothing_outside() {
    let f = fixture();
    let before = snapshot(&f.outside);
    for k in [
        "workspace/_source/blog/secret.md",
        "workspace/_source/link.md",
    ] {
        assert_symlink(f.fs.delete(&key(k), Precondition::None).await, k);
    }
    assert_eq!(snapshot(&f.outside), before, "the outside folder changed");
    assert!(fs::symlink_metadata(f.fs.root().join("workspace/_source/link.md")).is_ok());
    assert!(fs::symlink_metadata(f.fs.root().join("workspace/_source/blog")).is_ok());
}

#[tokio::test]
async fn m8_list_hides_links_and_scan_reports_them() {
    let f = fixture();
    let listed: Vec<String> =
        f.fs.list(&key("workspace"))
            .await
            .unwrap()
            .into_iter()
            .map(|m| m.key.to_string())
            .collect();
    assert_eq!(listed, ["workspace/_source/index.md"]);

    let listing = f.fs.scan(&key("workspace")).await.unwrap();
    let refused: Vec<(&str, &RefusedReason)> = listing
        .refused
        .iter()
        .map(|r| (r.path.as_str(), &r.reason))
        .collect();
    assert_eq!(
        refused,
        [
            ("workspace/_source/blog", &RefusedReason::Symlink),
            ("workspace/_source/link.md", &RefusedReason::Symlink),
        ]
    );
    // Listing the link itself as a prefix is refused, not followed.
    assert_symlink(f.fs.list(&key("workspace/_source/blog")).await, "list");
}

#[tokio::test]
async fn m8_watch_through_a_link_yields_one_rescan() {
    use futures::StreamExt;
    let f = fixture();
    // The stream ends after the one Rescan, so nothing from the outside
    // folder can follow (D4).
    let changes: Vec<store::Change> = f.fs.watch(&key("workspace/_source/blog")).collect().await;
    assert_eq!(changes, [store::Change::Rescan]);
    let below: Vec<store::Change> =
        f.fs.watch(&key("workspace/_source/blog/sub"))
            .collect()
            .await;
    assert_eq!(below, [store::Change::Rescan]);
}

#[tokio::test]
async fn m8_a_namespace_folder_replaced_by_a_link_is_refused() {
    let f = fixture();
    let cache = f.fs.root().join("cache");
    fs::remove_dir(&cache).unwrap();
    symlink(&f.outside, &cache).unwrap();
    assert_symlink(f.fs.get(&key("cache/secret.md")).await, "get");
    assert_symlink(f.fs.list(&key("cache")).await, "list");
    assert_symlink(
        f.fs.put(&key("cache/x"), "x".into(), Precondition::None)
            .await,
        "put",
    );
    // Reopening refuses the data folder outright.
    assert!(matches!(
        LocalFs::open(f.fs.root()),
        Err(Error::DataFolder { .. })
    ));
}

#[tokio::test]
async fn d4_root_given_through_a_link_is_resolved_once() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("real");
    fs::create_dir(&real).unwrap();
    let via = tmp.path().join("via");
    symlink(&real, &via).unwrap();

    let fs_ = LocalFs::open(&via).unwrap();
    assert_eq!(fs_.root(), fs::canonicalize(&real).unwrap());
    let k = key("workspace/_source/index.md");
    fs_.put(&k, "hello".into(), Precondition::None)
        .await
        .unwrap();
    assert_eq!(&fs_.get(&k).await.unwrap().unwrap().body[..], b"hello");
    assert!(real.join("workspace/_source/index.md").is_file());
}

#[tokio::test]
async fn d4_tempdir_root_works_on_macos_var() {
    // On macOS the temp folder is under /var, a link to /private/var.
    let tmp = tempfile::tempdir().unwrap();
    let fs_ = LocalFs::open(tmp.path()).unwrap();
    assert_eq!(fs_.root(), fs::canonicalize(tmp.path()).unwrap());
    let k = key("state/setup.json");
    fs_.put(&k, "{}".into(), Precondition::IfNoneMatch)
        .await
        .unwrap();
    assert_eq!(fs_.list(&key("state")).await.unwrap().len(), 1);
}
