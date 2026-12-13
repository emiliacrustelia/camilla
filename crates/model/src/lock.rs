//! The site lock, `_source/_site/modules.lock` (01 §2.2, DEC-14 D8, 05 B20,
//! decision D9 of 2026-12-13).
//!
//! ```toml
//! version = 1
//!
//! [[module]]
//! id = "core.blog"
//! version = "1.0.0"
//! sha256 = "<64 lowercase hex>"
//! source = "builtin"
//! editor = "0.1.0"
//! ```

use std::collections::BTreeSet;

use semver::Version;
use serde::Deserialize;

use crate::module_id::ModuleId;
use crate::toml_util::{describe_error, push_basic_string};

/// The only lock format version.
pub const LOCK_VERSION: u32 = 1;

/// One locked module: one row per module the site uses, parents included
/// (01 §2.2).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct LockRow {
    /// The module id.
    pub id: ModuleId,
    /// The exact version the site uses.
    pub version: Version,
    /// The package's sha256 (64 lowercase hex); built-in rows keep the
    /// embedded package's hash (D9).
    pub sha256: String,
    /// Where it comes from. Dev links have no row (D9).
    pub source: LockSource,
    /// The editor version a built-in came with; only on built-in rows
    /// (05 B20).
    #[serde(default)]
    pub editor: Option<Version>,
}

/// `source` of a lock row (01 §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockSource {
    /// An installed `.sitemod` package.
    Package,
    /// A built-in module served from the binary; only `core.*` ids (04 M11).
    Builtin,
}

impl LockSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Package => "package",
            Self::Builtin => "builtin",
        }
    }
}

/// The parsed, validated site lock.
///
/// Every value of this type has passed the lock rules (01 §2.2, 04 M11,
/// 05 B20, D9): the fields are private, and both [`ModulesLock::parse`] and
/// any serde deserialization (`toml::from_str::<ModulesLock>`) go through
/// [`ModulesLock::from_rows`]'s checks. Rows are kept sorted by id.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawModulesLock")]
pub struct ModulesLock {
    version: u32,
    modules: Vec<LockRow>,
}

/// The lock file's shape before validation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawModulesLock {
    version: u32,
    #[serde(default, rename = "module")]
    modules: Vec<LockRow>,
}

impl TryFrom<RawModulesLock> for ModulesLock {
    type Error = LockError;
    fn try_from(raw: RawModulesLock) -> Result<Self, Self::Error> {
        if raw.version != LOCK_VERSION {
            return Err(LockError::Version(raw.version));
        }
        Self::from_rows(raw.modules)
    }
}

/// Why a lock is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LockError {
    /// Not TOML, the wrong shape, an unknown key, or a bad id or version.
    #[error("modules.lock: {0}")]
    Syntax(String),
    /// A format version other than 1.
    #[error("modules.lock: format version {0} is not supported (expected {LOCK_VERSION})")]
    Version(u32),
    /// Two rows lock the same module (a site uses one version per id).
    #[error("modules.lock: {0} is locked twice")]
    DuplicateId(ModuleId),
    /// A `core.*` row that isn't built-in (04 M11).
    #[error("modules.lock: {0} is a core module, so its source must be builtin")]
    CoreNotBuiltin(ModuleId),
    /// A built-in row whose id isn't `core.*`: only core modules are served
    /// from the binary (04 M11, T12.4).
    #[error("modules.lock: {0} is not a core module, so its source can't be builtin")]
    BuiltinNotCore(ModuleId),
    /// A built-in row without `editor` (05 B20).
    #[error("modules.lock: the built-in row {0} needs an editor version")]
    MissingEditor(ModuleId),
    /// A package row with `editor` (only built-ins carry one).
    #[error("modules.lock: the package row {0} can't have an editor version")]
    UnexpectedEditor(ModuleId),
    /// `sha256` isn't 64 lowercase hex digits.
    #[error("modules.lock: the sha256 of {0} isn't 64 lowercase hex digits")]
    Sha256(ModuleId),
}

impl ModulesLock {
    /// An empty lock.
    pub fn empty() -> Self {
        Self {
            version: LOCK_VERSION,
            modules: Vec::new(),
        }
    }

    /// Builds a lock from rows, checking the rules every lock must meet:
    /// unique ids; `source = "builtin"` exactly for `core.*` ids; `editor`
    /// exactly on built-in rows; sha256 format (01 §2.2, 04 M11, T12.4,
    /// 05 B20, D9). Rows are checked in the given order (the first problem
    /// is returned), then sorted by id.
    pub fn from_rows(mut rows: Vec<LockRow>) -> Result<Self, LockError> {
        let mut seen = BTreeSet::new();
        for row in &rows {
            if !seen.insert(&row.id) {
                return Err(LockError::DuplicateId(row.id.clone()));
            }
            match (row.id.is_core(), row.source) {
                (true, LockSource::Package) => {
                    return Err(LockError::CoreNotBuiltin(row.id.clone()));
                }
                (false, LockSource::Builtin) => {
                    return Err(LockError::BuiltinNotCore(row.id.clone()));
                }
                _ => {}
            }
            match (row.source, &row.editor) {
                (LockSource::Builtin, None) => {
                    return Err(LockError::MissingEditor(row.id.clone()));
                }
                (LockSource::Package, Some(_)) => {
                    return Err(LockError::UnexpectedEditor(row.id.clone()));
                }
                _ => {}
            }
            if !is_sha256_hex(&row.sha256) {
                return Err(LockError::Sha256(row.id.clone()));
            }
        }
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(Self {
            version: LOCK_VERSION,
            modules: rows,
        })
    }

    /// Parses and validates a lock file; the first problem found is
    /// returned.
    pub fn parse(src: &str) -> Result<Self, LockError> {
        let raw: RawModulesLock =
            toml::from_str(src).map_err(|e| LockError::Syntax(describe_error(src, &e)))?;
        Self::try_from(raw)
    }

    /// The format version (always [`LOCK_VERSION`]).
    pub fn version(&self) -> u32 {
        self.version
    }

    /// The rows, sorted by id.
    pub fn modules(&self) -> &[LockRow] {
        &self.modules
    }

    /// The row for `id`.
    pub fn get(&self, id: &ModuleId) -> Option<&LockRow> {
        self.modules.iter().find(|row| &row.id == id)
    }

    /// Writes the lock: `version = 1`, then one `[[module]]` table per row,
    /// sorted by id, keys in a fixed order. The output is deterministic, so
    /// an unchanged lock never shows up in a git diff.
    pub fn to_toml_string(&self) -> String {
        let mut out = format!("version = {}\n", self.version);
        for row in &self.modules {
            out.push_str("\n[[module]]\n");
            push_string(&mut out, "id", row.id.as_str());
            push_string(&mut out, "version", &row.version.to_string());
            push_string(&mut out, "sha256", &row.sha256);
            push_string(&mut out, "source", row.source.as_str());
            if let Some(editor) = &row.editor {
                push_string(&mut out, "editor", &editor.to_string());
            }
        }
        out
    }
}

impl Default for ModulesLock {
    fn default() -> Self {
        Self::empty()
    }
}

fn push_string(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(" = ");
    push_basic_string(out, value);
    out.push('\n');
}

/// 64 lowercase hex digits.
pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
