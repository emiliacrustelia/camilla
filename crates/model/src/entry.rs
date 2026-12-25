//! Entry identity and location: [`EntryId`] (A6a, spec §7.6),
//! [`EntryPath`] (R4, R6, DEC-15, 01 §5.1) and [`EntryLocation`], which adds
//! the folders of drafts without an address (DEC-35).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use unicode_normalization::char::is_combining_mark;

use crate::path::{PathError, SafePath, fold};

/// Longest entry ID, in bytes (spec §7.6: `[a-z0-9][a-z0-9-]{0,63}`).
pub const MAX_ENTRY_ID_BYTES: usize = 64;

/// A stable entry ID (A6a). Parsing accepts spec §7.6's syntax,
/// `[a-z0-9][a-z0-9-]{0,63}`, so older files with other IDs stay valid; new
/// IDs are minted as lowercase ULIDs ([`EntryId::from_ulid_parts`], 01 §5.1).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EntryId(String);

/// Why a value is not an [`EntryId`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EntryIdError {
    /// The string doesn't match `[a-z0-9][a-z0-9-]{0,63}`.
    #[error("{0:?} is not an entry ID ([a-z0-9][a-z0-9-]{{0,63}})")]
    Syntax(String),
    /// The ULID time doesn't fit 48 bits or the randomness doesn't fit 80.
    #[error("ULID parts out of range")]
    UlidOutOfRange,
}

/// Crockford base 32, lowercase (ULID alphabet).
const CROCKFORD: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

impl EntryId {
    /// Validates `s` against spec §7.6's entry-ID syntax.
    pub fn parse(s: &str) -> Result<Self, EntryIdError> {
        let mut bytes = s.bytes();
        let first_ok = bytes
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        let rest_ok = bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if first_ok && rest_ok && s.len() <= MAX_ENTRY_ID_BYTES {
            Ok(Self(s.to_owned()))
        } else {
            Err(EntryIdError::Syntax(s.to_owned()))
        }
    }

    /// Mints a lowercase ULID from a millisecond Unix time (< 2^48) and 80
    /// random bits (< 2^80). The caller supplies both, so `model` stays free
    /// of clocks and randomness (01 §1.2).
    pub fn from_ulid_parts(unix_ms: u64, random: u128) -> Result<Self, EntryIdError> {
        if unix_ms >= 1 << 48 || random >= 1 << 80 {
            return Err(EntryIdError::UlidOutOfRange);
        }
        let value = (u128::from(unix_ms) << 80) | random;
        let text = (0..26)
            .map(|i| char::from(CROCKFORD[((value >> (5 * (25 - i))) & 31) as usize]))
            .collect();
        Ok(Self(text))
    }

    /// The ID as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EntryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for EntryId {
    type Err = EntryIdError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for EntryId {
    type Error = EntryIdError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s)
    }
}

impl From<EntryId> for String {
    fn from(id: EntryId) -> Self {
        id.0
    }
}

/// The folder under the site repo that holds entry sources (R4).
pub const SOURCE_DIR: &str = "_source";

/// Longest entry path, in bytes (D3).
pub const MAX_ENTRY_PATH_BYTES: usize = 200;

/// A logical entry path such as `blog/on-margins` (R4, DEC-15); the empty
/// path is the root entry.
///
/// Mapping: `blog/on-margins` ↔ `_source/blog/on-margins.md`, root ↔
/// `_source/index.md` ([`EntryPath::source_file`]). Rules (decision D3,
/// 2026-12-13, on top of [`SafePath`]):
/// - each segment uses only lowercase letters (any script, combining marks
///   allowed after the first character), ASCII digits, `-` and `_`, so no
///   dots, spaces or URL-special characters;
/// - the path doesn't start with `_` (01 §2.2: `_`-prefixed paths are
///   reserved for system files);
/// - `index` is refused as a segment at any depth, and `shared` as the first
///   segment (R6's `site/shared/`);
/// - at most [`MAX_ENTRY_PATH_BYTES`].
///
/// Uniqueness among entries is decided on [`EntryPath::folded`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EntryPath(String);

