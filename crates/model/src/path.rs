//! `SafePath`: a validated, relative, `/`-separated logical path.
//!
//! Implements 04 M8 (T4.2, T4.3, T5.3) at the type level: every store key,
//! copy-plan path and entry file is a `SafePath`, never an OS path. Decisions
//! D4 and D5 of the phase 05 doc review (PROGRESS.md, 2026-12-13) add the
//! strict NFC rule and the refusal of `.git` in any spelling.
//!
//! The rules hold on every platform, so a path accepted on Linux is also safe
//! on Windows and macOS. Collisions that depend on a directory's contents
//! (case-fold twins) can't be a property of one value; [`fold`] gives the key
//! that stores compare.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use unicode_normalization::{UnicodeNormalization, is_nfc};

/// Longest accepted segment, in bytes (the common file-name limit).
pub const MAX_SEGMENT_BYTES: usize = 255;

/// Longest accepted path, in bytes.
pub const MAX_PATH_BYTES: usize = 1024;

/// A relative logical path that passed every 04 M8 rule.
///
/// Rules, checked in this order (the first failure is reported):
/// 1. not empty, at most [`MAX_PATH_BYTES`];
/// 2. Unicode NFC (keys are never normalized silently, D4);
/// 3. relative: no leading `/` or `\` (this also catches UNC `\\server\share`);
/// 4. no `:` anywhere (drive letters such as `C:`, NTFS streams such as `a:b`);
/// 5. no `\` anywhere;
/// 6. no control characters, none of `<>"|?*`, and no invisible format
///    characters that HFS+ ignores (they can disguise `.git`);
/// 7. per segment: not empty, not `.` or `..`, at most [`MAX_SEGMENT_BYTES`],
///    not `.git` in any spelling (`.GIT`, `.git.`, `git~1`), not a reserved
///    Windows device name (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`9`, `LPT0`–`9`,
///    `COM¹`–`³`, `LPT¹`–`³`, `CONIN$`, `CONOUT$`, with any extension and in
///    any case), and no trailing dot or space.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SafePath(String);

/// Why a string is not a [`SafePath`]. Each variant is one class of the
/// traversal corpus (phase 05 task 4).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PathError {
    /// The path is empty.
    #[error("the path is empty")]
    Empty,
    /// The path is longer than [`MAX_PATH_BYTES`].
    #[error("the path is longer than {MAX_PATH_BYTES} bytes")]
    TooLong,
    /// A segment is longer than [`MAX_SEGMENT_BYTES`].
    #[error("a path segment is longer than {MAX_SEGMENT_BYTES} bytes")]
    SegmentTooLong,
    /// The path is not in Unicode NFC form.
    #[error("the path is not in Unicode NFC form")]
    NotNfc,
    /// The path starts with `/` or `\`.
    #[error("the path is absolute")]
    Absolute,
    /// The path contains `:` (a drive letter or an alternate data stream).
    #[error("the path contains ':' (a drive letter or an alternate data stream)")]
    Colon,
    /// The path contains `\`.
    #[error("the path contains a backslash")]
    Backslash,
    /// The path has an empty segment (`a//b`, `a/`).
    #[error("the path has an empty segment")]
    EmptySegment,
    /// The path has a `.` or `..` segment.
    #[error("the path has a '.' or '..' segment")]
    DotSegment,
    /// The path contains a control character.
    #[error("the path contains a control character")]
    ControlChar,
    /// The path contains a character Windows forbids in file names.
    #[error("the path contains {0:?}, which Windows forbids in file names")]
    ForbiddenChar(char),
    /// The path contains an invisible format character.
    #[error("the path contains the invisible character U+{0:04X}")]
    IgnorableChar(u32),
    /// A segment names a git directory.
    #[error("the path segment {0:?} names a git directory")]
    GitDir(String),
    /// A segment is a reserved Windows device name.
    #[error("the path segment {0:?} is a reserved Windows device name")]
    ReservedName(String),
    /// A segment ends with a dot or a space.
    #[error("the path segment {0:?} ends with a dot or a space")]
    TrailingDotOrSpace(String),
}

impl PathError {
    /// A stable name for the error's class, used by the traversal corpus.
    pub fn class(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::TooLong | Self::SegmentTooLong => "too-long",
            Self::NotNfc => "not-nfc",
            Self::Absolute => "absolute",
            Self::Colon => "colon",
            Self::Backslash => "backslash",
            Self::EmptySegment => "empty-segment",
            Self::DotSegment => "dot-segment",
            Self::ControlChar => "control-char",
            Self::ForbiddenChar(_) => "forbidden-char",
            Self::IgnorableChar(_) => "ignorable-char",
            Self::GitDir(_) => "git-dir",
            Self::ReservedName(_) => "reserved-name",
            Self::TrailingDotOrSpace(_) => "trailing-dot-or-space",
        }
    }
}

