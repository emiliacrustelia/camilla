//! 04 T5.6 data-folder safety: `LocalFs::open` claims only an empty folder
//! or one with the `.site-editor-data` marker, so a mistaken
//! `SITE_EDITOR_DATA_DIR` (`$HOME`, `.`) is refused before anything changes,
//! and only the store's own temp files are deleted from `tmp/` (02 J8.1, D6).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;

use store::{DATA_FOLDER_MARKER, Error, Key, LocalFs, Precondition, Store};

/// Every path below `dir` (relative, sorted), with file contents.
fn tree(dir: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let rel = path
                .strip_prefix(dir)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                stack.push(path);
                out.push((rel, None));
            } else if meta.is_file() {
                out.push((rel, Some(fs::read(&path).unwrap())));
            } else {
                out.push((rel, None));
            }
        }
    }
    out.sort();
    out
}

fn key(s: &str) -> Key {
    Key::parse(s).unwrap()
}

#[test]
fn t5_6_missing_and_empty_folders_are_claimed_with_a_marker() {
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty");
    fs::create_dir(&empty).unwrap();
    for root in [dir.path().join("missing/data"), empty] {
        let store = LocalFs::open(&root).unwrap();
        let marker = store.layout().marker();
        assert_eq!(marker, store.root().join(DATA_FOLDER_MARKER));
        let meta = fs::symlink_metadata(&marker).unwrap();
        assert!(meta.is_file());
        assert!(
            fs::read(&marker)
                .unwrap()
                .starts_with(b"site-editor data folder")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        }
    }
}

#[test]
fn t5_6_unmarked_non_empty_folder_is_refused_and_untouched() {
    // Stands in for `$HOME` or `.`: files, a `tmp/` with a name the store
    // would otherwise delete, and an open mode.
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir_all(home.join("tmp")).unwrap();
    fs::write(home.join("notes.txt"), b"mine").unwrap();
    fs::write(home.join("tmp/put-1-2.tmp"), b"not the store's").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let before = tree(&home);

    assert!(matches!(
        LocalFs::open(&home),
        Err(Error::DataFolder { .. })
    ));
    assert_eq!(tree(&home), before, "the folder changed");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&home).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "the folder's mode changed");
    }
}

#[tokio::test]
async fn t5_6_marked_folder_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let k = key("workspace/_source/index.md");
    {
        let store = LocalFs::open(dir.path()).unwrap();
        store
            .put(&k, "kept".into(), Precondition::None)
            .await
            .unwrap();
    }
    let store = LocalFs::open(dir.path()).unwrap();
    assert_eq!(&store.get(&k).await.unwrap().unwrap().body[..], b"kept");
}

#[test]
fn t5_6_only_store_temp_files_are_removed_from_tmp() {
    let dir = tempfile::tempdir().unwrap();
    let tmp = LocalFs::open(dir.path()).unwrap().layout().tmp();
    fs::write(tmp.join("put-12-3.tmp"), b"ours").unwrap();
    for foreign in ["put-1-2.tmp.bak", "put-x-1.tmp", "notes.txt"] {
        fs::write(tmp.join(foreign), b"foreign").unwrap();
    }
    // A folder with a temp-like name is neither removed nor entered.
    fs::create_dir(tmp.join("put-4-5.tmp")).unwrap();
    fs::write(tmp.join("put-4-5.tmp/put-6-7.tmp"), b"inside").unwrap();
    #[cfg(unix)]
    {
        // A link with a temp-like name: not removed, its target untouched.
        fs::write(dir.path().join("target.txt"), b"target").unwrap();
        std::os::unix::fs::symlink(dir.path().join("target.txt"), tmp.join("put-8-9.tmp")).unwrap();
    }

    LocalFs::open(dir.path()).unwrap();
    let mut left: Vec<String> = tree(&tmp).into_iter().map(|(p, _)| p).collect();
    left.sort();
    let mut expected = vec![
        "notes.txt",
        "put-1-2.tmp.bak",
        "put-4-5.tmp",
        "put-4-5.tmp/put-6-7.tmp",
        "put-x-1.tmp",
    ];
    if cfg!(unix) {
        expected.push("put-8-9.tmp");
    }
    expected.sort_unstable();
    assert_eq!(left, expected);
    #[cfg(unix)]
    assert_eq!(fs::read(dir.path().join("target.txt")).unwrap(), b"target");
}

#[test]
fn t5_6_marker_that_is_not_a_regular_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join(DATA_FOLDER_MARKER)).unwrap();
    assert!(matches!(
        LocalFs::open(dir.path()),
        Err(Error::DataFolder { entry, .. }) if entry == DATA_FOLDER_MARKER
    ));
}

#[cfg(unix)]
#[test]
fn t5_6_marker_link_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    drop(LocalFs::open(&data).unwrap());
    let marker = data.join(DATA_FOLDER_MARKER);
    fs::rename(&marker, dir.path().join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("elsewhere"), &marker).unwrap();
    assert!(matches!(
        LocalFs::open(&data),
        Err(Error::DataFolder { entry, .. }) if entry == DATA_FOLDER_MARKER
    ));
}

#[test]
fn t5_6_marker_is_never_a_key() {
    assert!(Key::parse(DATA_FOLDER_MARKER).is_err());
    assert!(Key::parse(&format!("workspace/../{DATA_FOLDER_MARKER}")).is_err());
}

#[test]
fn t5_6_a_folder_holding_only_ds_store_counts_as_empty() {
    // A folder just made in macOS Finder may already hold `.DS_Store`.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("fresh");
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".DS_Store"), b"finder").unwrap();
    let store = LocalFs::open(&root).unwrap();
    assert!(store.layout().marker().is_file());
    assert_eq!(fs::read(root.join(".DS_Store")).unwrap(), b"finder");

    // Anything else still makes it someone else's folder.
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join(".DS_Store"), b"finder").unwrap();
    fs::write(other.join("notes.txt"), b"mine").unwrap();
    assert!(LocalFs::open(&other).is_err());
    assert!(!other.join(DATA_FOLDER_MARKER).exists());
}
