//! `LocalFs::watch` over `notify` (01 §5.3, D6).
//!
//! A folder that appears under the prefix (created, or moved in) is listed
//! once more by a helper thread, a short delay after its event. Two gaps make
//! that necessary:
//!
//! - inotify (Linux) watches a new folder only after reporting it, so a file
//!   written into it before then (as `put` does when it creates the folder)
//!   gets no event of its own; notify documents this.
//! - FSEvents (macOS) reports a folder moved in, but not what it contains.
//!
//! The delay lets notify add the folder's watch first; anything written after
//! that is reported natively. A listing may repeat changes already reported,
//! which consumers already handle, since `Changed` only says "read it again".

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::mpsc as std_mpsc;
use std::task::{Context, Poll};
use std::thread;
use std::time::{Duration, Instant};

use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures::stream::{self, BoxStream, Stream, StreamExt};
use notify::event::{Event, EventKind, EventKindMask, ModifyKind};
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};

use super::confine::{self, Mode};
use crate::Change;
use crate::key::Key;

/// How long after a new folder's event the helper lists it. notify adds the
/// folder's watch right after it hands the batch of events to us, so this is
/// a wide margin.
const SCAN_DELAY: Duration = Duration::from_millis(200);

/// The most entries one listing reports before it gives up and asks for a
/// rescan instead (a large tree moved in at once).
const MAX_SCAN_ENTRIES: usize = 10_000;

/// Starts watching `<root>/<prefix>`; see `Store::watch` on `LocalFs`.
pub(super) fn watch(root: &Path, prefix: &Key) -> BoxStream<'static, Change> {
    match start(root, prefix) {
        Some(stream) => stream.boxed(),
        None => stream::iter([Change::Rescan]).boxed(),
    }
}

/// The change stream; it owns the watcher, so watching stops when the
/// stream is dropped.
struct WatchStream {
    changes: UnboundedReceiver<Change>,
    _watcher: Box<RecommendedWatcher>,
}

impl Stream for WatchStream {
    type Item = Change;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Change>> {
        self.changes.poll_next_unpin(cx)
    }
}

fn start(root: &Path, prefix: &Key) -> Option<WatchStream> {
    // The prefix folder is checked like any other path: no links (D4).
    let segments: Vec<&str> = prefix.segments().collect();
    let dir = confine::walk_dirs(root, prefix, &segments, Mode::Read).ok()??;

    let (tx, changes) = mpsc::unbounded();
    let (scan_tx, scan_rx) = std_mpsc::channel();
    spawn_scanner(root.to_path_buf(), prefix.clone(), scan_rx, tx.clone()).ok()?;
    let handler_root = root.to_path_buf();
    let handler_prefix = prefix.clone();
    let handler = move |event: notify::Result<Event>| {
        if let Ok(event) = &event {
            for dir in new_dirs(&handler_root, &handler_prefix, event) {
                // The scanner exits only once this handler is dropped.
                let _ = scan_tx.send((Instant::now(), dir));
            }
        }
        for change in to_changes(&handler_root, &handler_prefix, event) {
            // The receiver is gone only once the stream (and so this
            // watcher) is being dropped.
            let _ = tx.unbounded_send(change);
        }
    };
    // Links aren't followed (D4); access events aren't changes.
    let config = Config::default()
        .with_follow_symlinks(false)
        .with_event_kinds(EventKindMask::CORE);
    let mut watcher = RecommendedWatcher::new(handler, config).ok()?;
    watcher.watch(&dir, RecursiveMode::Recursive).ok()?;
    Some(WatchStream {
        changes,
        _watcher: Box::new(watcher),
    })
}

