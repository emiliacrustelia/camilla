//! Atomic writes and crash recovery (01 §5.3, 02 J8.1, D6): an interrupted
//! write leaves the old file, temp files live only in `<data>/tmp/` and are
//! deleted at the next open.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;

use store::{Key, LocalFs, Precondition, Store};

fn key(s: &str) -> Key {
    Key::parse(s).unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn j8_interrupted_write_leaves_the_old_file_and_reopen_empties_tmp() {
    let dir = tempfile::tempdir().unwrap();
    let k = key("workspace/_source/index.md");
    let old = {
        let fs = LocalFs::open(dir.path()).unwrap();
        fs.put(&k, "old".into(), Precondition::None).await.unwrap()
    };

    // A crash mid-write: the temp file holds part of the new body, the
    // rename never happened. Also a leftover folder and a link.
    let tmp = dir.path().join("tmp");
    fs::write(tmp.join("put-999-0.tmp"), b"new, but cut sh").unwrap();
    fs::create_dir(tmp.join("leftover")).unwrap();
    fs::write(tmp.join("leftover/x"), b"x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join("workspace"), tmp.join("link")).unwrap();

    let fs = LocalFs::open(dir.path()).unwrap();
    let object = fs.get(&k).await.unwrap().unwrap();
    assert_eq!(&object.body[..], b"old");
    assert_eq!(object.meta.etag, Some(old));
    assert!(
        names(&fs.root().join("tmp")).is_empty(),
        "tmp/ was not emptied"
    );
    // Removing the link in tmp/ removed the link, not what it pointed to.
    assert!(fs.root().join("workspace/_source/index.md").is_file());
}

#[tokio::test]
async fn d6_temp_files_never_sit_next_to_the_target() {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    let k = key("workspace/_source/blog/post.md");
    for (i, pre) in [Precondition::IfNoneMatch, Precondition::None]
        .into_iter()
        .enumerate()
    {
        fs.put(&k, format!("body {i}").into(), pre).await.unwrap();
        assert_eq!(
            names(&fs.root().join("workspace/_source/blog")),
            ["post.md"]
        );
        // Temp files are gone after a successful write, too.
        assert!(names(&fs.root().join("tmp")).is_empty());
    }
}

#[tokio::test]
async fn d6_failed_write_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    let k = key("workspace/a.md");
    fs.put(&k, "a".into(), Precondition::None).await.unwrap();
    fs.put(&k, "b".into(), Precondition::IfNoneMatch)
        .await
        .unwrap_err();
    assert!(names(&fs.root().join("tmp")).is_empty());
    assert_eq!(&fs.get(&k).await.unwrap().unwrap().body[..], b"a");
}

#[tokio::test]
async fn d6_successful_put_replaces_the_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    let k = key("cache/render/page.html");
    fs.put(&k, "a much longer first version".into(), Precondition::None)
        .await
        .unwrap();
    let etag = fs
        .put(&k, "short".into(), Precondition::None)
        .await
        .unwrap();
    let object = fs.get(&k).await.unwrap().unwrap();
    assert_eq!(&object.body[..], b"short");
    assert_eq!(object.meta.size, 5);
    assert_eq!(object.meta.etag, Some(etag));
    assert_eq!(
        fs::read(fs.root().join("cache/render/page.html")).unwrap(),
        b"short"
    );
}

#[tokio::test]
async fn d5_open_leaves_git_and_run_alone() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("git/objects")).unwrap();
    fs::write(dir.path().join("git/HEAD"), b"ref: refs/heads/main\n").unwrap();
    fs::create_dir(dir.path().join("run")).unwrap();
    fs::write(dir.path().join("run/lock"), b"1").unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    assert_eq!(
        names(fs.root()),
        [
            "cache",
            "git",
            "modules",
            "run",
            "state",
            "tmp",
            "workspace"
        ]
    );
    assert!(fs.layout().git().join("HEAD").is_file());
    assert!(fs.layout().run().join("lock").is_file());
    assert_eq!(fs.layout().workspace(), fs.root().join("workspace"));
    assert_eq!(fs.layout().tmp(), fs.root().join("tmp"));
}