impl SafePath {
    /// Validates `s` against every rule (see the type's docs).
    pub fn parse(s: &str) -> Result<Self, PathError> {
        validate(s)?;
        Ok(Self(s.to_owned()))
    }

    /// Wraps a string the caller has built only from validated parts.
    /// Debug builds re-check it.
    pub(crate) fn from_validated(s: String) -> Self {
        debug_assert!(validate(&s).is_ok(), "not a SafePath: {s:?}");
        Self(s)
    }

    /// The path as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The `/`-separated segments.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// The last segment.
    pub fn file_name(&self) -> &str {
        self.0
            .rsplit_once('/')
            .map_or(self.0.as_str(), |(_, name)| name)
    }

    /// The path without its last segment, or `None` for a one-segment path.
    pub fn parent(&self) -> Option<SafePath> {
        self.0
            .rsplit_once('/')
            .map(|(parent, _)| Self(parent.to_owned()))
    }

    /// `self/rest`, checked again for length.
    pub fn join(&self, rest: &SafePath) -> Result<SafePath, PathError> {
        let joined = format!("{}/{}", self.0, rest.0);
        if joined.len() > MAX_PATH_BYTES {
            return Err(PathError::TooLong);
        }
        Ok(Self(joined))
    }

    /// Whether `prefix` is a whole-segment prefix of this path (or equal to it).
    pub fn starts_with(&self, prefix: &SafePath) -> bool {
        self.strip_prefix(prefix).is_some() || self == prefix
    }

    /// The rest of the path after a whole-segment `prefix`, if any.
    pub fn strip_prefix(&self, prefix: &SafePath) -> Option<SafePath> {
        self.0
            .strip_prefix(prefix.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
            .map(|rest| Self(rest.to_owned()))
    }

    /// The case-fold key of this path (see [`fold`]).
    pub fn folded(&self) -> String {
        fold(&self.0)
    }
}

/// The key under which two names collide on a case-insensitive or
/// normalization-insensitive file system (04 M8, T5.3; D3, D4): NFC, then
/// each character uppercased and every resulting character lowercased, then
/// NFC again.
///
/// `str::to_lowercase` alone is not case folding: it keeps `ς`, `ſ`, `ϐ` and
/// `ϑ` apart from `σ`, `s`, `β` and `θ`, and it turns a word-final `Σ` into
/// `ς`. The per-character round trip through uppercase folds all of these
/// together (`ς`/`σ`/`Σ`, `ſ`/`s`/`S`, `ϐ`/`β`, `ϑ`/`θ`). It over-matches
/// in places (`ß` and `ss` fold equal), which only refuses more names, so it
/// is safe.
///
/// One round trip isn't always stable: `ẞ` becomes `ß`, and only a second
/// pass turns that into `ss`, which is where `ß` lands. So the round trip
/// repeats until nothing changes; in practice that takes at most two passes,
/// and four is a hard bound.
pub fn fold(s: &str) -> String {
    let mut current: String = s.nfc().collect();
    for _ in 0..4 {
        let next = fold_once(&current);
        if next == current {
            break;
        }
        current = next;
    }
    current
}

fn fold_once(s: &str) -> String {
    let folded: String = s
        .chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect();
    folded.nfc().collect()
}

fn validate(s: &str) -> Result<(), PathError> {
    if s.is_empty() {
        return Err(PathError::Empty);
    }
    if s.len() > MAX_PATH_BYTES {
        return Err(PathError::TooLong);
    }
    if !is_nfc(s) {
        return Err(PathError::NotNfc);
    }
    if s.starts_with(['/', '\\']) {
        return Err(PathError::Absolute);
    }
    if s.contains(':') {
        return Err(PathError::Colon);
    }
    if s.contains('\\') {
        return Err(PathError::Backslash);
    }
    for c in s.chars() {
        if c.is_control() {
            return Err(PathError::ControlChar);
        }
        if matches!(c, '<' | '>' | '"' | '|' | '?' | '*') {
            return Err(PathError::ForbiddenChar(c));
        }
        if is_ignorable(c) {
            return Err(PathError::IgnorableChar(u32::from(c)));
        }
    }
    for segment in s.split('/') {
        validate_segment(segment)?;
    }
    Ok(())
}

fn validate_segment(segment: &str) -> Result<(), PathError> {
    if segment.is_empty() {
        return Err(PathError::EmptySegment);
    }
    if segment == "." || segment == ".." {
        return Err(PathError::DotSegment);
    }
    if segment.len() > MAX_SEGMENT_BYTES {
        return Err(PathError::SegmentTooLong);
    }
    if is_git_dir(segment) {
        return Err(PathError::GitDir(segment.to_owned()));
    }
    if is_reserved_device(segment) {
        return Err(PathError::ReservedName(segment.to_owned()));
    }
    if segment.ends_with(['.', ' ']) {
        return Err(PathError::TrailingDotOrSpace(segment.to_owned()));
    }
    Ok(())
}

/// Invisible format characters: the ones HFS+ ignores when comparing names
/// (git's `protectHFS` list) plus other zero-width and bidi controls.
fn is_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{206A}'..='\u{206F}'
            | '\u{FEFF}'
    )
}

