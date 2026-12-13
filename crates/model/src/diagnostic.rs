//! [`Diagnostic`]: the one diagnostic type every layer reports (01 §3.1 row
//! "Diagnostics", AN6, SEC5), in the shape fixed by decision D2
//! (2026-12-13): code, severity, message, entry?, part?, field?, range?,
//! origin.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::entry::EntryId;
use crate::module_id::{ModuleId, ModuleIdError};

/// How serious a diagnostic is. The severity is authoritative (D2): the host
/// refuses a module diagnostic whose `E-`/`W-` code prefix disagrees with it
/// ([`Diagnostic::severity_matches_code`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Severity {
    /// Blocks the Save (an `E-` code).
    Error,
    /// Shown, doesn't block (a `W-` code).
    Warning,
    /// Informational; its code starts with neither `E-` nor `W-`.
    Info,
}

/// A byte range `start..end` in the part's stored source (D2), with
/// `start <= end` guaranteed by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawByteRange")]
pub struct ByteRange {
    start: u32,
    end: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawByteRange {
    start: u32,
    end: u32,
}

/// The range's start is after its end.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("byte range {start}..{end} ends before it starts")]
pub struct ByteRangeError {
    /// The start offset.
    pub start: u32,
    /// The end offset.
    pub end: u32,
}

impl ByteRange {
    /// A range `start..end`; refused when `start > end`.
    pub fn new(start: u32, end: u32) -> Result<Self, ByteRangeError> {
        if start <= end {
            Ok(Self { start, end })
        } else {
            Err(ByteRangeError { start, end })
        }
    }

    /// The first byte.
    pub fn start(&self) -> u32 {
        self.start
    }

    /// One past the last byte.
    pub fn end(&self) -> u32 {
        self.end
    }

    /// The length in bytes.
    pub fn len(&self) -> u32 {
        self.end - self.start
    }

    /// Whether the range is empty (a position, not a span).
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

impl TryFrom<RawByteRange> for ByteRange {
    type Error = ByteRangeError;
    fn try_from(raw: RawByteRange) -> Result<Self, Self::Error> {
        Self::new(raw.start, raw.end)
    }
}

/// Who reported a diagnostic (01 §3.1). Serialized as `"render-core"`,
/// `"module:<id>"` or `"host"`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Origin {
    /// render-core (the spec layers, SiteIndex, page assembly).
    RenderCore,
    /// A content module, through its `diagnostics` import (01 §4.2).
    Module(ModuleId),
    /// The editor host (install-time validation, the store, publishing).
    Host,
}

/// Why a string is not an [`Origin`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum OriginError {
    /// Not `render-core`, `host` or `module:<id>`.
    #[error("{0:?} is not a diagnostic origin (render-core, host or module:<id>)")]
    Syntax(String),
    /// The module id after `module:` is invalid.
    #[error(transparent)]
    Module(#[from] ModuleIdError),
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RenderCore => f.write_str("render-core"),
            Self::Module(id) => write!(f, "module:{id}"),
            Self::Host => f.write_str("host"),
        }
    }
}

impl FromStr for Origin {
    type Err = OriginError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "render-core" => Ok(Self::RenderCore),
            "host" => Ok(Self::Host),
            _ => match s.strip_prefix("module:") {
                Some(id) => Ok(Self::Module(ModuleId::parse(id)?)),
                None => Err(OriginError::Syntax(s.to_owned())),
            },
        }
    }
}

impl TryFrom<String> for Origin {
    type Error = OriginError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<Origin> for String {
    fn from(origin: Origin) -> Self {
        origin.to_string()
    }
}

/// One diagnostic (01 §3.1, D2). Build it with [`Diagnostic::error`],
/// [`Diagnostic::warning`] or [`Diagnostic::info`], then the `with_*`
/// methods. The origin defaults to [`Origin::Host`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Diagnostic {
    /// A stable code such as `E-HEADER-TYPE` or `W-NOTE-EMPTY`.
    pub code: String,
    /// The authoritative severity (D2).
    pub severity: Severity,
    /// A human-readable message.
    pub message: String,
    /// The entry the diagnostic is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<EntryId>,
    /// The part (`title`, `body`, …) the range counts in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// The header key or manifest path, e.g. `tags` or `checks.waive[0].reason`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// A byte range in the part's stored source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<ByteRange>,
    /// Who reported it.
    pub origin: Origin,
}