/// Runs the helper that lists new folders (see the module docs). It ends when
/// the watcher, and with it the request sender, is dropped, or when the
/// change stream is gone.
fn spawn_scanner(
    root: PathBuf,
    prefix: Key,
    requests: std_mpsc::Receiver<(Instant, PathBuf)>,
    changes: UnboundedSender<Change>,
) -> std::io::Result<()> {
    thread::Builder::new()
        .name("store-watch-scan".to_owned())
        .spawn(move || {
            while let Ok((seen_at, dir)) = requests.recv() {
                let wait = seen_at
                    .checked_add(SCAN_DELAY)
                    .and_then(|due| due.checked_duration_since(Instant::now()));
                if let Some(wait) = wait {
                    thread::sleep(wait);
                }
                for change in scan_new_dir(&root, &prefix, &dir, MAX_SCAN_ENTRIES) {
                    if changes.unbounded_send(change).is_err() {
                        return;
                    }
                }
            }
        })?;
    Ok(())
}

/// The real folders under `prefix` that an event says may be new: created,
/// moved in, or reported without a kind. Links are not folders here (D4).
fn new_dirs(root: &Path, prefix: &Key, event: &Event) -> Vec<PathBuf> {
    let may_be_new = matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_)) | EventKind::Any
    );
    if !may_be_new {
        return Vec::new();
    }
    event
        .paths
        .iter()
        .filter(|path| key_for(root, path).is_some_and(|key| key.starts_with(prefix)))
        .filter(|path| fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()))
        .cloned()
        .collect()
}

/// Everything below `dir` as `Changed` keys under `prefix`, links listed but
/// not followed (D4), names that aren't keys skipped with what is below them.
/// Past `max` entries it gives one `Rescan` instead. A folder that is gone
/// again lists as nothing; its removal has its own event.
fn scan_new_dir(root: &Path, prefix: &Key, dir: &Path, max: usize) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            if changes.len() >= max {
                return vec![Change::Rescan];
            }
            let path = entry.path();
            let Some(key) = key_for(root, &path) else {
                continue;
            };
            if !key.starts_with(prefix) {
                continue;
            }
            // `DirEntry::file_type` doesn't follow links.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(path);
            }
            changes.push(Change::Changed(key));
        }
    }
    changes
}

/// Maps one notify event to changes under `prefix`.
fn to_changes(root: &Path, prefix: &Key, event: notify::Result<Event>) -> Vec<Change> {
    let Ok(event) = event else {
        return vec![Change::Rescan];
    };
    if event.need_rescan() {
        return vec![Change::Rescan];
    }
    if matches!(event.kind, EventKind::Access(_)) {
        return Vec::new();
    }
    let mut changes = Vec::new();
    for path in &event.paths {
        let Some(key) = key_for(root, path) else {
            continue;
        };
        if !key.starts_with(prefix) {
            continue;
        }
        let change = if fs::symlink_metadata(path).is_ok() {
            Change::Changed(key)
        } else {
            Change::Removed(key)
        };
        if !changes.contains(&change) {
            changes.push(change);
        }
    }
    changes
}

