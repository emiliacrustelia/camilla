//! Module identity: [`ModuleId`] and the header's [`ModuleRef`] (decision D1,
//! 2026-12-13; 01 §2.1, §2.3; 04 M11).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::fields::{is_site_field, is_well_known};

/// Longest id segment, in bytes.
pub const MAX_MODULE_SEGMENT_BYTES: usize = 32;

/// A module id, `<scope>.<name>`: exactly two segments, each
/// `[a-z][a-z0-9-]{0,31}` (D1). `<name>` is the module's header namespace
/// (its entry table `[<name>]`), so it can't be a well-known header field.
/// `core.*` is reserved for built-ins (04 M11); see [`ModuleId::is_core`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ModuleId(String);

/// Why a string is not a [`ModuleId`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ModuleIdError {
    /// Not `<scope>.<name>` with segments `[a-z][a-z0-9-]{0,31}`.
    #[error("{0:?} is not a module id (<scope>.<name>, each [a-z][a-z0-9-]{{0,31}})")]
    Syntax(String),
    /// The name is a well-known header field, so it can't be a namespace.
    #[error("the module name {0:?} is a well-known header field and can't be a namespace")]
    WellKnownName(String),
}

fn segment_ok(s: &str) -> bool {
    let mut bytes = s.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && s.len() <= MAX_MODULE_SEGMENT_BYTES
}

impl ModuleId {
    /// Validates a module id (D1).
    pub fn parse(s: &str) -> Result<Self, ModuleIdError> {
        let Some((scope, name)) = s.split_once('.') else {
            return Err(ModuleIdError::Syntax(s.to_owned()));
        };
        if !segment_ok(scope) || !segment_ok(name) {
            return Err(ModuleIdError::Syntax(s.to_owned()));
        }
        if is_well_known(name) || is_site_field(name) {
            return Err(ModuleIdError::WellKnownName(name.to_owned()));
        }
        Ok(Self(s.to_owned()))
    }

    /// The id as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The scope (`core` in `core.blog`).
    pub fn scope(&self) -> &str {
        self.0.split_once('.').map_or("", |(scope, _)| scope)
    }

    /// The name (`blog` in `core.blog`).
    pub fn name(&self) -> &str {
        self.0.split_once('.').map_or("", |(_, name)| name)
    }

    /// The header namespace this module owns: its name (D1).
    pub fn namespace(&self) -> &str {
        self.name()
    }

    /// Whether the id is in the `core` scope reserved for built-ins (04 M11).
    pub fn is_core(&self) -> bool {
        self.scope() == "core"
    }
}

impl fmt::Display for ModuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for ModuleId {
    type Err = ModuleIdError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for ModuleId {
    type Error = ModuleIdError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s)
    }
}

impl From<ModuleId> for String {
    fn from(id: ModuleId) -> Self {
        id.0
    }
}

/// An entry's module reference, `<id>@<major>` such as `core.blog@1`
/// (01 §2.3, D1). The header layer stores the raw string; the site layer
/// parses it with this type.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleRef {
    /// The module id.
    pub id: ModuleId,
    /// The major version.
    pub major: u64,
}

/// Why a string is not a [`ModuleRef`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ModuleRefError {
    /// Not `<id>@<major>`, or the major isn't a plain integer.
    #[error("{0:?} is not a module reference (<scope>.<name>@<major>)")]
    Syntax(String),
    /// The id part is invalid.
    #[error(transparent)]
    Id(#[from] ModuleIdError),
}

impl ModuleRef {
    /// Parses `<id>@<major>`; the major is a plain decimal integer without
    /// leading zeros.
    pub fn parse(s: &str) -> Result<Self, ModuleRefError> {
        let syntax = || ModuleRefError::Syntax(s.to_owned());
        let (id, major) = s.split_once('@').ok_or_else(syntax)?;
        let plain = !major.is_empty()
            && major.bytes().all(|b| b.is_ascii_digit())
            && (major == "0" || !major.starts_with('0'));
        if !plain {
            return Err(syntax());
        }
        let major = major.parse().map_err(|_| syntax())?;
        Ok(Self {
            id: ModuleId::parse(id)?,
            major,
        })
    }
}

impl fmt::Display for ModuleRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.id, self.major)
    }
}

impl FromStr for ModuleRef {
    type Err = ModuleRefError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}
