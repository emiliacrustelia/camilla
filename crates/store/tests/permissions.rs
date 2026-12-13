//! 04 T5.5: the data folder and every folder the store creates are 0700,
//! files 0600, so other OS users can't read drafts.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use store::{Key, LocalFs, Namespace, Precondition, Store};

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn t5_5_root_is_tightened_to_0700_at_open() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("data");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();

    let store = LocalFs::open(&root).unwrap();
    assert_eq!(mode(store.root()), 0o700);
    for ns in Namespace::ALL {
        assert_eq!(mode(&store.root().join(ns.as_str())), 0o700, "{ns}");
    }
    assert_eq!(mode(&store.layout().tmp()), 0o700);
    assert_eq!(mode(&store.layout().marker()), 0o600);

    // Loosened later (umask, a copy): the next open tightens them again.
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(root.join("workspace"), fs::Permissions::from_mode(0o755)).unwrap();
    let store = LocalFs::open(&root).unwrap();
    assert_eq!(mode(store.root()), 0o700);
    assert_eq!(mode(&store.layout().workspace()), 0o700);
}

#[tokio::test]
async fn t5_5_new_root_is_created_0700() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("a/b/data");
    let store = LocalFs::open(&root).unwrap();
    assert_eq!(mode(store.root()), 0o700);
}

#[tokio::test]
async fn t5_5_created_folders_are_0700_and_files_0600() {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalFs::open(dir.path()).unwrap();
    let k = Key::parse("workspace/_source/blog/2026/post.md").unwrap();
    store.put(&k, "x".into(), Precondition::None).await.unwrap();
    let ws = store.root().join("workspace");
    for folder in ["_source", "_source/blog", "_source/blog/2026"] {
        assert_eq!(mode(&ws.join(folder)), 0o700, "{folder}");
    }
    assert_eq!(mode(&ws.join("_source/blog/2026/post.md")), 0o600);

    // A replaced file and an If-None-Match create are 0600 as well.
    store.put(&k, "y".into(), Precondition::None).await.unwrap();
    assert_eq!(mode(&ws.join("_source/blog/2026/post.md")), 0o600);
    let created = Key::parse("state/jobs.json").unwrap();
    store
        .put(&created, "[]".into(), Precondition::IfNoneMatch)
        .await
        .unwrap();
    assert_eq!(mode(&store.root().join("state/jobs.json")), 0o600);
}