/// The key for an absolute path under `root`, if it is one. Paths in
/// `tmp/` (or anywhere outside the namespaces) and invalid names give `None`.
fn key_for(root: &Path, path: &Path) -> Option<Key> {
    let relative = path.strip_prefix(root).ok()?;
    let mut text = String::new();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return None;
        };
        if !text.is_empty() {
            text.push('/');
        }
        text.push_str(part.to_str()?);
    }
    Key::parse(&text).ok()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn d6_event_paths_map_to_keys() {
        let root = PathBuf::from("/data");
        let key = |p: &str| key_for(&root, &root.join(p)).map(|k| k.to_string());
        assert_eq!(
            key("workspace/_source/a.md").as_deref(),
            Some("workspace/_source/a.md")
        );
        assert_eq!(key("workspace").as_deref(), Some("workspace"));
        assert_eq!(key("tmp/put-1-2.tmp"), None);
        assert_eq!(key("git/HEAD"), None);
        assert_eq!(key("workspace/CON"), None);
        assert_eq!(key_for(&root, Path::new("/elsewhere/workspace/x")), None);
    }

    #[test]
    fn d6_errors_and_rescan_flags_become_rescan() {
        let root = PathBuf::from("/data");
        let prefix = Key::parse("workspace").unwrap();
        let err = notify::Error::generic("boom");
        assert_eq!(to_changes(&root, &prefix, Err(err)), vec![Change::Rescan]);
        let flagged = Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
        assert_eq!(
            to_changes(&root, &prefix, Ok(flagged)),
            vec![Change::Rescan]
        );
    }

    /// Only folders that may be new, under the prefix and not links, are
    /// listed again (D4, D6).
    #[test]
    fn d6_new_dirs_are_created_or_moved_in_real_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("workspace/blog")).unwrap();
        fs::create_dir_all(root.join("state/jobs")).unwrap();
        fs::write(root.join("workspace/a.md"), b"x").unwrap();
        let prefix = Key::parse("workspace").unwrap();
        let event = |kind: EventKind, p: &str| Event::new(kind).add_path(root.join(p));
        let create = EventKind::Create(notify::event::CreateKind::Folder);
        let moved = EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::To));
        let data = EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any));

        assert_eq!(
            new_dirs(root, &prefix, &event(create, "workspace/blog")),
            vec![root.join("workspace/blog")]
        );
        assert_eq!(
            new_dirs(root, &prefix, &event(moved, "workspace/blog")).len(),
            1
        );
        assert!(new_dirs(root, &prefix, &event(data, "workspace/blog")).is_empty());
        assert!(new_dirs(root, &prefix, &event(create, "workspace/a.md")).is_empty());
        assert!(new_dirs(root, &prefix, &event(create, "state/jobs")).is_empty());
        assert!(new_dirs(root, &prefix, &event(create, "workspace/gone")).is_empty());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("state"), root.join("workspace/link")).unwrap();
            assert!(new_dirs(root, &prefix, &event(create, "workspace/link")).is_empty());
        }
    }

    /// A new folder's listing reports files and folders below it, lists a
    /// link without following it, skips names that aren't keys, and turns
    /// into one `Rescan` past the cap (D4, D6).
    #[test]
    fn d6_new_dir_scan_lists_the_tree_without_following_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let tree = root.join("workspace/_source/blog");
        fs::create_dir_all(tree.join("2026")).unwrap();
        fs::write(tree.join("post.md"), b"x").unwrap();
        fs::write(tree.join("2026/deep.md"), b"x").unwrap();
        fs::write(tree.join("CON"), b"x").unwrap();
        fs::create_dir_all(root.join("state/secret")).unwrap();
        fs::write(root.join("state/secret/s.json"), b"x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("state/secret"), tree.join("link")).unwrap();
        let prefix = Key::parse("workspace").unwrap();

        let mut found: Vec<String> = scan_new_dir(root, &prefix, &tree, MAX_SCAN_ENTRIES)
            .into_iter()
            .map(|change| match change {
                Change::Changed(key) => key.to_string(),
                other => panic!("{other:?}"),
            })
            .collect();
        found.sort();
        let mut expected = vec![
            "workspace/_source/blog/2026",
            "workspace/_source/blog/2026/deep.md",
            "workspace/_source/blog/post.md",
        ];
        if cfg!(unix) {
            expected.push("workspace/_source/blog/link");
        }
        expected.sort_unstable();
        assert_eq!(found, expected);

        assert_eq!(scan_new_dir(root, &prefix, &tree, 2), vec![Change::Rescan]);
        assert!(scan_new_dir(root, &prefix, &root.join("workspace/gone"), 10).is_empty());
    }

    #[test]
    fn d6_events_outside_the_prefix_are_dropped() {
        let root = PathBuf::from("/data");
        let prefix = Key::parse("workspace/_source").unwrap();
        let event = Event::new(EventKind::Any)
            .add_path(root.join("workspace/other/x"))
            .add_path(root.join("tmp/put-1-1.tmp"));
        assert!(to_changes(&root, &prefix, Ok(event)).is_empty());
    }
}
