//! The per-user data folder and its layout (01 §2.2, §5.3; D5, D6; 04 T5.5).
//!
//! One data folder holds exactly one site (D5). Its top level:
//!
//! | Entry | What | Reached through |
//! |---|---|---|
//! | `.site-editor-data` | marker file: this folder is a data folder (T5.6) | `LocalFs::open` only |
//! | `workspace/`, `modules/`, `cache/`, `state/` | the store namespaces (01 §5.3) | [`Store`](crate::Store) keys |
//! | `tmp/` | temp files of atomic writes; the store's own are deleted at open (D6, 02 J8.1) | `LocalFs` only |
//! | `git/` | the repository's git directory; its work tree is `workspace/` (D5) | [`DataLayout::git`], for git2 |
//! | `run/` | lock file and socket (later phases) | [`DataLayout::run`] |
//!
//! `LocalFs::open` keeps the folder at mode 0700 on unix (T5.5). It opens
//! only a folder that holds the marker or is empty (then writes the marker),
//! so a mistaken `SITE_EDITOR_DATA_DIR` such as `$HOME` or `.` is refused
//! before anything in it changes (T5.6). The marker is outside every
//! namespace, so no key reaches it.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use crate::key::Namespace;

/// The environment variable that overrides the data folder, for
/// development and tests (phase 05 task 3.4).
pub const DATA_DIR_ENV: &str = "SITE_EDITOR_DATA_DIR";

/// The folder name under the platform's per-user data location.
const APP_DIR: &str = "site-editor";

/// The marker file at the top of every data folder (T5.6).
pub const DATA_FOLDER_MARKER: &str = ".site-editor-data";

/// The marker's content: a fixed format line.
pub(crate) const MARKER_CONTENT: &[u8] = b"site-editor data folder, format 1\n";

/// The platform whose conventions [`data_dir_from`] follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// `$HOME/Library/Application Support/site-editor`.
    MacOs,
    /// `%LOCALAPPDATA%\site-editor` (never the roaming `%APPDATA%`).
    Windows,
    /// Linux and other unix: `$XDG_DATA_HOME/site-editor`, else
    /// `$HOME/.local/share/site-editor`.
    OtherUnix,
}

impl Platform {
    /// The platform this binary runs on.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::OtherUnix
        }
    }
}

/// Why the data folder can't be found.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DataDirError {
    /// `HOME` is unset or empty (macOS, Linux).
    #[error("HOME is not set, so the data folder can't be found; set SITE_EDITOR_DATA_DIR")]
    NoHome,
    /// `LOCALAPPDATA` is unset or empty (Windows).
    #[error("LOCALAPPDATA is not set, so the data folder can't be found; set SITE_EDITOR_DATA_DIR")]
    NoLocalAppData,
    /// The current folder, needed for a relative override, can't be read.
    #[error("can't read the current folder to resolve SITE_EDITOR_DATA_DIR: {0}")]
    CurrentDir(#[source] io::Error),
}

/// The data folder for this process: [`data_dir_from`] over the real
/// environment and current folder (01 §2.2, D5).
pub fn data_dir() -> Result<PathBuf, DataDirError> {
    data_dir_from(
        Platform::current(),
        |name| std::env::var_os(name),
        std::env::current_dir,
    )
}

/// The data folder for `platform`, reading variables through `env` and the
/// current folder through `current_dir` (injected so tests never touch the
/// process environment).
///
/// 1. `SITE_EDITOR_DATA_DIR`, if set and not empty; a relative value is
///    resolved against `current_dir`.
/// 2. Otherwise the platform's per-user location (see [`Platform`]).
///    `XDG_DATA_HOME` counts only if it is absolute (XDG Base Directory
///    spec); `HOME` and `LOCALAPPDATA` must be set and not empty.
pub fn data_dir_from(
    platform: Platform,
    env: impl Fn(&str) -> Option<OsString>,
    current_dir: impl FnOnce() -> io::Result<PathBuf>,
) -> Result<PathBuf, DataDirError> {
    let non_empty = |name: &str| env(name).filter(|value| !value.is_empty());

    if let Some(dir) = non_empty(DATA_DIR_ENV) {
        let dir = PathBuf::from(dir);
        if dir.is_absolute() {
            return Ok(dir);
        }
        let cwd = current_dir().map_err(DataDirError::CurrentDir)?;
        return Ok(cwd.join(dir));
    }

    match platform {
        Platform::MacOs => {
            let home = non_empty("HOME").ok_or(DataDirError::NoHome)?;
            Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join(APP_DIR))
        }
        Platform::Windows => {
            let local = non_empty("LOCALAPPDATA").ok_or(DataDirError::NoLocalAppData)?;
            Ok(PathBuf::from(local).join(APP_DIR))
        }
        Platform::OtherUnix => {
            // The XDG spec says relative values are invalid and ignored. The
            // check is on the leading `/`, so it doesn't depend on the host.
            if let Some(xdg) = non_empty("XDG_DATA_HOME")
                .filter(|value| value.as_encoded_bytes().first() == Some(&b'/'))
            {
                return Ok(PathBuf::from(xdg).join(APP_DIR));
            }
            let home = non_empty("HOME").ok_or(DataDirError::NoHome)?;
            Ok(PathBuf::from(home)
                .join(".local")
                .join("share")
                .join(APP_DIR))
        }
    }
}

/// OS paths inside one data folder (D5: one site per data folder).
///
/// Only code that must hand an OS path to another library uses this, such
/// as git2 for [`DataLayout::git`]. Everything else goes through
/// [`Store`](crate::Store) keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataLayout {
    root: PathBuf,
}

impl DataLayout {
    /// The layout of the data folder at `root`.
    /// [`LocalFs::layout`](crate::LocalFs::layout) gives the canonical one.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The data folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// A namespace's folder, e.g. `<data>/workspace`.
    pub fn namespace(&self, ns: Namespace) -> PathBuf {
        self.root.join(ns.as_str())
    }

    /// `<data>/.site-editor-data`: the marker that makes this a data folder
    /// (T5.6).
    pub fn marker(&self) -> PathBuf {
        self.root.join(DATA_FOLDER_MARKER)
    }

    /// `<data>/workspace`: the repository's work tree (D5).
    pub fn workspace(&self) -> PathBuf {
        self.namespace(Namespace::Workspace)
    }

    /// `<data>/tmp`: temp files of atomic writes, emptied at open (D6).
    pub fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }

    /// `<data>/git`: the repository's git directory, outside every
    /// namespace so no key can reach it (D5). Opened by git2 without parent
    /// search (later phases).
    pub fn git(&self) -> PathBuf {
        self.root.join("git")
    }

    /// `<data>/run`: the single-instance lock and socket (later phases).
    pub fn run(&self) -> PathBuf {
        self.root.join("run")
    }
}
