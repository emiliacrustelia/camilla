//! Storage abstraction (Store trait) and the local file-system store with path confinement (01 §5.3, E4, 04 M8).
//!
//! Everything above this crate names stored objects by [`Key`], a validated
//! logical path under one of the namespaces `workspace/`, `modules/`,
//! `cache/` and `state/` (01 §5.3), never by an OS path. [`LocalFs`] maps keys
//! to files below one data folder and confines every operation to it:
//! symlinks and reparse points are refused in every path component, names
//! are checked for case-fold collisions, and writes are atomic (04 M8, T4.2,
//! T5.3; phase 05 decisions D4 and D6). [`data_dir`] finds the per-user data
//! folder (01 §2.2, D5, T5.5).

mod data_dir;
mod error;
mod key;
mod local_fs;

use bytes::Bytes;
use futures::stream::BoxStream;

pub use data_dir::{
    DATA_DIR_ENV, DATA_FOLDER_MARKER, DataDirError, DataLayout, Platform, data_dir, data_dir_from,
};
pub use error::{Error, Result};
pub use key::{Key, KeyError, Namespace};
pub use local_fs::{Listing, LocalFs, Refused, RefusedReason, WorkspaceFolder};

/// The storage interface every host-side crate uses (01 §5.3, E4).
///
/// `LocalFs` implements it for local mode; a hosted mode could map it to an
/// object store. Keys are logical paths, so implementations never see OS
/// paths from callers. Concurrency is optimistic: writers pass the [`ETag`]
/// they read as [`Precondition::IfMatch`] (01 §5.3, D6).
#[async_trait::async_trait]
pub trait Store: Send + Sync {
    /// Reads an object and its [`ETag`]. `Ok(None)` if there is none.
    ///
    /// A namespace root (`workspace`) is not an object: [`Error::NamespaceRoot`].
    async fn get(&self, key: &Key) -> Result<Option<Object>>;

    /// Like [`Store::get`] without the body. The [`Meta`] carries the ETag.
    async fn head(&self, key: &Key) -> Result<Option<Meta>>;

    /// Writes an object atomically and returns its new [`ETag`] (D6).
    ///
    /// [`Precondition::IfNoneMatch`] creates only if nothing exists;
    /// [`Precondition::IfMatch`] replaces only the version with that ETag.
    /// Otherwise [`Error::PreconditionFailed`].
    async fn put(&self, key: &Key, body: Bytes, pre: Precondition) -> Result<ETag>;

    /// Deletes an object. Deleting a missing object with
    /// [`Precondition::None`] succeeds; with [`Precondition::IfMatch`] it is
    /// [`Error::PreconditionFailed`]. [`Precondition::IfNoneMatch`] is
    /// [`Error::UnsupportedPrecondition`].
    async fn delete(&self, key: &Key, pre: Precondition) -> Result<()>;

    /// Every object under the folder `prefix`, recursively, sorted by key.
    ///
    /// `prefix` may be a namespace root. Entries carry no ETag (`etag: None`),
    /// so listing never hashes (D6).
    async fn list(&self, prefix: &Key) -> Result<Vec<Meta>>;

    /// Changes under the folder `prefix`, as they happen (01 §5.3).
    ///
    /// The stream ends when it is dropped. A [`Change::Rescan`] means events
    /// were lost; the consumer lists `prefix` again.
    fn watch(&self, prefix: &Key) -> BoxStream<'static, Change>;
}

/// A write or delete condition (01 §5.3, D6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Precondition {
    /// No condition.
    None,
    /// The object must exist and have this ETag.
    IfMatch(ETag),
    /// The object must not exist (create only).
    IfNoneMatch,
}

/// An opaque version tag for one object's bytes (D6).
///
/// Callers compare ETags for equality and pass them back; they never parse
/// them. `LocalFs` uses the lowercase hex sha256 of the bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ETag(String);

impl ETag {
    /// Wraps a tag received from a client (for example an HTTP `If-Match`).
    pub fn new(tag: impl Into<String>) -> Self {
        Self(tag.into())
    }

    /// The tag as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ETag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a store knows about one object without reading it (D6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    /// The object's key.
    pub key: Key,
    /// Its size in bytes.
    pub size: u64,
    /// Its ETag: `Some` from `get` and `head`, `None` from `list`.
    pub etag: Option<ETag>,
}

/// An object's bytes and metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    /// Key, size and ETag.
    pub meta: Meta,
    /// The bytes.
    pub body: Bytes,
}

/// One change reported by [`Store::watch`] (01 §5.3, D6).
///
/// A key may name a folder; the change then covers everything below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The object (or folder) at this key was created or modified.
    Changed(Key),
    /// The object (or folder) at this key no longer exists.
    Removed(Key),
    /// Events were lost (overflow or a watcher error): list again.
    Rescan,
}
