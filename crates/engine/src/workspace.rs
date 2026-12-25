//! What a build reads (02 §2.2; 01 §2.2, §3.4, §8; 04 M8, M11): the
//! workspace's `_source/` files, the site lock, and the locked module
//! packages, re-hashed as they load.
//!
//! [`gather`] does all the build's I/O up front, so the render phase
//! ([`crate::build`]) is synchronous and reads nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use model::{Diagnostic, EntryLocation, ModuleId, ModulesLock, SafePath};
use module_host::HostEngine;
use module_host::cache::load_component;
use module_host::package::Package;
use module_host::registry::{ModuleError, Registry};
use module_host::sitelock;
use semver::Version;
use store::{Key, Meta, RefusedReason, Store, WorkspaceFolder};
use wasmtime::component::Component;

use crate::codes::{E_BUILD_IO, E_SOURCE_FILE, W_SOURCE_REFUSED};
use crate::media::REFUSE_BYTES;

/// `_source/`, the site's source folder in the repository (R4).
pub const SOURCE_DIR: &str = "_source";
/// The site config, from the repository root (01 §2.2).
pub const CONFIG_PATH: &str = "_source/_site/config.toml";
/// The site lock, from the repository root (DEC-14 D8).
pub const LOCK_PATH: &str = "_source/_site/modules.lock";

/// Where the build reads the site's working tree from.
#[derive(Clone, Copy)]
pub enum Workspace<'a> {
    /// The data folder's `workspace` namespace: the editor's own site.
    Store(&'a dyn Store),
    /// A plain folder read as that namespace (`camilla build <folder>`,
    /// phase 13 H).
    Folder(&'a WorkspaceFolder),
}

impl std::fmt::Debug for Workspace<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(_) => f.write_str("Workspace::Store"),
            Self::Folder(w) => write!(f, "Workspace::Folder({})", w.root().display()),
        }
    }
}

impl Workspace<'_> {
    /// Every file under `workspace/_source` with its size, sorted, and the
    /// names refused on disk (links, invalid names, case twins: 04 M8, D4).
    async fn list_source(&self) -> store::Result<(Vec<Meta>, Vec<(String, RefusedReason)>)> {
        let prefix = Key::parse("workspace/_source")?;
        Ok(match self {
            Self::Store(s) => (s.list(&prefix).await?, Vec::new()),
            Self::Folder(w) => {
                let l = w.scan(&prefix).await?;
                (
                    l.items,
                    l.refused.into_iter().map(|r| (r.path, r.reason)).collect(),
                )
            }
        })
    }

    async fn read(&self, key: &Key) -> store::Result<Option<Vec<u8>>> {
        Ok(match self {
            Self::Store(s) => s.get(key).await?.map(|o| o.body.to_vec()),
            Self::Folder(w) => w.get(key).await?.map(|b| b.to_vec()),
        })
    }
}

/// One locked module, loaded and checked (04 M11).
pub struct LockedModule {
    /// Its id.
    pub id: ModuleId,
    /// Its exact version.
    pub version: Version,
    /// The package, re-hashed at this load.
    pub package: Package,
    /// Its renderer, compiled (from the cache when it holds one), if the
    /// package has one.
    pub component: Option<Component>,
}

impl std::fmt::Debug for LockedModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LockedModule")
            .field("id", &self.id)
            .field("version", &self.version)
            .field("renderer", &self.component.is_some())
            .finish_non_exhaustive()
    }
}

/// Everything a build reads.
#[derive(Debug)]
pub struct Inputs {
    /// Every readable file under `_source/`, by repository path.
    pub files: BTreeMap<String, Arc<[u8]>>,
    /// The files under `_source/` of [`REFUSE_BYTES`] or more, by
    /// repository path, with their sizes: never read (04 M9). One the
    /// build would publish fails it with `E-MEDIA-SIZE`.
    pub oversized: BTreeMap<String, u64>,
    /// The site lock (empty when there is none).
    pub lock: ModulesLock,
    /// The locked modules, by id.
    pub modules: BTreeMap<ModuleId, LockedModule>,
    /// Warnings found while reading (refused names on disk).
    pub warnings: Vec<Diagnostic>,
}

impl Inputs {
    /// The file at a repository path (`_source/…`).
    pub fn file(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(|d| &**d)
    }

    /// The size of a file under `_source/`, read or not.
    pub fn size(&self, path: &str) -> Option<u64> {
        self.file(path)
            .map(|d| d.len() as u64)
            .or_else(|| self.oversized.get(path).copied())
    }

    /// The text of a file, or `E-SOURCE-FILE` if it isn't UTF-8 or is too
    /// large to read.
    pub fn text(&self, path: &str) -> Result<Option<&str>, Box<Diagnostic>> {
        if let Some(n) = self.oversized.get(path) {
            return Err(Box::new(too_large(path, *n)));
        }
        self.file(path)
            .map(|b| {
                std::str::from_utf8(b).map_err(|_| {
                    Box::new(Diagnostic::error(
                        E_SOURCE_FILE,
                        format!("{path} isn't UTF-8 text"),
                    ))
                })
            })
            .transpose()
    }

