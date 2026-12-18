//! `LocalFs`: the [`Store`] on the local file system (01 §5.3; 04 M8, T5.5;
//! D4, D6; 02 J8.1).

mod confine;
mod folder;
mod scan;
mod watch;

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use futures::stream::BoxStream;
use sha2::{Digest, Sha256};

pub use folder::WorkspaceFolder;
pub use scan::{Listing, Refused, RefusedReason};

use crate::data_dir::{DATA_FOLDER_MARKER, DataLayout, MARKER_CONTENT};
use crate::error::{Error, Result};
use crate::key::{Key, Namespace};
use crate::{Change, ETag, Meta, Object, Precondition, Store};
use confine::Mode;

/// The temp folder's name in the data folder (D6).
const TMP: &str = "tmp";

/// Temp file names are `put-<pid>-<counter>.tmp`; `open` removes only
/// regular files named this way from `tmp/` (02 J8.1, D5).
const TEMP_PREFIX: &str = "put-";
const TEMP_SUFFIX: &str = ".tmp";

/// The [`Store`] over one data folder (01 §5.3).
///
/// Keys map to files below the folder; every operation is confined to it
/// (04 M8, D4: see the crate docs). Writes go to a temp file in `<data>/tmp/`,
/// are flushed, then renamed (or, for `If-None-Match`, hard-linked) into
/// place, and the folder is flushed (D6). Preconditions are checked and
/// applied under one lock, so they are atomic within this process and best
/// effort against other programs editing the files (D6).
///
/// Use one `LocalFs` per data folder in a process; clones share the lock.
#[derive(Debug, Clone)]
pub struct LocalFs {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// The canonical data folder (D4: resolved once, at open).
    root: PathBuf,
    /// Serializes precondition checks with the writes they guard (D6).
    write_lock: Mutex<()>,
}

impl LocalFs {
    /// Opens the data folder at `root`, creating it if needed.
    ///
    /// Canonicalizes `root` once (D4) and checks that it is a data folder:
    /// it must hold the marker file [`DATA_FOLDER_MARKER`](crate::DATA_FOLDER_MARKER),
    /// or be empty (or missing), in which case the marker is written. Any
    /// other folder, such as `$HOME` named by a mistaken
    /// `SITE_EDITOR_DATA_DIR`, is refused with [`Error::DataFolder`] before
    /// anything in it changes (D5).
    ///
    /// Then sets the folder to mode 0700 on unix (T5.5), creates the
    /// namespace folders and `tmp/` (0700), and deletes the temp files an
    /// interrupted write left in `tmp/` (02 J8.1, D6): only regular files
    /// named like the store's own (`put-<digits>-<digits>.tmp`), nothing
    /// else and nothing below. Other top-level entries (`git/`, `run/`) are
    /// left alone.
    ///
    /// This does blocking I/O; call it at startup or from a blocking task.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let given = root.as_ref();
        create_root(given).map_err(|e| Error::io("the data folder", e))?;
        let root = fs::canonicalize(given).map_err(|e| Error::io("the data folder", e))?;
        let meta = fs::metadata(&root).map_err(|e| Error::io("the data folder", e))?;
        if !meta.is_dir() {
            return Err(Error::DataFolder {
                entry: ".".to_owned(),
                problem: "it is not a folder",
            });
        }
        // Nothing may change before this check passes (D5).
        claim(&root)?;
        confine::tighten(&root).map_err(|e| Error::io("the data folder", e))?;
        for name in Namespace::ALL
            .map(Namespace::as_str)
            .into_iter()
            .chain([TMP])
        {
            ensure_top_dir(&root, name)?;
        }
        clean_tmp(&root.join(TMP))?;
        Ok(Self {
            inner: Arc::new(Inner {
                root,
                write_lock: Mutex::new(()),
            }),
        })
    }

    /// The canonical data folder.
    pub fn root(&self) -> &Path {
        &self.inner.root
    }

    /// OS paths in the data folder, for code that must hand one to another
    /// library (git2 gets [`DataLayout::git`], D5).
    pub fn layout(&self) -> DataLayout {
        DataLayout::new(self.inner.root.clone())
    }

    /// Lists `prefix` like [`Store::list`] and also reports what it left out
    /// and why: links, invalid names and case-fold collisions found on disk
    /// (D4). Links are never followed and refused folders aren't entered.
    pub async fn scan(&self, prefix: &Key) -> Result<Listing> {
        let inner = Arc::clone(&self.inner);
        let prefix = prefix.clone();
        blocking(prefix.to_string(), move || scan::scan(&inner.root, &prefix)).await
    }
}

