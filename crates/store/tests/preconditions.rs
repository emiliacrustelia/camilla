//! ETags and preconditions (01 §5.3, D6): sha256 ETags, `If-None-Match`
//! create, `If-Match` replace and delete, missing objects.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use bytes::Bytes;
use store::{ETag, Error, Key, LocalFs, Precondition, Store};

fn open() -> (tempfile::TempDir, LocalFs) {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    (dir, fs)
}

fn key(s: &str) -> Key {
    Key::parse(s).unwrap()
}

fn assert_precondition_failed<T: std::fmt::Debug>(result: store::Result<T>) {
    assert!(
        matches!(result, Err(Error::PreconditionFailed { .. })),
        "expected PreconditionFailed, got {result:?}"
    );
}

#[tokio::test]
async fn d6_etag_is_lowercase_hex_sha256() {
    let (_dir, fs) = open();
    let k = key("workspace/abc.txt");
    let etag = fs.put(&k, "abc".into(), Precondition::None).await.unwrap();
    assert_eq!(
        etag.as_str(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let object = fs.get(&k).await.unwrap().unwrap();
    assert_eq!(object.meta.etag.as_ref(), Some(&etag));
    assert_eq!(object.meta.size, 3);
    let meta = fs.head(&k).await.unwrap().unwrap();
    assert_eq!(meta.etag, Some(etag));
    assert_eq!(meta.size, 3);
    // `list` never hashes (D6).
    assert_eq!(fs.list(&key("workspace")).await.unwrap()[0].etag, None);
}

#[tokio::test]
async fn d6_if_none_match_creates_once() {
    let (_dir, fs) = open();
    let k = key("workspace/_source/blog/a.md");
    fs.put(&k, "first".into(), Precondition::IfNoneMatch)
        .await
        .unwrap();
    assert_precondition_failed(fs.put(&k, "second".into(), Precondition::IfNoneMatch).await);
    assert_eq!(&fs.get(&k).await.unwrap().unwrap().body[..], b"first");
}

#[tokio::test]
async fn d6_if_match_right_wrong_and_missing() {
    let (_dir, fs) = open();
    let k = key("workspace/_source/a.md");
    let v1 = fs.put(&k, "v1".into(), Precondition::None).await.unwrap();

    // Right ETag: replaced, new ETag returned.
    let v2 = fs
        .put(&k, "v2".into(), Precondition::IfMatch(v1.clone()))
        .await
        .unwrap();
    assert_ne!(v1, v2);
    assert_eq!(&fs.get(&k).await.unwrap().unwrap().body[..], b"v2");

    // Stale ETag: refused, file unchanged.
    assert_precondition_failed(fs.put(&k, "v3".into(), Precondition::IfMatch(v1)).await);
    assert_eq!(&fs.get(&k).await.unwrap().unwrap().body[..], b"v2");

    // Missing object (and missing folder): refused, nothing created.
    let missing = key("workspace/_source/none/b.md");
    assert_precondition_failed(
        fs.put(&missing, "x".into(), Precondition::IfMatch(v2))
            .await,
    );
    assert!(fs.get(&missing).await.unwrap().is_none());
    assert!(!fs.root().join("workspace/_source/none").exists());
}

#[tokio::test]
async fn d6_delete_honours_if_match() {
    let (_dir, fs) = open();
    let k = key("workspace/_source/a.md");
    let etag = fs.put(&k, "keep".into(), Precondition::None).await.unwrap();

    assert_precondition_failed(
        fs.delete(&k, Precondition::IfMatch(ETag::new("0".repeat(64))))
            .await,
    );
    assert_eq!(&fs.get(&k).await.unwrap().unwrap().body[..], b"keep");

    assert!(matches!(
        fs.delete(&k, Precondition::IfNoneMatch).await,
        Err(Error::UnsupportedPrecondition { .. })
    ));
    assert!(fs.get(&k).await.unwrap().is_some());

    fs.delete(&k, Precondition::IfMatch(etag.clone()))
        .await
        .unwrap();
    assert!(fs.get(&k).await.unwrap().is_none());
    // Gone: If-Match now fails; an unconditional delete succeeds.
    assert_precondition_failed(fs.delete(&k, Precondition::IfMatch(etag)).await);
    fs.delete(&k, Precondition::None).await.unwrap();
}

#[tokio::test]
async fn d6_get_and_head_on_missing_are_none() {
    let (_dir, fs) = open();
    for k in ["workspace/none.md", "modules/a/b/c/d.toml", "cache/x"] {
        assert!(fs.get(&key(k)).await.unwrap().is_none(), "{k}");
        assert!(fs.head(&key(k)).await.unwrap().is_none(), "{k}");
    }
}

#[tokio::test]
async fn d6_folders_are_not_objects() {
    let (_dir, fs) = open();
    fs.put(&key("workspace/a/b.md"), "x".into(), Precondition::None)
        .await
        .unwrap();
    let folder = key("workspace/a");
    assert!(matches!(fs.get(&folder).await, Err(Error::NotAFile { .. })));
    assert!(matches!(
        fs.put(&folder, "x".into(), Precondition::None).await,
        Err(Error::NotAFile { .. })
    ));
    // A file where a folder is needed.
    assert!(matches!(
        fs.put(&key("workspace/a/b.md/c"), "x".into(), Precondition::None)
            .await,
        Err(Error::NotADirectory { .. })
    ));
}

#[tokio::test]
async fn d6_concurrent_if_none_match_has_one_winner() {
    let (_dir, fs) = open();
    let k = key("workspace/race.md");
    let mut tasks = Vec::new();
    for i in 0..16 {
        let fs = fs.clone();
        let k = k.clone();
        tasks.push(tokio::spawn(async move {
            fs.put(
                &k,
                Bytes::from(format!("writer {i}")),
                Precondition::IfNoneMatch,
            )
            .await
        }));
    }
    let mut winners = 0;
    for task in tasks {
        match task.await.unwrap() {
            Ok(_) => winners += 1,
            Err(Error::PreconditionFailed { .. }) => {}
            Err(e) => panic!("unexpected error {e}"),
        }
    }
    assert_eq!(winners, 1);
}
