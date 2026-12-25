//! The module registry: installed packages and built-ins, by id and version
//! (01 §2.2, §2.3, §2.4, §2.5; 04 M11, T4.8; phase 07 decision D).
//!
//! - Packages live unchanged at `modules/<id>/<version>/package.sitemod` in
//!   the Store (decision D). [`Registry::scan`] reads the `module.toml`
//!   inside each one at start-up and records its sha256.
//! - Built-ins come from bytes the binary supplies
//!   ([`Registry::register_builtin`]); only they may be `core.*` (04 M11).
//! - [`Registry::load`] re-reads and **re-hashes** the package at every
//!   load (04 M11): a changed file is `E-MODULE-HASH` and is not used.
//! - [`Registry::resolve_chain`] builds the parent chain (01 §2.4).
//! - Several versions of one id can be installed side by side (01 §2.3).

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use model::manifest::ParentRef;
use model::validate::E_MANIFEST_CORE_RESERVED;
use model::{
    Diagnostic, EntryLocation, Manifest, ModuleId, ModuleSource, ModulesLock, Severity,
    ValidationContext, validate_manifest,
};
use semver::Version;
use store::{Key, Namespace, Precondition, Store};

use crate::HostError;
use crate::cache::sha256_hex;
use crate::codes::{E_MODULE_CHAIN, E_MODULE_HASH, E_MODULE_IN_USE, E_PACKAGE};
use crate::limits::MAX_CHAIN_DEPTH;
use crate::package::{Package, read_manifest, read_package};

/// The package file's name in `modules/<id>/<version>/` (decision D).
pub const PACKAGE_FILE: &str = "package.sitemod";

/// Why a package operation didn't happen: diagnostics about the module or
/// the site, or a failure of the host itself.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ModuleError {
    /// Refused; the diagnostics say why (origin host).
    #[error("{}", summary(.0))]
    Refused(Vec<Diagnostic>),
    /// The Store or wasmtime failed.
    #[error(transparent)]
    Host(#[from] HostError),
}

impl ModuleError {
    /// The diagnostics of a refusal; empty for a host failure.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        match self {
            Self::Refused(diags) => diags,
            Self::Host(_) => &[],
        }
    }

    pub(crate) fn one(d: Diagnostic) -> Self {
        Self::Refused(vec![d])
    }
}

impl From<store::Error> for ModuleError {
    fn from(e: store::Error) -> Self {
        Self::Host(HostError::Store(e))
    }
}

fn summary(diags: &[Diagnostic]) -> String {
    let parts: Vec<String> = diags
        .iter()
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    format!("refused: {}", parts.join("; "))
}

/// One installed module version (01 §2.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    /// The module id.
    pub id: ModuleId,
    /// The exact version.
    pub version: Version,
    /// The sha256 of the `.sitemod` bytes (decision D).
    pub sha256: String,
    /// A package or a built-in (dev links are not in the registry).
    pub source: ModuleSource,
    /// Its manifest, as read at scan or install.
    pub manifest: Manifest,
}

impl RegistryEntry {
    /// `<id> <version>`, for messages.
    pub fn label(&self) -> String {
        format!("{} {}", self.id, self.version)
    }
}

#[derive(Debug, Clone)]
struct Slot {
    entry: RegistryEntry,
    /// The bytes of a built-in; packages are read from the Store.
    builtin: Option<Bytes>,
}

/// Installed modules by id, then version (01 §2.2, §2.3).
#[derive(Debug, Clone, Default)]
pub struct Registry {
    modules: BTreeMap<ModuleId, BTreeMap<Version, Slot>>,
}

/// `modules/<id>/<version>/package.sitemod`.
pub fn package_key(id: &ModuleId, version: &Version) -> Result<Key, Vec<Diagnostic>> {
    Key::parse(&format!("modules/{id}/{version}/{PACKAGE_FILE}")).map_err(|e| {
        vec![Diagnostic::error(
            E_PACKAGE,
            format!("{id} {version} can't be stored under modules/: {e}"),
        )]
    })
}

fn module_dir_key(id: &ModuleId, version: &Version) -> Result<Key, Vec<Diagnostic>> {
    Key::parse(&format!("modules/{id}/{version}")).map_err(|e| {
        vec![Diagnostic::error(
            E_PACKAGE,
            format!("{id} {version} can't be stored under modules/: {e}"),
        )]
    })
}