    /// The entry files (`_source/<path>.md` that map to an entry, 01 §5.1),
    /// sorted.
    pub fn entry_files(&self) -> impl Iterator<Item = &str> {
        self.files
            .keys()
            .map(String::as_str)
            .filter(|p| is_entry_file(p))
    }
}

/// `E-SOURCE-FILE` for a file the build doesn't read.
pub(crate) fn too_large(path: &str, bytes: u64) -> Diagnostic {
    Diagnostic::error(
        E_SOURCE_FILE,
        format!(
            "{path} is {} MiB, too large to read; files of {} MiB or more can't be published",
            bytes >> 20,
            REFUSE_BYTES >> 20
        ),
    )
}

/// Whether a repository path is an entry file: `_source/<path>.md` with a
/// valid entry path (D3), or a draft without an address,
/// `_source/_drafts/<id>/entry.md` (DEC-35). Any other file in the drafts'
/// folder, and everything in `_source/_site/`, isn't one.
pub fn is_entry_file(path: &str) -> bool {
    !path.starts_with("_source/_site/")
        && SafePath::parse(path).is_ok_and(|p| EntryLocation::from_source_file(&p).is_ok())
}

/// Reads the workspace's `_source/`, the lock, and every locked package
/// (re-hashed, 04 M11), compiling renderers through the cache in `data`.
///
/// Fails with every diagnostic when the lock is unreadable or doesn't
/// match the registry (`E-MODULE-LOCK`), a package fails its hash, or the
/// workspace can't be read.
pub async fn gather(
    workspace: Workspace<'_>,
    data: &dyn Store,
    registry: &Registry,
    engine: &HostEngine,
) -> Result<Inputs, Vec<Diagnostic>> {
    let io = |what: &str, e: &dyn std::fmt::Display| {
        vec![Diagnostic::error(E_BUILD_IO, format!("{what}: {e}"))]
    };
    let (keys, refused) = workspace
        .list_source()
        .await
        .map_err(|e| io("the workspace can't be listed", &e))?;
    let warnings = refused
        .into_iter()
        .map(|(path, reason)| {
            let path = path.strip_prefix("workspace/").unwrap_or(&path).to_owned();
            Diagnostic::warning(
                W_SOURCE_REFUSED,
                format!("{path} is left out of the build: {reason}"),
            )
        })
        .collect();
    let mut files = BTreeMap::new();
    let mut oversized = BTreeMap::new();
    for meta in keys {
        let key = meta.key;
        let path = key
            .as_str()
            .strip_prefix("workspace/")
            .unwrap_or(key.as_str())
            .to_owned();
        // GitHub refuses such a file, so the build never needs its bytes;
        // reading it whole could exhaust memory (04 M9).
        if meta.size >= REFUSE_BYTES {
            oversized.insert(path, meta.size);
            continue;
        }
        let Some(data) = workspace
            .read(&key)
            .await
            .map_err(|e| io("a workspace file can't be read", &e))?
        else {
            continue; // deleted since the listing
        };
        let size = data.len() as u64;
        if size >= REFUSE_BYTES {
            oversized.insert(path, size); // it grew since the listing
            continue;
        }
        files.insert(path, Arc::from(data));
    }
    let mut inputs = Inputs {
        files,
        oversized,
        lock: ModulesLock::empty(),
        modules: BTreeMap::new(),
        warnings,
    };
    if let Some(src) = inputs.text(LOCK_PATH).map_err(|d| vec![*d])? {
        inputs.lock = ModulesLock::parse(src).map_err(|e| {
            vec![Diagnostic::error(
                module_host::codes::E_MODULE_LOCK,
                e.to_string(),
            )]
        })?;
    }
    let errors = sitelock::check(&inputs.lock, registry);
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut errors = Vec::new();
    for row in inputs.lock.modules() {
        let package = match registry.load(data, &row.id, &row.version).await {
            Ok(p) => p,
            Err(ModuleError::Refused(ds)) => {
                errors.extend(ds);
                continue;
            }
            Err(e) => return Err(io(&format!("{} {}", row.id, row.version), &e)),
        };
        let component = match package.renderer() {
            Some(wasm) => Some(
                load_component(engine, data, wasm)
                    .await
                    .map_err(|e| io(&format!("{} {}'s renderer", row.id, row.version), &e))?
                    .0,
            ),
            None => None,
        };
        inputs.modules.insert(
            row.id.clone(),
            LockedModule {
                id: row.id.clone(),
                version: row.version.clone(),
                package,
                component,
            },
        );
    }
    if errors.is_empty() {
        Ok(inputs)
    } else {
        Err(errors)
    }
}
