//! `camilla doctor` (phase 14 task 10, plan decisions L and N): read-only
//! checks of the data folder, the single instance and the bind. Later
//! phases add their own checks.

use std::path::Path;

use crate::instance::{self, Request, Response};
use crate::{bind, platform};

/// How a check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Fine.
    Ok,
    /// Works, but the owner should know.
    Warn,
    /// Doesn't work.
    Fail,
}

/// One check's result.
#[derive(Debug, Clone)]
pub struct Check {
    /// What was checked.
    pub name: &'static str,
    /// How it came out.
    pub level: Level,
    /// The details, one sentence.
    pub detail: String,
}

fn check(name: &'static str, level: Level, detail: impl Into<String>) -> Check {
    Check {
        name,
        level,
        detail: detail.into(),
    }
}

/// Runs every check on the data folder `data`. Changes nothing on disk.
pub async fn checks(data: &Path) -> Vec<Check> {
    let mut out = vec![data_folder(data)];
    if data.is_dir() {
        out.push(match platform::shared_filesystem(data) {
            Ok(None) => check(
                "file system",
                Level::Ok,
                "the data folder is on a local file system",
            ),
            Ok(Some(kind)) => check(
                "file system",
                Level::Warn,
                format!(
                    "the data folder is on a {kind} file system, where locking and change \
                     watching aren't reliable; use a folder on a local disk"
                ),
            ),
            Err(e) => check("file system", Level::Warn, format!("can't tell: {e}")),
        });
    }
    let run = store::DataLayout::new(data).run();
    out.push(if run.is_dir() {
        match instance::request(&run, &Request::Status).await {
            Ok(Response::Status { port, pid }) => check(
                "instance",
                Level::Ok,
                format!("camilla is running (process {pid}) on 127.0.0.1:{port}"),
            ),
            Ok(_) | Err(_) => check(
                "instance",
                Level::Ok,
                "no camilla is running on this data folder",
            ),
        }
    } else {
        check(
            "instance",
            Level::Ok,
            "no camilla has run on this data folder yet",
        )
    });
    out.push(match bind::bind(bind::LOOPBACK).await {
        Ok(_) => check(
            "listening",
            Level::Ok,
            "the editor can listen on 127.0.0.1, and only there",
        ),
        Err(e) => check("listening", Level::Fail, e.to_string()),
    });
    if data.join(store::DATA_FOLDER_MARKER).is_file() {
        out.push(data_items(data));
    }
    out.push(privileges(platform::privilege()));
    out.push(match platform::harden_process() {
        Ok(h) => hardening(h),
        Err(e) => check("hardening", Level::Warn, format!("it failed: {e}")),
    });
    out
}

/// Whether this process runs as an ordinary user (phase 14 decision 6).
fn privileges(p: std::io::Result<platform::Privilege>) -> Check {
    let name = "privileges";
    match p {
        Ok(platform::Privilege::Normal) => check(
            name,
            Level::Ok,
            "this command runs as an ordinary user, as camilla should",
        ),
        Ok(p @ platform::Privilege::ElevatedByChoice) => check(
            name,
            Level::Warn,
            format!(
                "{} `camilla open` and `camilla serve` refuse to start like this.",
                crate::serve::admin_text(p)
            ),
        ),
        Ok(p) => check(name, Level::Warn, crate::serve::admin_text(p)),
        Err(e) => check(name, Level::Warn, format!("can't tell: {e}")),
    }
}

/// Whether every item directly inside the data folder is the user's
/// (phase 14 decision 6; T5.5). Unix: an item another user (root, after a
/// `sudo` run) owns can't be changed by camilla ([`foreign_items`]).
/// Windows: the check the service runs at every start
/// ([`platform::check_private_tree`]).
fn data_items(data: &Path) -> Check {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let me = platform::current_uid();
        if me == 0 {
            return check(
                ITEMS,
                Level::Warn,
                "run `camilla doctor` as yourself, without sudo, to check who owns them",
            );
        }
        let entries = match std::fs::read_dir(data) {
            Ok(e) => e,
            Err(e) => return check(ITEMS, Level::Warn, format!("can't be listed: {e}")),
        };
        // DirEntry::metadata doesn't follow a symlink on unix.
        let items = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some(Item {
                    name: e.file_name().to_string_lossy().into_owned(),
                    uid: m.uid(),
                    // A hard link, symlink, socket or fifo: the chown
                    // skips them; deleting them is the fix.
                    delete: !(m.is_dir() || (m.is_file() && m.nlink() == 1)),
                })
            })
            .collect();
        foreign_items(data, me, items)
    }
    #[cfg(windows)]
    {
        match platform::check_private_tree(data, false) {
            Ok(()) => check(ITEMS, Level::Ok, "all of them are private to you"),
            Err(e) => check(ITEMS, Level::Fail, e.to_string()),
        }
    }
}

