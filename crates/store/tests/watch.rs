//! `Store::watch` on `LocalFs` (01 §5.3, D6): writes and deletes show up as
//! `Changed` and `Removed`; temp files never do.
//!
//! FSEvents (macOS) can lag and coalesce, so each check drains the stream
//! until the expected change arrives or a generous deadline passes.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::future::{Either, select};
use futures::stream::BoxStream;
use store::{Change, Key, LocalFs, Precondition, Store};

const DEADLINE: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_millis(100);

fn key(s: &str) -> Key {
    Key::parse(s).unwrap()
}

/// Drains `changes` until one equals `expected`. Returns what was seen
/// before it, or an error at the deadline or the stream's end.
async fn expect_change(
    changes: &mut BoxStream<'static, Change>,
    expected: &Change,
) -> Result<Vec<Change>, String> {
    let start = Instant::now();
    let mut seen = Vec::new();
    while start.elapsed() < DEADLINE {
        // tokio's timer isn't enabled for this crate; a short blocking
        // sleep on the blocking pool serves as the tick.
        let tick = tokio::task::spawn_blocking(|| std::thread::sleep(TICK));
        match select(changes.next(), tick).await {
            Either::Left((Some(change), _)) if change == *expected => return Ok(seen),
            Either::Left((Some(change), _)) => seen.push(change),
            Either::Left((None, _)) => return Err(format!("the stream ended; saw {seen:?}")),
            Either::Right(_) => {}
        }
    }
    Err(format!("no {expected:?} within {DEADLINE:?}; saw {seen:?}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn d6_put_and_delete_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    let k = key("workspace/_source/blog/post.md");
    let mut changes = fs.watch(&key("workspace"));

    fs.put(&k, "hello".into(), Precondition::None)
        .await
        .unwrap();
    let seen = expect_change(&mut changes, &Change::Changed(k.clone()))
        .await
        .unwrap();
    for change in &seen {
        if let Change::Changed(other) | Change::Removed(other) = change {
            assert!(other.starts_with(&key("workspace")), "{other}");
        }
    }

    fs.delete(&k, Precondition::None).await.unwrap();
    expect_change(&mut changes, &Change::Removed(k.clone()))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn d6_changes_outside_the_prefix_are_not_reported() {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    fs.put(
        &key("workspace/_source/first.md"),
        "x".into(),
        Precondition::None,
    )
    .await
    .unwrap();
    let mut changes = fs.watch(&key("workspace/_source"));
    // Writes outside the prefix first, then one inside.
    fs.put(&key("state/jobs.json"), "[]".into(), Precondition::None)
        .await
        .unwrap();
    fs.put(&key("workspace/other.md"), "x".into(), Precondition::None)
        .await
        .unwrap();
    let k = key("workspace/_source/index.md");
    fs.put(&k, "x".into(), Precondition::None).await.unwrap();
    let seen = expect_change(&mut changes, &Change::Changed(k))
        .await
        .unwrap();
    for change in seen {
        match change {
            Change::Changed(other) | Change::Removed(other) => {
                assert!(other.starts_with(&key("workspace/_source")), "{other}");
            }
            Change::Rescan => {}
        }
    }
}

#[tokio::test]
async fn d6_watching_a_missing_folder_yields_one_rescan() {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    let changes: Vec<Change> = fs.watch(&key("workspace/none")).collect().await;
    assert_eq!(changes, [Change::Rescan]);
}

/// A folder moved in whole is listed, so the files inside it are reported
/// too: FSEvents reports only the folder, and inotify adds its watch only
/// after the move (D6).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn d6_files_in_a_folder_moved_in_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let fs = LocalFs::open(&data).unwrap();
    fs.put(
        &key("workspace/_source/index.md"),
        "x".into(),
        Precondition::None,
    )
    .await
    .unwrap();
    let mut changes = fs.watch(&key("workspace"));

    // Built outside the data folder, on the same volume, then moved in.
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(outside.join("notes/2026")).unwrap();
    std::fs::write(outside.join("notes/2026/deep.md"), b"x").unwrap();
    std::fs::rename(&outside, fs.root().join("workspace/_source/moved")).unwrap();

    let deep = key("workspace/_source/moved/notes/2026/deep.md");
    expect_change(&mut changes, &Change::Changed(deep))
        .await
        .unwrap();
}