/// `.git` in any spelling Windows or macOS would map to it: any ASCII case,
/// trailing dots or spaces (Windows drops them), or the 8.3 short name
/// `GIT~<n>` (D5).
fn is_git_dir(segment: &str) -> bool {
    let trimmed = segment.trim_end_matches(['.', ' ']);
    if trimmed.eq_ignore_ascii_case(".git") {
        return true;
    }
    let short_prefix = trimmed
        .get(..4)
        .is_some_and(|p| p.eq_ignore_ascii_case("git~"));
    let short_number = trimmed
        .get(4..)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    short_prefix && short_number
}

/// Reserved Windows device names, with any extension and in any case.
/// Windows ignores trailing spaces before the extension (`CON .txt`).
fn is_reserved_device(segment: &str) -> bool {
    let base = segment
        .split_once('.')
        .map_or(segment, |(base, _)| base)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let mut chars = base.chars();
    let prefix: String = chars.by_ref().take(3).collect();
    let digit = chars.next();
    let only_one = chars.next().is_none();
    (prefix == "COM" || prefix == "LPT")
        && only_one
        && matches!(digit, Some('0'..='9' | '¹' | '²' | '³'))
}

impl fmt::Display for SafePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for SafePath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for SafePath {
    type Err = PathError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for SafePath {
    type Error = PathError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        validate(&s)?;
        Ok(Self(s))
    }
}

impl From<SafePath> for String {
    fn from(p: SafePath) -> Self {
        p.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m8_parent_and_file_name() {
        let p = SafePath::parse("workspace/_source/blog/x.md").unwrap();
        assert_eq!(p.file_name(), "x.md");
        assert_eq!(p.parent().unwrap().as_str(), "workspace/_source/blog");
        assert!(SafePath::parse("x").unwrap().parent().is_none());
    }

    #[test]
    fn m8_prefix_is_whole_segments() {
        let p = SafePath::parse("workspace/blog/x").unwrap();
        let ok = SafePath::parse("workspace/blog").unwrap();
        let partial = SafePath::parse("workspace/bl").unwrap();
        assert!(p.starts_with(&ok));
        assert!(!p.starts_with(&partial));
        assert_eq!(p.strip_prefix(&ok).unwrap().as_str(), "x");
        assert!(p.starts_with(&p));
    }

    #[test]
    fn m8_join_rechecks_length() {
        let long = SafePath::parse("a/".repeat(300).trim_end_matches('/')).unwrap();
        assert_eq!(long.join(&long), Err(PathError::TooLong));
    }

    #[test]
    fn m8_fold_reaches_a_fixed_point() {
        // Capital sharp s: one pass gives ß, the next ss (as ß folds).
        assert_eq!(fold("\u{1e9e}"), fold("\u{df}"));
        assert_eq!(fold("STRA\u{1e9e}E"), fold("strasse"));
        for s in [
            "\u{1e9e}",
            "\u{3a3}\u{3c2}",
            "\u{17f}tart",
            "\u{130}x",
            "\u{1f88}",
        ] {
            assert_eq!(fold(&fold(s)), fold(s), "{s:?}");
        }
    }

    #[test]
    fn m8_fold_matches_case_and_normalization_twins() {
        assert_eq!(fold("Blog/Ä.md"), fold("blog/a\u{308}.md"));
        assert_ne!(fold("blog"), fold("blog2"));
    }

    #[test]
    fn m8_fold_is_case_folding_not_lowercasing() {
        // ς/σ/Σ (final sigma), ſ/s/S (long s), ϐ/β, ϑ/θ (T5.3).
        let groups: [&[&str]; 4] = [
            &["\u{3c2}", "\u{3c3}", "\u{3a3}"],
            &["\u{17f}", "s", "S"],
            &["\u{3d0}", "\u{3b2}", "\u{392}"],
            &["\u{3d1}", "\u{3b8}", "\u{398}"],
        ];
        for group in groups {
            for s in group {
                assert_eq!(fold(s), fold(group[0]), "{s:?}");
            }
        }
        // A word-final capital sigma folds like any other sigma.
        assert_eq!(fold("\u{3a3}\u{39f}\u{3a3}"), fold("\u{3c3}\u{3bf}\u{3c2}"));
        assert_eq!(fold("a\u{3a3}/b"), fold("a\u{3c3}/b"));
        // Over-matching is safe: ß and ss collide.
        assert_eq!(fold("stra\u{df}e"), fold("strasse"));
        assert_ne!(fold("\u{3c3}"), fold("s"));
    }
}