const ITEMS: &str = "data folder items";

/// One item directly inside the data folder (unix), for [`foreign_items`].
#[cfg(unix)]
#[derive(Debug)]
struct Item {
    name: String,
    uid: u32,
    /// Neither a folder nor a regular file with one name: a hard link,
    /// symlink, socket or fifo.
    delete: bool,
}

/// The data folder items check (unix, phase 14 decision 6), for the user
/// `me`. Items another user owns are named, with what to do:
///
/// - a hard link, symlink, socket or fifo: delete it with `rm`, which needs
///   no sudo in the user's own folder. A hard link is never offered to
///   `chown`: giving the user a hard link to a file root runs would give
///   them root (macOS has no `protected_hardlinks`; security review of
///   decision 6);
/// - another item root owns: a `chown` as root of what root owns in the
///   data folder, skipping hard links and symlinks and staying on its file
///   system, never `chown -R`. It names the user by number, which every
///   shell reads the same way;
/// - an item another ordinary user owns: named only.
///
/// Names are shown with control and bidi characters replaced
/// ([`shown`]), so a name can't rewrite what the terminal shows.
#[cfg(unix)]
fn foreign_items(data: &Path, me: u32, items: Vec<Item>) -> Check {
    let (mut links, mut root, mut other) = (Vec::new(), Vec::new(), Vec::new());
    for item in items.into_iter().filter(|i| i.uid != me) {
        if item.delete {
            links.push(item.name);
        } else if item.uid == 0 {
            root.push(item.name);
        } else {
            other.push(item.name);
        }
    }
    if links.is_empty() && root.is_empty() && other.is_empty() {
        return check(ITEMS, Level::Ok, "all of them are yours");
    }
    let list = |mut names: Vec<String>| {
        names.sort();
        names
            .iter()
            .map(|n| shown(n))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut says = Vec::new();
    if !links.is_empty() {
        says.push(format!(
            "{} are links or special files of another user; delete them with rm (no sudo)",
            list(links)
        ));
    }
    if !root.is_empty() {
        says.push(format!(
            "{} belong to root (after a run with sudo?), so camilla can't change them; give \
             them back with: sudo find {} -xdev -user 0 \\( -type d -o -type f -links 1 \\) \
             -exec chown -h {me} {{}} +",
            list(root),
            sh_quote(&data.to_string_lossy())
        ));
    }
    if !other.is_empty() {
        says.push(format!(
            "{} belong to another user, so camilla can't change them",
            list(other)
        ));
    }
    check(ITEMS, Level::Warn, says.join("; "))
}

/// `name` with control characters (C0, DEL, C1) and bidi controls replaced
/// by `?`, for a terminal.
#[cfg(unix)]
fn shown(name: &str) -> String {
    name.chars()
        .map(|c| {
            let bidi = matches!(c, '\u{200e}' | '\u{200f}' | '\u{061c}')
                || ('\u{202a}'..='\u{202e}').contains(&c)
                || ('\u{2066}'..='\u{2069}').contains(&c);
            if c.is_control() || bidi { '?' } else { c }
        })
        .collect()
}

/// `s` as one single-quoted shell word.
#[cfg(unix)]
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// What [`platform::harden_process`] did in this process, in words (04
/// M2): the editor service does the same at start.
fn hardening(h: platform::Hardened) -> Check {
    if cfg!(windows) {
        return check("hardening", Level::Ok, "nothing to turn off on Windows yet");
    }
    let mut said = vec![if h.core_dumps_off {
        "core dumps off"
    } else {
        "core dumps on"
    }];
    let mut ok = h.core_dumps_off;
    if cfg!(target_os = "linux") {
        said.push(if h.dumpable_off {
            "its memory closed to your other processes"
        } else {
            "its memory open to your other processes"
        });
        ok &= h.dumpable_off;
    }
    let level = if ok { Level::Ok } else { Level::Warn };
    check(
        "hardening",
        level,
        format!("camilla can run with {}", said.join("; ")),
    )
}

fn data_folder(data: &Path) -> Check {
    let name = "data folder";
    let meta = match std::fs::symlink_metadata(data) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return check(
                name,
                Level::Ok,
                "not created yet; `camilla open` creates it",
            );
        }
        Err(e) => return check(name, Level::Fail, format!("can't be read: {e}")),
    };
    if !meta.is_dir() {
        return check(name, Level::Fail, "it isn't a folder");
    }
    if !data.join(store::DATA_FOLDER_MARKER).is_file() {
        return check(
            name,
            Level::Fail,
            format!(
                "it has no {} marker, so it isn't a camilla data folder",
                store::DATA_FOLDER_MARKER
            ),
        );
    }
    // Unix: owned by this user, no group or other bits. Windows: owned by
    // this user, a protected DACL whose only entry is this user (T5.5).
    match platform::dir_is_private(data) {
        Ok(true) => check(name, Level::Ok, "private to this user"),
        Ok(false) => check(
            name,
            Level::Fail,
            "other users can reach it; `camilla open` makes it private again",
        ),
        Err(e) => check(
            name,
            Level::Fail,
            format!("its permissions can't be read: {e}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Phase 14 decision 6: the privileges line is ok only for an ordinary
    /// user, and names the refusal for a chosen elevation.
    #[test]
    fn d6_privileges_line() {
        assert_eq!(privileges(Ok(platform::Privilege::Normal)).level, Level::Ok);
        let chosen = privileges(Ok(platform::Privilege::ElevatedByChoice));
        assert_eq!(chosen.level, Level::Warn);
        assert!(
            chosen.detail.contains("refuse to start"),
            "{}",
            chosen.detail
        );
        assert_eq!(
            privileges(Ok(platform::Privilege::Elevated)).level,
            Level::Warn
        );
        let err = privileges(Err(std::io::Error::other("x")));
        assert_eq!(err.level, Level::Warn);
    }

    /// Phase 14 decision 6 (unix): an ordinary data folder passes.
    #[cfg(unix)]
    #[test]
    fn d6_data_items_are_ours() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("workspace")).unwrap();
        let c = data_items(dir.path());
        assert_eq!(c.level, Level::Ok, "{}", c.detail);
    }

    /// Phase 14 decision 6 and its security review (unix): hard links are
    /// to be deleted, never chowned; root's items get a non-recursive,
    /// link-skipping chown; the path is quoted for the shell.
    #[cfg(unix)]
    #[test]
    fn d6_foreign_items_say_what_to_do() {
        let item = |name: &str, uid, delete| Item {
            name: name.into(),
            uid,
            delete,
        };
        let data = Path::new("/home/a/it's data");
        let ok = foreign_items(data, 501, vec![item("workspace", 501, false)]);
        assert_eq!(ok.level, Level::Ok);
        let c = foreign_items(
            data,
            501,
            vec![
                item("workspace", 501, false),
                item("run", 0, false),
                item("state", 0, false),
                item("evil", 0, true),
                item("x", 502, false),
                item("\x1b[2K\rfake\u{202e}", 0, false),
            ],
        );
        assert_eq!(c.level, Level::Warn);
        let d = &c.detail;
        assert!(d.starts_with("evil are links or special files"), "{d}");
        assert!(d.contains("delete them with rm (no sudo)"), "{d}");
        assert!(d.contains("?[2K?fake?, run, state belong to root"), "{d}");
        assert!(!d.contains('\x1b') && !d.contains('\r') && !d.contains('\u{202e}'));
        assert!(d.contains("-exec chown -h 501 {} +"), "{d}");
        assert!(d.contains("x belong to another user"), "{d}");
        assert!(!d.contains("-R"), "{d}");
        assert!(d.contains("-type f -links 1"), "{d}");
        assert!(d.contains("chown -h"), "{d}");
        assert!(d.contains(r"'/home/a/it'\''s data'"), "{d}");
        assert!(!d.contains("workspace"), "{d}");
    }

    /// 04 M2: the report says what hardening did, in words.
    #[test]
    fn m2_hardening_is_reported_in_words() {
        let all = platform::Hardened {
            dumpable_off: true,
            core_dumps_off: true,
        };
        let c = hardening(all);
        assert!(!c.detail.contains("Hardened"), "{}", c.detail);
        if cfg!(unix) {
            assert_eq!(c.level, Level::Ok);
            assert!(
                c.detail.starts_with("camilla can run with core dumps off"),
                "{}",
                c.detail
            );
            let none = hardening(platform::Hardened::default());
            assert_eq!(none.level, Level::Warn);
        }
    }
}