fn chain_error(message: String) -> Vec<Diagnostic> {
    vec![Diagnostic::error(E_MODULE_CHAIN, message)]
}

impl Registry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// The start-up scan (01 §2.2, decision D): every
    /// `modules/<id>/<version>/package.sitemod`, read only as far as its
    /// `module.toml`. Other files under `modules/` are ignored. A package
    /// that can't be read, that holds another id or version than its
    /// folder says, or that claims a `core.*` id (04 M11) is left out with
    /// a diagnostic; the rest of the scan goes on.
    pub async fn scan(store: &dyn Store) -> Result<(Self, Vec<Diagnostic>), HostError> {
        let mut registry = Self::new();
        let mut diags = Vec::new();
        for meta in store.list(&Namespace::Modules.root()).await? {
            let segments: Vec<&str> = meta.key.segments().collect();
            let [_, id, version, file] = segments.as_slice() else {
                continue;
            };
            if *file != PACKAGE_FILE {
                continue;
            }
            let at = meta.key.as_str();
            let (Ok(id), Ok(version)) = (ModuleId::parse(id), Version::parse(version)) else {
                diags.push(Diagnostic::error(
                    E_PACKAGE,
                    format!("{at}: the folder isn't modules/<id>/<version>/"),
                ));
                continue;
            };
            let body = match store.get(&meta.key).await {
                Ok(Some(obj)) => obj.body,
                Ok(None) => continue,
                Err(e) => {
                    diags.push(Diagnostic::error(E_PACKAGE, format!("{at}: {e}")));
                    continue;
                }
            };
            let (sha256, manifest) = match read_manifest(&body) {
                Ok(read) => read,
                Err(found) => {
                    diags.extend(found.into_iter().map(|mut d| {
                        d.message = format!("{at}: {}", d.message);
                        d
                    }));
                    continue;
                }
            };
            if manifest.module.id != id || manifest.module.version != version {
                diags.push(Diagnostic::error(
                    E_PACKAGE,
                    format!(
                        "{at} holds {} {}, not {id} {version}",
                        manifest.module.id, manifest.module.version
                    ),
                ));
                continue;
            }
            if id.is_core() {
                diags.push(
                    Diagnostic::error(
                        E_MANIFEST_CORE_RESERVED,
                        format!(
                            "{at}: '{id}': core.* ids are reserved for built-in modules, \
                             not an installed package"
                        ),
                    )
                    .with_field("module.id"),
                );
                continue;
            }
            registry.insert(
                RegistryEntry {
                    id,
                    version,
                    sha256,
                    source: ModuleSource::Package,
                    manifest,
                },
                None,
            );
        }
        Ok((registry, diags))
    }

    /// Registers a built-in from bytes the binary supplies (01 §2.7,
    /// 04 M11). It must be `core.*`, and its manifest must pass
    /// [`validate_manifest`] with its parent chain (register parents
    /// first). Registering the same bytes again is a no-op; other bytes
    /// for a registered id and version are `E-MODULE-HASH`. Warnings are
    /// returned with the entry.
    pub fn register_builtin(
        &mut self,
        bytes: Bytes,
    ) -> Result<(RegistryEntry, Vec<Diagnostic>), Vec<Diagnostic>> {
        let package = read_package(&bytes)?;
        let m = package.manifest();
        if !m.module.id.is_core() {
            return Err(vec![
                Diagnostic::error(
                    E_PACKAGE,
                    format!("the built-in {} must have a core.* id", m.module.id),
                )
                .with_field("module.id"),
            ]);
        }
        if let Some(existing) = self.same_or_conflict(&package, ModuleSource::Builtin)? {
            return Ok((existing, Vec::new()));
        }
        let ctx = self.validation_context(m, package.probes(), ModuleSource::Builtin, None)?;
        let warnings = split_errors(validate_manifest(m, &ctx))?;
        let entry = RegistryEntry {
            id: m.module.id.clone(),
            version: m.module.version.clone(),
            sha256: package.sha256().to_owned(),
            source: ModuleSource::Builtin,
            manifest: m.clone(),
        };
        self.insert(entry.clone(), Some(bytes));
        Ok((entry, warnings))
    }

    /// `Ok(Some(entry))` if exactly this package is registered already,
    /// `Ok(None)` if the id and version are free, `E-MODULE-HASH` if they
    /// hold other bytes (01 §2.2: a version is immutable once installed).
    pub(crate) fn same_or_conflict(
        &self,
        package: &Package,
        source: ModuleSource,
    ) -> Result<Option<RegistryEntry>, Vec<Diagnostic>> {
        let m = package.manifest();
        let Some(existing) = self.get(&m.module.id, &m.module.version) else {
            return Ok(None);
        };
        if existing.sha256 == package.sha256() && existing.source == source {
            return Ok(Some(existing.clone()));
        }
        Err(vec![Diagnostic::error(
            E_MODULE_HASH,
            format!(
                "{} is already installed with sha256 {}; this package has sha256 {}. \
                 Give the new package another version, or uninstall the installed one first",
                existing.label(),
                existing.sha256,
                package.sha256()
            ),
        )])
    }

    pub(crate) fn insert(&mut self, entry: RegistryEntry, builtin: Option<Bytes>) {
        self.modules
            .entry(entry.id.clone())
            .or_default()
            .insert(entry.version.clone(), Slot { entry, builtin });
    }

    fn slot(&self, id: &ModuleId, version: &Version) -> Option<&Slot> {
        self.modules.get(id)?.get(version)
    }

    /// The entry for `id` at exactly `version`.
    pub fn get(&self, id: &ModuleId, version: &Version) -> Option<&RegistryEntry> {
        self.slot(id, version).map(|s| &s.entry)
    }

    /// Every installed version of `id`, lowest first.
    pub fn versions(&self, id: &ModuleId) -> impl Iterator<Item = &RegistryEntry> {
        self.modules
            .get(id)
            .into_iter()
            .flat_map(|versions| versions.values().map(|s| &s.entry))
    }

    /// Every entry, by id and then version.
    pub fn entries(&self) -> impl Iterator<Item = &RegistryEntry> {
        self.modules
            .values()
            .flat_map(|versions| versions.values().map(|s| &s.entry))
    }

    /// Loads a module for use: reads the package again, **re-hashes it**
    /// (04 M11) and checks it like at install ([`read_package`]). A
    /// package whose bytes changed since the scan or the install, or that
    /// disappeared, is `E-MODULE-HASH` and is not used. Built-ins are
    /// re-hashed too.
    pub async fn load(
        &self,
        store: &dyn Store,
        id: &ModuleId,
        version: &Version,
    ) -> Result<Package, ModuleError> {
        let Some(slot) = self.slot(id, version) else {
            return Err(ModuleError::Refused(chain_error(format!(
                "{id} {version} isn't installed"
            ))));
        };
        let bytes = match &slot.builtin {
            Some(bytes) => bytes.clone(),
            None => {
                let key = package_key(id, version).map_err(ModuleError::Refused)?;
                match store.get(&key).await? {
                    Some(obj) => obj.body,
                    None => {
                        return Err(ModuleError::one(Diagnostic::error(
                            E_MODULE_HASH,
                            format!(
                                "{key} is missing; {id} {version} isn't used. \
                                 Install the package again"
                            ),
                        )));
                    }
                }
            }
        };
        let actual = sha256_hex(&bytes);
        if actual != slot.entry.sha256 {
            return Err(ModuleError::one(Diagnostic::error(
                E_MODULE_HASH,
                format!(
                    "the package of {id} {version} changed since it was installed \
                     (sha256 {actual}, expected {}); it isn't used. Install the package again",
                    slot.entry.sha256
                ),
            )));
        }
        read_package(&bytes).map_err(ModuleError::Refused)
    }

    /// The parent chain of an installed module: the module first, then its
    /// parent, up to the root (01 §2.4). See [`Registry::resolve_ancestors`].
    pub fn resolve_chain(
        &self,
        id: &ModuleId,
        version: &Version,
        lock: Option<&ModulesLock>,
    ) -> Result<Vec<&RegistryEntry>, Vec<Diagnostic>> {
        let Some(entry) = self.get(id, version) else {
            return Err(chain_error(format!("{id} {version} isn't installed")));
        };
        let mut chain = vec![entry];
        chain.extend(self.resolve_ancestors(&entry.manifest, lock)?);
        Ok(chain)
    }

    /// The ancestors of the module `manifest` describes, nearest first
    /// (01 §2.4). For each parent, the site lock's version is used when the
    /// lock has a row for its id (a site uses one version per id, 01 §2.3);
    /// otherwise the highest installed version that matches the range.
    /// `E-MODULE-CHAIN` for a missing parent, an unmet range, a cycle, or a
    /// chain of more than [`MAX_CHAIN_DEPTH`] modules counting the module
    /// itself.
    pub fn resolve_ancestors(
        &self,
        manifest: &Manifest,
        lock: Option<&ModulesLock>,
    ) -> Result<Vec<&RegistryEntry>, Vec<Diagnostic>> {
        let mut path = vec![format!(
            "{} {}",
            manifest.module.id, manifest.module.version
        )];
        let mut seen: BTreeSet<&ModuleId> = BTreeSet::from([&manifest.module.id]);
        let mut ancestors = Vec::new();
        let mut current = manifest;
        while let Some(parent) = &current.module.parent {
            let child = format!("{} {}", current.module.id, current.module.version);
            if seen.contains(&parent.id) {
                return Err(chain_error(format!(
                    "the parent chain has a cycle: {} → {}",
                    path.join(" → "),
                    parent.id
                )));
            }
            if path.len() >= MAX_CHAIN_DEPTH {
                return Err(chain_error(format!(
                    "the parent chain of {} {} is longer than {MAX_CHAIN_DEPTH} modules \
                     ({} → {} …)",
                    manifest.module.id,
                    manifest.module.version,
                    path.join(" → "),
                    parent.id
                )));
            }
            let next = self.pick_parent(&child, parent, lock)?;
            seen.insert(&next.id);
            path.push(next.label());
            ancestors.push(next);
            current = &next.manifest;
        }
        Ok(ancestors)
    }

    fn pick_parent(
        &self,
        child: &str,
        parent: &ParentRef,
        lock: Option<&ModulesLock>,
    ) -> Result<&RegistryEntry, Vec<Diagnostic>> {
        let (pid, range) = (&parent.id, &parent.version);
        if let Some(row) = lock.and_then(|l| l.get(pid)) {
            if !range.matches(&row.version) {
                return Err(chain_error(format!(
                    "{child} needs its parent {pid} {range}, but the site lock uses {pid} {}",
                    row.version
                )));
            }
            return self.get(pid, &row.version).ok_or_else(|| {
                chain_error(format!(
                    "{child} needs its parent {pid} {} (from the site lock), which isn't installed",
                    row.version
                ))
            });
        }
        let installed: Vec<&RegistryEntry> = self.versions(pid).collect();
        if installed.is_empty() {
            return Err(chain_error(format!(
                "{child} needs its parent {pid} {range}, which isn't installed"
            )));
        }
        installed
            .iter()
            .rev()
            .find(|e| range.matches(&e.version))
            .copied()
            .ok_or_else(|| {
                let have: Vec<String> = installed.iter().map(|e| e.version.to_string()).collect();
                chain_error(format!(
                    "{child} needs its parent {pid} {range}, but only {} installed",
                    have.join(", ") + if have.len() == 1 { " is" } else { " are" }
                ))
            })
    }

    /// What [`validate_manifest`] needs beyond the manifest (01 §2.1, D8):
    /// the probes, the ancestors' added checks and header namespaces (from
    /// the resolved chain), and the inner slots of the modules its
    /// contributions target, with their ancestors' (01 §2.4: slots are a
    /// union down the chain), over every installed version.
    pub fn validation_context(
        &self,
        manifest: &Manifest,
        probes: BTreeSet<String>,
        source: ModuleSource,
        lock: Option<&ModulesLock>,
    ) -> Result<ValidationContext, Vec<Diagnostic>> {
        let ancestors = self.resolve_ancestors(manifest, lock)?;
        let mut ctx = ValidationContext::new(source);
        ctx.probes = probes;
        for a in &ancestors {
            ctx.chain_checks
                .extend(a.manifest.checks.add.iter().cloned());
            ctx.ancestor_namespaces.insert(a.id.namespace().to_owned());
        }
        let targets: BTreeSet<&ModuleId> = manifest
            .contributions
            .iter()
            .filter_map(|c| c.target.as_ref())
            .flat_map(|t| t.modules.iter())
            .collect();
        for target in targets {
            let mut chains: Vec<Vec<&Manifest>> = Vec::new();
            if *target == manifest.module.id {
                let mut chain = vec![manifest];
                chain.extend(ancestors.iter().map(|a| &a.manifest));
                chains.push(chain);
            }
            for entry in self.versions(target) {
                let mut chain = vec![&entry.manifest];
                if let Ok(up) = self.resolve_ancestors(&entry.manifest, lock) {
                    chain.extend(up.into_iter().map(|a| &a.manifest));
                }
                chains.push(chain);
            }
            for m in chains.into_iter().flatten() {
                ctx.inner_slots.extend(m.slots.provides.iter().cloned());
            }
        }
        Ok(ctx)
    }

    /// Uninstalls a package (01 §2.5): refused with `E-MODULE-IN-USE` while
    /// any entry uses it (`users`, from the site layer), and for built-ins.
    /// Deletes everything under `modules/<id>/<version>/`, the package
    /// first. `Ok(false)` if it wasn't installed.
    pub async fn uninstall(
        &mut self,
        store: &dyn Store,
        id: &ModuleId,
        version: &Version,
        users: &[EntryLocation],
    ) -> Result<bool, ModuleError> {
        let Some(slot) = self.slot(id, version) else {
            return Ok(false);
        };
        if slot.builtin.is_some() {
            return Err(ModuleError::one(Diagnostic::error(
                E_MODULE_IN_USE,
                format!("{id} {version} is built into the editor and can't be uninstalled"),
            )));
        }
        if !users.is_empty() {
            const SHOWN: usize = 5;
            let mut names: Vec<String> = users
                .iter()
                .take(SHOWN)
                .map(|p| p.source_file().to_string())
                .collect();
            if users.len() > SHOWN {
                names.push(format!("and {} more", users.len() - SHOWN));
            }
            let count = if users.len() == 1 {
                "1 entry uses".to_owned()
            } else {
                format!("{} entries use", users.len())
            };
            return Err(ModuleError::one(Diagnostic::error(
                E_MODULE_IN_USE,
                format!(
                    "{id} {version} can't be uninstalled: {count} it ({})",
                    names.join(", ")
                ),
            )));
        }
        let package = package_key(id, version).map_err(ModuleError::Refused)?;
        let dir = module_dir_key(id, version).map_err(ModuleError::Refused)?;
        store.delete(&package, Precondition::None).await?;
        for meta in store.list(&dir).await? {
            store.delete(&meta.key, Precondition::None).await?;
        }
        if let Some(versions) = self.modules.get_mut(id) {
            versions.remove(version);
            if versions.is_empty() {
                self.modules.remove(id);
            }
        }
        Ok(true)
    }
}

/// Splits validation output: errors refuse, warnings are returned.
pub(crate) fn split_errors(diags: Vec<Diagnostic>) -> Result<Vec<Diagnostic>, Vec<Diagnostic>> {
    if diags.iter().any(|d| d.severity == Severity::Error) {
        Err(diags)
    } else {
        Ok(diags)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_d_package_key_layout() {
        let id = ModuleId::parse("me.recipe").unwrap();
        let key = package_key(&id, &Version::parse("1.2.0-rc.1").unwrap()).unwrap();
        assert_eq!(key.as_str(), "modules/me.recipe/1.2.0-rc.1/package.sitemod");
        assert_eq!(key.namespace(), Namespace::Modules);
    }

    #[test]
    fn module_error_summarizes_its_diagnostics() {
        let e = ModuleError::Refused(vec![
            Diagnostic::error(E_PACKAGE, "a"),
            Diagnostic::error(E_MODULE_HASH, "b"),
        ]);
        assert_eq!(e.to_string(), "refused: E-PACKAGE: a; E-MODULE-HASH: b");
        assert_eq!(e.diagnostics().len(), 2);
    }
}