#[async_trait::async_trait]
impl Store for LocalFs {
    async fn get(&self, key: &Key) -> Result<Option<Object>> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        blocking(key.to_string(), move || inner.get(&key)).await
    }

    async fn head(&self, key: &Key) -> Result<Option<Meta>> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        blocking(key.to_string(), move || inner.head(&key)).await
    }

    async fn put(&self, key: &Key, body: Bytes, pre: Precondition) -> Result<ETag> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        blocking(key.to_string(), move || inner.put(&key, &body, &pre)).await
    }

    async fn delete(&self, key: &Key, pre: Precondition) -> Result<()> {
        let inner = Arc::clone(&self.inner);
        let key = key.clone();
        blocking(key.to_string(), move || inner.delete(&key, &pre)).await
    }

    async fn list(&self, prefix: &Key) -> Result<Vec<Meta>> {
        Ok(self.scan(prefix).await?.items)
    }

    /// Watches `<data>/<prefix>` recursively with `notify`, links not
    /// followed. Events outside the namespaces (`tmp/`) and paths that
    /// aren't valid keys are dropped. If the watcher can't start (the
    /// folder is missing or refused, or the OS refuses), the stream yields
    /// one [`Change::Rescan`] and ends.
    ///
    /// Setting the watcher up does a little blocking I/O, so that events
    /// that follow this call are never missed.
    fn watch(&self, prefix: &Key) -> BoxStream<'static, Change> {
        watch::watch(&self.inner.root, prefix)
    }
}

/// Runs blocking file I/O off the async threads.
pub(super) async fn blocking<T, F>(at: String, f: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(result) => result,
        Err(e) => Err(Error::io(at, io::Error::other(e))),
    }
}

/// Refuses a bare namespace where an object is needed.
fn object_key(key: &Key) -> Result<()> {
    if key.is_namespace_root() {
        return Err(Error::NamespaceRoot { key: key.clone() });
    }
    Ok(())
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, ()> {
        // The lock guards no data, so a panic elsewhere can't leave it
        // inconsistent.
        self.write_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, key: &Key) -> Result<Option<Object>> {
        object_key(key)?;
        let Some(mut file) = self.open_existing(key, Mode::Read)?.map(|(file, _)| file) else {
            return Ok(None);
        };
        let mut body = Vec::new();
        file.read_to_end(&mut body).map_err(|e| Error::io(key, e))?;
        let etag = etag_of(&body);
        Ok(Some(Object {
            meta: Meta {
                key: key.clone(),
                size: body.len() as u64,
                etag: Some(etag),
            },
            body: Bytes::from(body),
        }))
    }

    fn head(&self, key: &Key) -> Result<Option<Meta>> {
        object_key(key)?;
        let Some((mut file, _)) = self.open_existing(key, Mode::Read)? else {
            return Ok(None);
        };
        let (etag, size) = hash_reader(&mut file).map_err(|e| Error::io(key, e))?;
        Ok(Some(Meta {
            key: key.clone(),
            size,
            etag: Some(etag),
        }))
    }

    /// Resolves and opens an existing file, or `None`.
    fn open_existing(
        &self,
        key: &Key,
        mode: Mode,
    ) -> Result<Option<(fs::File, confine::Resolved)>> {
        let Some(resolved) = confine::resolve_file(&self.root, key, mode)? else {
            return Ok(None);
        };
        if !resolved.exists {
            return Ok(None);
        }
        Ok(confine::open_file(&resolved.path, key)?.map(|file| (file, resolved)))
    }

    /// The ETag of the file at `key` now, or `None` if there is none.
    fn current_etag(&self, key: &Key, mode: Mode) -> Result<Option<(ETag, confine::Resolved)>> {
        let Some((mut file, resolved)) = self.open_existing(key, mode)? else {
            return Ok(None);
        };
        let (etag, _) = hash_reader(&mut file).map_err(|e| Error::io(key, e))?;
        Ok(Some((etag, resolved)))
    }

    fn put(&self, key: &Key, body: &[u8], pre: &Precondition) -> Result<ETag> {
        object_key(key)?;
        let etag = etag_of(body);
        // Written and flushed before taking the lock (D6).
        let temp = TempFile::write(&self.root.join(TMP), body).map_err(|e| Error::io(TMP, e))?;

        let _guard = self.lock();
        let target = match pre {
            Precondition::IfMatch(expected) => {
                match self.current_etag(key, Mode::Write { create_dirs: false })? {
                    Some((current, resolved)) if current == *expected => resolved,
                    _ => return Err(Error::PreconditionFailed { key: key.clone() }),
                }
            }
            Precondition::None | Precondition::IfNoneMatch => {
                let Some(resolved) =
                    confine::resolve_file(&self.root, key, Mode::Write { create_dirs: true })?
                else {
                    // Unreachable in practice: creating folders yields a folder.
                    return Err(Error::NotADirectory { key: key.clone() });
                };
                if resolved.exists && *pre == Precondition::IfNoneMatch {
                    return Err(Error::PreconditionFailed { key: key.clone() });
                }
                resolved
            }
        };

        if *pre == Precondition::IfNoneMatch {
            // A hard link never replaces an existing name: an atomic create
            // (D6). The temp name is removed when `temp` drops.
            match fs::hard_link(temp.path(), &target.path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    return Err(Error::PreconditionFailed { key: key.clone() });
                }
                Err(e) if links_unsupported(&e) => {
                    // Checked missing above, under the lock (D6 fallback).
                    temp.rename_to(&target.path)
                        .map_err(|e| Error::io(key, e))?;
                }
                Err(e) => return Err(Error::io(key, e)),
            }
        } else {
            temp.rename_to(&target.path)
                .map_err(|e| Error::io(key, e))?;
        }
        confine::sync_dir(&target.dir).map_err(|e| Error::io(key, e))?;
        Ok(etag)
    }

    fn delete(&self, key: &Key, pre: &Precondition) -> Result<()> {
        object_key(key)?;
        let _guard = self.lock();
        let resolved = match pre {
            Precondition::IfNoneMatch => {
                return Err(Error::UnsupportedPrecondition { key: key.clone() });
            }
            Precondition::IfMatch(expected) => match self.current_etag(key, Mode::Delete)? {
                Some((current, resolved)) if current == *expected => resolved,
                _ => return Err(Error::PreconditionFailed { key: key.clone() }),
            },
            Precondition::None => match confine::resolve_file(&self.root, key, Mode::Delete)? {
                Some(resolved) if resolved.exists => resolved,
                // Deleting what isn't there succeeds.
                _ => return Ok(()),
            },
        };
        match fs::remove_file(&resolved.path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(Error::io(key, e)),
        }
        confine::sync_dir(&resolved.dir).map_err(|e| Error::io(key, e))
    }
}