/// Why a string is not an [`EntryPath`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EntryPathError {
    /// The path breaks a [`SafePath`] rule.
    #[error(transparent)]
    Path(#[from] PathError),
    /// The path is longer than [`MAX_ENTRY_PATH_BYTES`].
    #[error("the entry path is longer than {MAX_ENTRY_PATH_BYTES} bytes")]
    TooLong,
    /// A segment has an uppercase letter.
    #[error("the entry path segment {0:?} has an uppercase letter")]
    Uppercase(String),
    /// A segment has a character outside letters, digits, `-` and `_`.
    #[error("the entry path segment {segment:?} has {ch:?}; use letters, digits, '-' or '_'")]
    Character {
        /// The segment.
        segment: String,
        /// The first character that isn't allowed.
        ch: char,
    },
    /// The path starts with `_`.
    #[error("entry paths can't start with '_' (reserved for system files)")]
    LeadingUnderscore,
    /// A segment is reserved (`index` anywhere, `shared` first).
    #[error("the entry path segment {0:?} is reserved")]
    Reserved(String),
    /// A source file name that doesn't map to an entry.
    #[error("{0:?} is not an entry source file (_source/<path>.md)")]
    NotEntryFile(String),
}

impl EntryPath {
    /// The root entry (`_source/index.md`).
    pub fn root() -> Self {
        Self(String::new())
    }

    /// Validates a logical path; the empty string is the root entry.
    pub fn parse(s: &str) -> Result<Self, EntryPathError> {
        if s.is_empty() {
            return Ok(Self::root());
        }
        if s.len() > MAX_ENTRY_PATH_BYTES {
            return Err(EntryPathError::TooLong);
        }
        let safe = SafePath::parse(s)?;
        if s.starts_with('_') {
            return Err(EntryPathError::LeadingUnderscore);
        }
        for (i, segment) in safe.segments().enumerate() {
            check_segment_chars(segment)?;
            if segment == "index" || (i == 0 && segment == "shared") {
                return Err(EntryPathError::Reserved(segment.to_owned()));
            }
        }
        Ok(Self(s.to_owned()))
    }

    /// Whether this is the root entry.
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The logical path (empty for the root).
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The segments (none for the root).
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|s| !s.is_empty())
    }

    /// The source file in the site repo: `_source/<path>.md`, or
    /// `_source/index.md` for the root (R4, DEC-15).
    pub fn source_file(&self) -> SafePath {
        if self.is_root() {
            SafePath::from_validated(format!("{SOURCE_DIR}/index.md"))
        } else {
            SafePath::from_validated(format!("{SOURCE_DIR}/{}.md", self.0))
        }
    }

    /// The entry a source file holds, if it is one. `_source/index.md` is the
    /// root; `_source/blog/index.md` is refused (D3).
    pub fn from_source_file(file: &SafePath) -> Result<Self, EntryPathError> {
        let not_entry = || EntryPathError::NotEntryFile(file.as_str().to_owned());
        let logical = file
            .as_str()
            .strip_prefix(SOURCE_DIR)
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(|rest| rest.strip_suffix(".md"))
            .ok_or_else(not_entry)?;
        if logical == "index" {
            return Ok(Self::root());
        }
        if logical.is_empty() {
            return Err(not_entry());
        }
        Self::parse(logical)
    }

    /// The key two entry paths must not share (case- and
    /// normalization-insensitive, D3).
    pub fn folded(&self) -> String {
        fold(&self.0)
    }
}

/// The folder of drafts without an address, below [`SOURCE_DIR`] (DEC-35,
/// 01 §5.1). No address starts with `_`, so it can't clash with an entry.
pub const DRAFTS_DIR: &str = "_drafts";

/// A draft's file in its folder (DEC-35).
const DRAFT_FILE: &str = "entry.md";

/// Whether a repository path is in the folder of drafts, `_source/_drafts/`
/// (04 M12(a)): nothing there is ever part of a commit. The comparison
/// ignores case, as some file systems do.
pub fn in_drafts_folder(file: &str) -> bool {
    let mut segments = file.split('/');
    segments.next().is_some_and(|s| fold(s) == SOURCE_DIR)
        && segments.next().is_some_and(|s| fold(s) == DRAFTS_DIR)
}

