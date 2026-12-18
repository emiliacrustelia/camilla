//! `LocalFs::scan`: list a folder and report what was refused (D4, D6).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};

use model::PathError;

use super::confine::{self, Kind, Mode};
use crate::Meta;
use crate::error::{Error, Result};
use crate::key::Key;

/// What [`LocalFs::scan`](crate::LocalFs::scan) found under a prefix (D4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    /// Every regular file with a valid key, sorted by key, without ETags.
    pub items: Vec<Meta>,
    /// Everything left out, sorted by path. Refused folders aren't entered.
    pub refused: Vec<Refused>,
}

/// One name on disk that is not a valid object (D4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The path relative to the data folder, `/`-separated (lossy UTF-8).
    pub path: String,
    /// Why it was left out.
    pub reason: RefusedReason,
}

/// Why a name on disk was left out of a listing (D4).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RefusedReason {
    /// A symlink, junction or other reparse point (04 M8).
    #[error("it is a symbolic link or reparse point")]
    Symlink,
    /// The name is not valid UTF-8.
    #[error("the name is not valid UTF-8")]
    NotUtf8,
    /// The path is not a valid key: not NFC, a reserved name, and so on.
    #[error("the name is not allowed: {0}")]
    InvalidName(PathError),
    /// The name folds to the same string as an earlier name (by byte order)
    /// in the same folder (04 M8, D3).
    #[error("the name collides with {existing:?} when case and normalization are ignored")]
    CaseCollision {
        /// The earlier name's path, relative to the data folder.
        existing: String,
    },
    /// Neither a regular file nor a folder (a device, pipe or socket).
    #[error("it is neither a regular file nor a folder")]
    SpecialFile,
}

/// Walks `prefix` recursively. Nothing is followed; each folder is read
/// once, in byte order, so the case-collision rule is deterministic.
pub(super) fn scan(root: &Path, prefix: &Key) -> Result<Listing> {
    let segments: Vec<&str> = prefix.segments().collect();
    scan_segments(root, prefix, &segments)
}

/// [`scan`] of the folder `segments` below `root`: a key's segments, or
/// the ones below a folder that stands for the namespace.
pub(super) fn scan_segments(root: &Path, prefix: &Key, segments: &[&str]) -> Result<Listing> {
    let mut listing = Listing::default();
    let Some(start) = confine::walk_dirs(root, prefix, segments, Mode::Read)? else {
        return Ok(listing);
    };
    let mut stack: Vec<(PathBuf, Key)> = vec![(start, prefix.clone())];
    while let Some((dir, dir_key)) = stack.pop() {
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        for (name, meta) in read_sorted(&dir, &dir_key)? {
            let lossy = name.to_string_lossy().into_owned();
            let path = format!("{dir_key}/{lossy}");
            let earlier = match seen.entry(model::fold(&lossy)) {
                Entry::Vacant(slot) => {
                    slot.insert(lossy);
                    None
                }
                Entry::Occupied(first) => Some(format!("{dir_key}/{}", first.get())),
            };
            let kind = confine::kind(&meta);
            let child = match name.to_str() {
                Some(name) => dir_key.join(name).map_err(RefusedReason::InvalidName),
                None => Err(RefusedReason::NotUtf8),
            };
            let child = match (kind, child, earlier) {
                (Kind::Link, _, _) => Err(RefusedReason::Symlink),
                (_, Err(reason), _) => Err(reason),
                (_, Ok(_), Some(existing)) => Err(RefusedReason::CaseCollision { existing }),
                (Kind::Other, Ok(_), None) => Err(RefusedReason::SpecialFile),
                (_, Ok(child), None) => Ok(child),
            };
            match child {
                Err(reason) => listing.refused.push(Refused { path, reason }),
                Ok(child) if kind == Kind::Dir => stack.push((dir.join(&name), child)),
                Ok(child) => listing.items.push(Meta {
                    key: child,
                    size: meta.len(),
                    etag: None,
                }),
            }
        }
    }
    listing.items.sort_by(|a, b| a.key.cmp(&b.key));
    listing.refused.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(listing)
}

/// A folder's entries with their metadata (not followed), in byte order.
/// Entries that vanish while being read are skipped.
fn read_sorted(dir: &Path, dir_key: &Key) -> Result<Vec<(OsString, Metadata)>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| Error::io(dir_key, e))? {
        let entry = entry.map_err(|e| Error::io(dir_key, e))?;
        match entry.metadata() {
            Ok(meta) => entries.push((entry.file_name(), meta)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(dir_key, e)),
        }
    }
    entries.sort_by(|a, b| a.0.as_encoded_bytes().cmp(b.0.as_encoded_bytes()));
    Ok(entries)
}
