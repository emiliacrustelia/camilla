//! The site lock, `_source/_site/modules.lock` in the workspace (01 §2.2,
//! DEC-14 D8, 05 B20, DEC-20 D9; 04 M11, T12.4).
//!
//! - [`read_lock`] and [`write_lock`] use the Store's ETag for optimistic
//!   concurrency (01 §5.3): a write names the version it replaces, and a
//!   lost race is a `PreconditionFailed` store error, never a silent
//!   overwrite.
//! - [`record`] adds the rows for a module and its parents; built-in rows
//!   carry the editor version (05 B20). Dev links get no row (DEC-20 D9).
//! - [`check`] compares the lock with the registry: a locked module that is
//!   missing, or installed with another sha256 or source, is
//!   `E-MODULE-LOCK`, whose message shows the id, version, sha256 and
//!   source, for the editor's install prompt (04 T12.4).

use model::{Diagnostic, LockRow, LockSource, ModuleSource, ModulesLock};
use semver::Version;
use store::{ETag, Key, Precondition, Store};

use crate::HostError;
use crate::codes::E_MODULE_LOCK;
use crate::engine::EDITOR_VERSION;
use crate::registry::{ModuleError, Registry, RegistryEntry};

/// The lock's Store key (01 §2.2).
pub const LOCK_KEY: &str = "workspace/_source/_site/modules.lock";

/// The lock's Store key, parsed.
pub fn lock_key() -> Result<Key, HostError> {
    Key::parse(LOCK_KEY).map_err(|e| HostError::Internal(format!("{LOCK_KEY}: {e}")))
}

/// A lock as read, with the ETag to write it back against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockFile {
    /// The validated lock; empty when the file doesn't exist.
    pub lock: ModulesLock,
    /// The file's ETag; `None` when it doesn't exist yet.
    pub etag: Option<ETag>,
}

/// Reads the lock. A missing file is an empty lock without an ETag; a file
/// that isn't UTF-8 or fails the lock rules is `E-MODULE-LOCK`.
pub async fn read_lock(store: &dyn Store) -> Result<LockFile, ModuleError> {
    let key = lock_key()?;
    let Some(obj) = store.get(&key).await? else {
        return Ok(LockFile {
            lock: ModulesLock::empty(),
            etag: None,
        });
    };
    let src = std::str::from_utf8(&obj.body).map_err(|_| {
        ModuleError::one(Diagnostic::error(
            E_MODULE_LOCK,
            "_source/_site/modules.lock isn't UTF-8",
        ))
    })?;
    let lock = ModulesLock::parse(src)
        .map_err(|e| ModuleError::one(Diagnostic::error(E_MODULE_LOCK, e.to_string())))?;
    Ok(LockFile {
        lock,
        etag: obj.meta.etag,
    })
}

/// Writes the lock against `etag` (`None`: create only) and returns the
/// new ETag. A concurrent change is a `PreconditionFailed` store error;
/// read again and redo the change.
pub async fn write_lock(
    store: &dyn Store,
    lock: &ModulesLock,
    etag: Option<&ETag>,
) -> Result<ETag, ModuleError> {
    let key = lock_key()?;
    let pre = match etag {
        Some(tag) => Precondition::IfMatch(tag.clone()),
        None => Precondition::IfNoneMatch,
    };
    let body = lock.to_toml_string().into_bytes();
    Ok(store.put(&key, body.into(), pre).await?)
}

/// The lock source of a registry source; dev links have none (DEC-20 D9).
pub fn lock_source(source: ModuleSource) -> Option<LockSource> {
    match source {
        ModuleSource::Package => Some(LockSource::Package),
        ModuleSource::Builtin => Some(LockSource::Builtin),
        ModuleSource::DevLink => None,
    }
}

/// The lock with rows for every module of `chain` (a module and its
/// parents, 01 §2.2): `{id, version, sha256, source}`, plus
/// `editor = EDITOR_VERSION` on built-in rows (05 B20). A row for the same
/// id is replaced (a site uses one version per id, 01 §2.3). The result
/// passes the lock rules, or `E-MODULE-LOCK` says why not.
pub fn record<'a>(
    lock: &ModulesLock,
    chain: impl IntoIterator<Item = &'a RegistryEntry>,
) -> Result<ModulesLock, Vec<Diagnostic>> {
    let editor = Version::parse(EDITOR_VERSION).map_err(|e| {
        vec![Diagnostic::error(
            E_MODULE_LOCK,
            format!("internal: the editor version {EDITOR_VERSION:?} isn't semver: {e}"),
        )]
    })?;
    let mut rows: Vec<LockRow> = lock.modules().to_vec();
    for entry in chain {
        let Some(source) = lock_source(entry.source) else {
            continue;
        };
        rows.retain(|row| row.id != entry.id);
        rows.push(LockRow {
            id: entry.id.clone(),
            version: entry.version.clone(),
            sha256: entry.sha256.clone(),
            source,
            editor: (source == LockSource::Builtin).then(|| editor.clone()),
        });
    }
    ModulesLock::from_rows(rows).map_err(|e| vec![Diagnostic::error(E_MODULE_LOCK, e.to_string())])
}

/// `E-MODULE-LOCK` for every locked module that isn't installed, or is
/// installed with another sha256 or source (04 M11, T12.4). Each message
/// names the id, version, source and full sha256 the lock asks for.
pub fn check(lock: &ModulesLock, registry: &Registry) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for row in lock.modules() {
        let wanted = describe_row(row);
        let message = match registry.get(&row.id, &row.version) {
            None if row.source == LockSource::Builtin => format!(
                "the site lock uses {wanted}, which this editor ({EDITOR_VERSION}) doesn't include"
            ),
            None => format!(
                "the site lock uses {wanted}, which isn't installed; install that package to \
                 build this site"
            ),
            Some(entry)
                if entry.sha256 == row.sha256 && lock_source(entry.source) == Some(row.source) =>
            {
                continue;
            }
            Some(entry) => format!(
                "the site lock uses {wanted}, but the installed {} is {} with sha256 {}; \
                 confirm the installed module or install the locked one",
                entry.label(),
                lock_source(entry.source).map_or("a dev link", source_name),
                entry.sha256
            ),
        };
        out.push(Diagnostic::error(E_MODULE_LOCK, message));
    }
    out
}

/// `me.recipe 1.2.0 (package, sha256 …)` or
/// `core.blog 1.0.0 (builtin from editor 0.1.0, sha256 …)`.
fn describe_row(row: &LockRow) -> String {
    let source = match (&row.editor, row.source) {
        (Some(editor), LockSource::Builtin) => format!("builtin from editor {editor}"),
        (_, source) => source_name(source).to_owned(),
    };
    format!(
        "{} {} ({source}, sha256 {})",
        row.id, row.version, row.sha256
    )
}

fn source_name(source: LockSource) -> &'static str {
    match source {
        LockSource::Package => "package",
        LockSource::Builtin => "builtin",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d9_dev_links_get_no_lock_row() {
        assert_eq!(
            lock_source(ModuleSource::Package),
            Some(LockSource::Package)
        );
        assert_eq!(
            lock_source(ModuleSource::Builtin),
            Some(LockSource::Builtin)
        );
        assert_eq!(lock_source(ModuleSource::DevLink), None);
    }

    #[test]
    fn b20_editor_version_is_semver() {
        assert!(Version::parse(EDITOR_VERSION).is_ok());
        assert_eq!(lock_key().unwrap().as_str(), LOCK_KEY);
    }
}