impl Diagnostic {
    fn new(severity: Severity, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity,
            message: message.into(),
            entry: None,
            part: None,
            field: None,
            range: None,
            origin: Origin::Host,
        }
    }

    /// An error (its code should start with `E-`).
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, message)
    }

    /// A warning (its code should start with `W-`).
    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, code, message)
    }

    /// An informational note (its code starts with neither `E-` nor `W-`).
    pub fn info(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Info, code, message)
    }

    /// Sets the entry.
    #[must_use]
    pub fn with_entry(mut self, entry: EntryId) -> Self {
        self.entry = Some(entry);
        self
    }

    /// Sets the part.
    #[must_use]
    pub fn with_part(mut self, part: impl Into<String>) -> Self {
        self.part = Some(part.into());
        self
    }

    /// Sets the field (header key or manifest path).
    #[must_use]
    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }

    /// Sets the byte range.
    #[must_use]
    pub fn with_range(mut self, range: ByteRange) -> Self {
        self.range = Some(range);
        self
    }

    /// Sets the origin.
    #[must_use]
    pub fn with_origin(mut self, origin: Origin) -> Self {
        self.origin = origin;
        self
    }

    /// Whether this is an error (blocks the Save).
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// Whether the code's prefix agrees with the severity (D2): `E-` codes
    /// are errors and errors have `E-` codes; `W-` likewise with warnings;
    /// an info code starts with neither. The host refuses module diagnostics
    /// for which this is false (phase 07).
    pub fn severity_matches_code(&self) -> bool {
        let e = self.code.starts_with("E-");
        let w = self.code.starts_with("W-");
        match self.severity {
            Severity::Error => e,
            Severity::Warning => w,
            Severity::Info => !e && !w,
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.code, self.message)?;
        if let Some(field) = &self.field {
            write!(f, " [{field}]")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d2_severity_matches_code() {
        let cases = [
            (Diagnostic::error("E-X", ""), true),
            (Diagnostic::error("W-X", ""), false),
            (Diagnostic::error("X", ""), false),
            (Diagnostic::warning("W-X", ""), true),
            (Diagnostic::warning("E-X", ""), false),
            (Diagnostic::warning("X", ""), false),
            (Diagnostic::info("I-X", ""), true),
            (Diagnostic::info("X", ""), true),
            (Diagnostic::info("E-X", ""), false),
            (Diagnostic::info("W-X", ""), false),
        ];
        for (d, ok) in cases {
            assert_eq!(d.severity_matches_code(), ok, "{d:?}");
        }
    }

    #[test]
    fn d2_byte_range_start_not_after_end() {
        assert!(ByteRange::new(3, 3).is_ok_and(|r| r.is_empty()));
        assert!(ByteRange::new(2, 5).is_ok_and(|r| r.len() == 3));
        assert_eq!(
            ByteRange::new(5, 2),
            Err(ByteRangeError { start: 5, end: 2 })
        );
    }

    #[test]
    fn d2_origin_strings() {
        for (origin, text) in [
            (Origin::RenderCore, "render-core"),
            (Origin::Host, "host"),
            (
                Origin::Module(ModuleId::parse("core.blog").unwrap()),
                "module:core.blog",
            ),
        ] {
            assert_eq!(origin.to_string(), text);
            assert_eq!(text.parse::<Origin>().unwrap(), origin);
        }
        for bad in [
            "",
            "Host",
            "module:",
            "module:blog",
            "module:core.tags",
            "core.blog",
        ] {
            assert!(bad.parse::<Origin>().is_err(), "{bad}");
        }
    }

    #[test]
    fn d2_serialized_form() {
        let d = Diagnostic::warning("W-X", "m")
            .with_field("tags")
            .with_origin(Origin::Module(ModuleId::parse("core.blog").unwrap()));
        let table = toml::Table::try_from(&d).unwrap();
        let keys: Vec<&str> = table.keys().map(String::as_str).collect();
        assert_eq!(keys, ["code", "field", "message", "origin", "severity"]);
        assert_eq!(table["origin"].as_str(), Some("module:core.blog"));
        assert_eq!(table["severity"].as_str(), Some("warning"));
        let back: Diagnostic = table.try_into().unwrap();
        assert_eq!(back, d);
        let ranged = d.with_range(ByteRange::new(2, 7).unwrap());
        let table = toml::Table::try_from(&ranged).unwrap();
        assert_eq!(table["range"]["end"].as_integer(), Some(7));
        let mut bad = table.clone();
        bad.insert(
            "range".into(),
            toml::Value::Table(
                [
                    ("start".to_owned(), toml::Value::Integer(7)),
                    ("end".to_owned(), toml::Value::Integer(2)),
                ]
                .into_iter()
                .collect(),
            ),
        );
        assert!(
            bad.try_into::<Diagnostic>().is_err(),
            "start > end is refused"
        );
    }

    #[test]
    fn d2_builder_sets_every_field() {
        let d = Diagnostic::warning("W-X", "m")
            .with_entry(EntryId::parse("e1").unwrap())
            .with_part("body")
            .with_field("tags")
            .with_range(ByteRange::new(1, 4).unwrap())
            .with_origin(Origin::RenderCore);
        assert_eq!(d.entry.as_ref().map(EntryId::as_str), Some("e1"));
        assert_eq!(d.part.as_deref(), Some("body"));
        assert_eq!(d.field.as_deref(), Some("tags"));
        assert_eq!(d.range.map(|r| (r.start(), r.end())), Some((1, 4)));
        assert_eq!(d.origin, Origin::RenderCore);
        assert!(!d.is_error());
    }
}
