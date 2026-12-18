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
    out.push(match platform::harden_process() {
        Ok(h) => hardening(h),
        Err(e) => check("process", Level::Warn, format!("hardening failed: {e}")),
    });
    out
}

/// What [`platform::harden_process`] did, in words (04 M2).
fn hardening(h: platform::Hardened) -> Check {
    if cfg!(windows) {
        return check("process", Level::Ok, "nothing to turn off on Windows yet");
    }
    let mut said = vec![if h.core_dumps_off {
        "core dumps are off"
    } else {
        "core dumps are on"
    }];
    let mut ok = h.core_dumps_off;
    if cfg!(target_os = "linux") {
        said.push(if h.dumpable_off {
            "other processes can't read its memory"
        } else {
            "other processes of yours can read its memory"
        });
        ok &= h.dumpable_off;
    }
    let level = if ok { Level::Ok } else { Level::Warn };
    check("process", level, said.join("; "))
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
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return check(
                name,
                Level::Fail,
                format!("its mode is {mode:o}; other users can reach it (it must be 700)"),
            );
        }
    }
    check(name, Level::Ok, "private to this user")
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert!(c.detail.starts_with("core dumps are off"), "{}", c.detail);
            let none = hardening(platform::Hardened::default());
            assert_eq!(none.level, Level::Warn);
        }
    }
}