/// Where an entry's source file is (DEC-35, 01 §5.1): at an address,
/// `_source/<path>.md` ([`EntryPath`]), or in the folder of a draft without
/// an address, `_source/_drafts/<id>/entry.md`.
///
/// [`EntryLocation::as_str`] is the entry's logical key: its path, or
/// `_drafts/<id>`. Relative URLs in the preview are worked out from it, so
/// it is no address: [`EntryLocation::path`] is `None` for such a draft.
/// The folder's name is only a place; the entry's ID is its header's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryLocation(String);

impl EntryLocation {
    /// The folder of the draft `id`.
    pub fn draft(id: &EntryId) -> Self {
        Self(format!("{DRAFTS_DIR}/{id}"))
    }

    /// Where a source file's entry is, if the file is one (R4, D3, DEC-35).
    pub fn from_source_file(file: &SafePath) -> Result<Self, EntryPathError> {
        let folder = file
            .as_str()
            .strip_prefix(SOURCE_DIR)
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(|rest| rest.strip_prefix(DRAFTS_DIR))
            .and_then(|rest| rest.strip_prefix('/'));
        let Some(folder) = folder else {
            return EntryPath::from_source_file(file).map(Self::from);
        };
        folder
            .split_once('/')
            .filter(|(_, name)| *name == DRAFT_FILE)
            .and_then(|(id, _)| EntryId::parse(id).ok())
            .map(|id| Self::draft(&id))
            .ok_or_else(|| EntryPathError::NotEntryFile(file.as_str().to_owned()))
    }

    /// The logical key: the entry's path, or `_drafts/<id>`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the file is in the folder of drafts, so the entry is a draft
    /// whatever its header says (DEC-35, 04 M12(a)).
    pub fn in_drafts(&self) -> bool {
        self.0.starts_with('_')
    }

    /// Whether this is the root entry, the home page.
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The entry's address, unless it is a draft without one.
    pub fn path(&self) -> Option<EntryPath> {
        (!self.in_drafts()).then(|| EntryPath(self.0.clone()))
    }

    /// The source file in the site repo.
    pub fn source_file(&self) -> SafePath {
        match self.path() {
            Some(p) => p.source_file(),
            None => SafePath::from_validated(format!("{SOURCE_DIR}/{}/{DRAFT_FILE}", self.0)),
        }
    }

    /// The folder of the source file, where the entry's media are (R6):
    /// `_source/blog` for `blog/a`, `_source` for a top-level entry.
    pub fn media_folder(&self) -> String {
        if self.in_drafts() {
            return format!("{SOURCE_DIR}/{}", self.0);
        }
        match self.0.rsplit_once('/') {
            Some((folder, _)) => format!("{SOURCE_DIR}/{folder}"),
            None => SOURCE_DIR.to_owned(),
        }
    }

    /// The key two entries must not share (D3).
    pub fn folded(&self) -> String {
        fold(&self.0)
    }
}

impl From<EntryPath> for EntryLocation {
    fn from(p: EntryPath) -> Self {
        Self(p.0)
    }
}

impl fmt::Display for EntryLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether `ch` is a letter an entry path can hold: any script's, not
/// uppercase (D3).
pub(crate) fn is_address_letter(ch: char) -> bool {
    ch.is_alphabetic() && ch.to_lowercase().eq([ch])
}

fn check_segment_chars(segment: &str) -> Result<(), EntryPathError> {
    for (i, ch) in segment.chars().enumerate() {
        let mark = i > 0 && is_combining_mark(ch);
        if ch == '-' || ch == '_' || ch.is_ascii_digit() || is_address_letter(ch) || mark {
            continue;
        }
        if ch.is_alphabetic() {
            return Err(EntryPathError::Uppercase(segment.to_owned()));
        }
        return Err(EntryPathError::Character {
            segment: segment.to_owned(),
            ch,
        });
    }
    Ok(())
}

impl fmt::Display for EntryPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for EntryPath {
    type Err = EntryPathError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for EntryPath {
    type Error = EntryPathError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s)
    }
}

impl From<EntryPath> for String {
    fn from(p: EntryPath) -> Self {
        p.0
    }
}