/// Errors that mean the file system can't hard-link (FAT, some network
/// mounts): `put` then falls back to check-then-rename under the lock (D6).
fn links_unsupported(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::Unsupported
            | io::ErrorKind::CrossesDevices
            | io::ErrorKind::PermissionDenied
    )
}

/// The `LocalFs` ETag: lowercase hex sha256 of the bytes (D6).
fn etag_of(body: &[u8]) -> ETag {
    ETag::new(hex(&Sha256::digest(body)))
}

/// Hashes everything `reader` yields: (ETag, size).
fn hash_reader(reader: &mut impl Read) -> io::Result<(ETag, u64)> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 64 * 1024];
    let mut size = 0_u64;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((ETag::new(hex(&hasher.finalize())), size))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    out
}

/// A temp file in `<data>/tmp/`, removed on drop unless renamed (D6).
struct TempFile {
    path: PathBuf,
    renamed: bool,
}

impl TempFile {
    /// Creates a uniquely named temp file (0600), writes `body` and flushes
    /// it to disk.
    fn write(tmp: &Path, body: &[u8]) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let pid = std::process::id();
        let mut attempts = 0;
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = tmp.join(format!("{TEMP_PREFIX}{pid}-{n}{TEMP_SUFFIX}"));
            match confine::create_new_file(&path) {
                Ok(mut file) => {
                    let temp = Self {
                        path,
                        renamed: false,
                    };
                    file.write_all(body)?;
                    file.sync_all()?;
                    return Ok(temp);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempts < 16 => {
                    attempts += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Renames the temp file onto `target` (atomic replace).
    fn rename_to(mut self, target: &Path) -> io::Result<()> {
        fs::rename(&self.path, target)?;
        self.renamed = true;
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.renamed {
            // Best effort: anything left is removed at the next open.
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Creates the data folder and any missing parents (0700 on unix). The
/// data folder's own location is the user's choice, so its parents aren't
/// confined; everything below it is.
fn create_root(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Makes sure the top-level folder `name` exists as a real folder, mode 0700.
fn ensure_top_dir(root: &Path, name: &str) -> Result<()> {
    let found = confine::lookup(root, name).map_err(|e| Error::io(name, e))?;
    let problem = |problem| Error::DataFolder {
        entry: name.to_owned(),
        problem,
    };
    let path = root.join(name);
    match found.exact.as_ref().map(confine::kind) {
        Some(confine::Kind::Dir) => {}
        Some(confine::Kind::Link) => return Err(problem("it is a symbolic link or reparse point")),
        Some(_) => return Err(problem("it is not a folder")),
        None if found.twin.is_some() => {
            return Err(problem(
                "a name that differs only in case or normalization exists",
            ));
        }
        None => confine::create_dir(&path).map_err(|e| Error::io(name, e))?,
    }
    confine::tighten(&path).map_err(|e| Error::io(name, e))
}

/// Makes sure `root` is a data folder (D5): it holds the marker as a
/// regular file, or it is empty and the marker is written now (0600).
/// Otherwise refuses, having changed nothing.
fn claim(root: &Path) -> Result<()> {
    let at = |e| Error::io("the data folder", e);
    let marker_problem = |problem| Error::DataFolder {
        entry: DATA_FOLDER_MARKER.to_owned(),
        problem,
    };
    let found = confine::lookup(root, DATA_FOLDER_MARKER).map_err(at)?;
    match found.exact.as_ref().map(confine::kind) {
        Some(confine::Kind::File) => return Ok(()),
        Some(confine::Kind::Link) => {
            return Err(marker_problem("it is a symbolic link or reparse point"));
        }
        Some(confine::Kind::Dir | confine::Kind::Other) => {
            return Err(marker_problem("it is not a regular file"));
        }
        None => {}
    }
    // macOS Finder drops a `.DS_Store` into folders it shows; that alone
    // doesn't make a folder someone else's.
    let mut entries = fs::read_dir(root).map_err(at)?;
    let foreign = entries.try_fold(false, |seen, entry| {
        entry.map(|e| seen || e.file_name() != ".DS_Store")
    });
    if foreign.map_err(at)? {
        return Err(Error::DataFolder {
            entry: ".".to_owned(),
            problem: "the folder is not empty and has no .site-editor-data marker, so it is \
                      not a site-editor data folder (check SITE_EDITOR_DATA_DIR)",
        });
    }
    let mut marker = confine::create_new_file(&root.join(DATA_FOLDER_MARKER)).map_err(at)?;
    marker.write_all(MARKER_CONTENT).map_err(at)?;
    marker.sync_all().map_err(at)?;
    confine::sync_dir(root).map_err(at)
}

/// Whether `name` is one of [`TempFile`]'s names: `put-<digits>-<digits>.tmp`.
fn is_temp_name(name: &OsStr) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    name.to_str()
        .and_then(|name| name.strip_prefix(TEMP_PREFIX))
        .and_then(|rest| rest.strip_suffix(TEMP_SUFFIX))
        .and_then(|middle| middle.split_once('-'))
        .is_some_and(|(pid, n)| digits(pid) && digits(n))
}

/// Deletes the store's own leftover temp files from `<data>/tmp/` (02 J8.1,
/// D6): regular files with [`TempFile`] names only. Anything else stays,
/// and nothing is entered or followed (D5).
fn clean_tmp(tmp: &Path) -> Result<()> {
    let entries = fs::read_dir(tmp).map_err(|e| Error::io(TMP, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(TMP, e))?;
        if !is_temp_name(&entry.file_name()) {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(Error::io(TMP, e)),
        };
        if confine::kind(&meta) != confine::Kind::File {
            continue;
        }
        match fs::remove_file(entry.path()) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(TMP, e)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d5_temp_names_match_only_the_store_pattern() {
        for name in ["put-1-0.tmp", "put-12345-67.tmp"] {
            assert!(is_temp_name(OsStr::new(name)), "{name}");
        }
        for name in [
            "put-1.tmp",
            "put--1.tmp",
            "put-1-.tmp",
            "put-a-1.tmp",
            "put-1-2.tmp.bak",
            "put-1-2-3.tmp",
            "xput-1-2.tmp",
            "notes.txt",
            "put-\u{661}-1.tmp",
        ] {
            assert!(!is_temp_name(OsStr::new(name)), "{name}");
        }
    }
}
