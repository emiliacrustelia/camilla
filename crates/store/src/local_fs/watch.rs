//! `LocalFs::watch` over `notify` (01 §5.3, D6).

use std::fs;
use std::path::{Component, Path};
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::channel::mpsc::{self, UnboundedReceiver};
use futures::stream::{self, BoxStream, Stream, StreamExt};
use notify::event::{Event, EventKind, EventKindMask};
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};

use super::confine::{self, Mode};
use crate::Change;
use crate::key::Key;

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
    let handler_root = root.to_path_buf();
    let handler_prefix = prefix.clone();
    let handler = move |event: notify::Result<Event>| {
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
