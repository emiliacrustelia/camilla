//! Store errors (01 §5.3, 04 M8).
//!
//! Errors name logical keys, never file contents. Messages may reach the UI
//! and the change feed, so they carry nothing else (security rules, "Logging
//! and redaction").

use std::io;

use crate::key::{Key, KeyError};

/// A store result.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a store operation failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The key is not valid (04 M8).
    #[error(transparent)]
    Key(#[from] KeyError),

    /// `get`, `head`, `put` and `delete` need an object key, not a bare
    /// namespace such as `workspace`.
    #[error("{key} is a namespace, not an object")]
    NamespaceRoot {
        /// The namespace key.
        key: Key,
    },

    /// An `If-Match` or `If-None-Match` condition does not hold (D6).
    #[error("the precondition for {key} does not hold")]
    PreconditionFailed {
        /// The object's key.
        key: Key,
    },

    /// The precondition can't be used with this operation (`If-None-Match`
    /// on delete).
    #[error("this precondition can't be used to delete {key}")]
    UnsupportedPrecondition {
        /// The object's key.
        key: Key,
    },

    /// A component of the key's path is a symbolic link, a junction or
    /// another reparse point (04 M8, D4).
    #[error("{key} goes through a symbolic link or reparse point")]
    Symlink {
        /// The key that was refused.
        key: Key,
    },

    /// A component of the key's path differs from an existing name only by
    /// case or Unicode normalization (04 M8, D3, D4).
    #[error("{key} collides with the existing name {existing:?}")]
    CaseCollision {
        /// The key that was refused.
        key: Key,
        /// The existing path (relative to the data folder; lossy UTF-8).
        existing: String,
    },

    /// The key names something other than a regular file (a folder, a
    /// device, a pipe).
    #[error("{key} is not a regular file")]
    NotAFile {
        /// The key.
        key: Key,
    },

    /// A component of the key's path that must be a folder is not one (a
    /// parent of an object, or a `list`/`watch` prefix).
    #[error("{key}: a path component that must be a folder is not one")]
    NotADirectory {
        /// The key.
        key: Key,
    },

    /// A [`WorkspaceFolder`](crate::WorkspaceFolder) reads only keys in
    /// the `workspace` namespace.
    #[error("{key} is outside the workspace folder")]
    OutsideFolder {
        /// The key.
        key: Key,
    },

    /// A top-level entry of the data folder can't be used (at open).
    #[error("the data folder entry {entry:?} can't be used: {problem}")]
    DataFolder {
        /// The entry's name, such as `workspace` or `tmp`.
        entry: String,
        /// What is wrong with it.
        problem: &'static str,
    },

    /// The operating system reported an error.
    #[error("I/O error at {at}: {kind}")]
    Io {
        /// The error's kind.
        kind: io::ErrorKind,
        /// Where: a key, or a part of the data folder such as `tmp`.
        at: String,
        /// The OS error.
        #[source]
        source: io::Error,
    },
}

impl Error {
    /// An I/O error at `at` (a key or a data-folder part).
    pub(crate) fn io(at: impl std::fmt::Display, source: io::Error) -> Self {
        Self::Io {
            kind: source.kind(),
            at: at.to_string(),
            source,
        }
    }
}
