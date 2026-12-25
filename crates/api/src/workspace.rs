//! The workspace service (phase 14 task 6; 01 §5.3, §6.2, §7.2; 02 J8;
//! plan decisions G and I).
//!
//! It holds the server's copy of the site in the Editor profile, the
//! [`View`]: every entry's source, id, module and diagnostics, the other
//! files' metadata, the config, the lock and the locked modules' manifests.
//! The same state is loaded into the service's own render-core instance,
//! which parses, serializes and answers `inbound` for the API. The view
//! serves `/preview/snapshot`, and every change to it is pushed to the
//! change feed as a `snapshot.delta` with the exact ops render-core got.
//!
//! - **Writes by the API** call [`Workspace::refresh`] at once, with the
//!   client's change id as `origin` (01 §7.2: the client ignores its own
//!   echo). The watcher sees the same write later and finds nothing new.
//! - **Outside edits** reach it through the store's watcher, debounced.
//! - A change the ops can't express (the lock, a removed config, a watcher
//!   rescan) **reloads** everything and resets the feed, so clients reload
//!   the snapshot (01 §7.2).
//! - Entry ids come from render-core's own parse of each entry; the id
//!   index is the view itself, always current.
//! - The locked modules' packages, as the load read and hash-checked them
//!   (04 M11), stay in the view with their resolved chains
//!   ([`PreviewModule`]): the preview bundle's code comes from these bytes,
//!   never from disk (01 §6.2; phase 15 decision D).
//!
//! Logs name paths and ids only, never entry text or diagnostic messages
//! (security-editor-service.md; diagnostics quote entry text).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use engine::LockedModule;
use futures::StreamExt;
use model::diagnostic::{Diagnostic, Origin};
use model::effective::fold;
use model::{Manifest, ModuleId, ModulesLock};
use module_host::HostEngine;
use module_host::package::Package;
use module_host::pool::CallPool;
use module_host::rc::{RenderCoreHost, from_wit_list};
use module_host::registry::Registry;
use serde_json::{Value, json};
use store::{Change, ETag, Key, LocalFs, Namespace, Store};
use tokio::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::changes::ChangeLog;
use crate::error::{ApiError, ApiResult};

/// Outside edits are collected this long before they are applied.
const DEBOUNCE: Duration = Duration::from_millis(100);
/// How long to wait before watching again after the watcher stopped.
const REWATCH: Duration = Duration::from_secs(5);

/// One entry in the view.
#[derive(Debug, Clone)]
pub struct EntryState {
    /// The file's text.
    pub source: String,
    /// The store's ETag of that text.
    pub etag: Option<ETag>,
    /// The header's `id`, if render-core could read it.
    pub id: Option<String>,
    /// The header's `module`.
    pub module: Option<String>,
    /// render-core's diagnostics for the entry (parse errors, or the
    /// warnings of a valid entry), as JSON.
    pub diagnostics: Value,
    /// The files it shows, as it names them (R6, DEC-35:
    /// [`engine::relocate::references`]); `None` when it has errors.
    pub media: Option<Arc<BTreeSet<String>>>,
}

/// The server's copy of the Editor snapshot (01 §6.2).
#[derive(Debug, Clone, Default)]
pub struct View {
    /// Entries by repository path (`_source/…md`).
    pub entries: BTreeMap<String, EntryState>,
    /// Every other file under `_source/`, by path: its snapshot item.
    pub files: BTreeMap<String, Value>,
    /// `_source/_site/config.toml`.
    pub config: Option<String>,
    /// `_source/_site/modules.lock`.
    pub lock: Option<String>,
    /// The locked modules' manifest items.
    pub manifests: Vec<Value>,
    /// The locked modules whose chain resolves, by id, for the preview
    /// bundle (01 §6.2).
    pub modules: BTreeMap<ModuleId, PreviewModule>,
    /// Why the last full load failed, if it did; the view is then empty.
    pub load_errors: Vec<Diagnostic>,
}

/// One locked module as the preview worker needs it (01 §6.2, §7.1, §7.3;
/// phase 15).
#[derive(Debug, Clone)]
pub struct PreviewModule {
    /// Its package, read and hash-checked by this load (04 M11). Its
    /// renderer and files are what the preview serves.
    pub package: Arc<Package>,
    /// Its parent as the site lock resolves it: id and exact version.
    pub parent: Option<(ModuleId, String)>,
    /// `limits.deadline-ms` of the effective manifest (01 §2.4, §4.3).
    pub deadline_ms: u32,
    /// The effective manifest's library files, ancestors first, each
    /// script after its style sheets, as the site build lists them.
    pub libraries: Vec<LibraryFile>,
}

/// One file of a library in effect for a module (01 §2.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryFile {
    /// The shared-file key render-core asks for: `lib:<owner>/<file>`.
    pub key: String,
    /// The owner's package.
    pub package: Arc<Package>,
    /// The file's path in that package.
    pub path: String,
}

/// The start of the warning for a locked module the preview leaves out.
const LEFT_OUT: &str = "the preview leaves a locked module out";

/// The preview's view of the locked modules: each one's chain resolved as
/// the site build resolves it (the registry with the lock, 01 §2.4, DEC-22)
/// and folded. A module whose chain doesn't resolve or fold is left out,
/// with a warning that names it: its pages can't render anywhere, and the
/// site build reports why.
fn preview_modules(
    registry: &Registry,
    lock: &ModulesLock,
    locked: BTreeMap<ModuleId, LockedModule>,
) -> BTreeMap<ModuleId, PreviewModule> {
    let packages: BTreeMap<ModuleId, Arc<Package>> = locked
        .into_iter()
        .map(|(id, m)| (id, Arc::new(m.package)))
        .collect();
    let mut out = BTreeMap::new();
    for (id, package) in &packages {
        let version = &package.manifest().module.version;
        let chain = match registry.resolve_chain(id, version, Some(lock)) {
            Ok(chain) => chain,
            Err(ds) => {
                let codes: Vec<&str> = ds.iter().map(|d| d.code.as_str()).collect();
                tracing::warn!(module = %id, ?codes, "{LEFT_OUT}: its chain doesn't resolve");
                continue;
            }
        };
        let members: Option<Vec<&Arc<Package>>> = chain
            .iter()
            .map(|e| {
                let p = packages.get(&e.id)?;
                let same = p.manifest().module.version == e.version && p.sha256() == e.sha256;
                same.then_some(p)
            })
            .collect();
        let Some(members) = members else {
            tracing::warn!(module = %id, "{LEFT_OUT}: its chain leaves the site lock");
            continue;
        };
        let manifests: Vec<&Manifest> = members.iter().map(|p| p.manifest()).collect();
        let effective = match fold(&manifests) {
            Ok(e) => e,
            Err(e) => {
                tracing::warn!(module = %id, error = %e, "{LEFT_OUT}: its chain doesn't fold");
                continue;
            }
        };
        let mut libraries = Vec::new();
        for (owner, lib) in &effective.libraries {
            let Some(owner_package) = members.iter().find(|p| &p.manifest().module.id == owner)
            else {
                continue;
            };
            for f in lib.css.iter().chain(std::iter::once(&lib.script)) {
                libraries.push(LibraryFile {
                    key: format!("lib:{owner}/{f}"),
                    package: Arc::clone(owner_package),
                    path: f.as_str().to_owned(),
                });
            }
        }
        let parent = members.get(1).map(|p| {
            let m = &p.manifest().module;
            (m.id.clone(), m.version.to_string())
        });
        out.insert(
            id.clone(),
            PreviewModule {
                package: Arc::clone(package),
                parent,
                deadline_ms: effective.deadline_ms,
                libraries,
            },
        );
    }
    out
}

impl View {
    /// The snapshot JSON (snapshot version 1, Editor profile).
    pub fn snapshot(&self) -> Value {
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(|(p, e)| json!({ "path": p, "source": e.source }))
            .collect();
        json!({
            "version": 1,
            "profile": "editor",
            "entries": entries,
            "config": self.config,
            "lock": self.lock,
            "manifests": self.manifests,
            "files": self.files.values().collect::<Vec<_>>(),
        })
    }

    /// The path of the entry with this id. When two share it (render-core
    /// reports the duplicate), the first in path order, one at an address
    /// before a draft in its folder (DEC-35), as in render-core's index.
    pub fn path_of(&self, id: &str) -> Option<&str> {
        self.entries
            .iter()
            .filter(|(_, e)| e.id.as_deref() == Some(id))
            .map(|(p, _)| p.as_str())
            .min_by_key(|p| model::in_drafts_folder(p))
    }

    fn files_op(&self) -> Value {
        json!({ "op": "put-files", "files": self.files.values().collect::<Vec<_>>() })
    }
}

/// What `editor.parse-entry` says about one source.
#[derive(Debug, Clone)]
pub struct Parsed {
    /// The model JSON, when the entry is valid.
    pub model: Option<Value>,
    /// The header's `id`.
    pub id: Option<String>,
    /// The header's `module`.
    pub module: Option<String>,
    /// Errors (invalid entry) or warnings (valid one), as JSON.
    pub diagnostics: Value,
}

/// The workspace service. Cheap to share: hold it in an `Arc`.
pub struct Workspace {
    store: LocalFs,
    engine: HostEngine,
    pool: Arc<CallPool>,
    core: Arc<std::sync::Mutex<RenderCoreHost>>,
    registry: RwLock<Registry>,
    view: Mutex<View>,
    /// Held to write a file of an entry (shared) or to move entries (alone).
    places: RwLock<()>,
    changes: Arc<ChangeLog>,
}

impl std::fmt::Debug for Workspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workspace")
            .field("root", &self.store.root())
            .finish_non_exhaustive()
    }
}

fn repo_path(key: &Key) -> Option<&str> {
    let p = key.as_str().strip_prefix("workspace/")?;
    p.starts_with("_source/").then_some(p)
}

fn workspace_key(path: &str) -> Result<Key, ApiError> {
    Key::parse(&format!("workspace/{path}"))
        .map_err(|_| ApiError::bad_request("path", "this isn't a valid workspace path"))
}

fn diagnostics_json(ds: &[Diagnostic]) -> Value {
    serde_json::to_value(ds).unwrap_or_else(|_| json!([]))
}

impl Workspace {
    /// Opens the service on a data folder: scans the installed modules,
    /// instantiates render-core (through the precompile cache) and loads
    /// the workspace.
    pub async fn open(
        store: LocalFs,
        engine: HostEngine,
        pool: Arc<CallPool>,
        changes: Arc<ChangeLog>,
        render_core: &[u8],
    ) -> Result<Arc<Self>, module_host::HostError> {
        let (registry, scan) = Registry::scan(&store).await?;
        for d in &scan {
            tracing::warn!(code = %d.code, "installed module skipped");
        }
        let (rc, _) = RenderCoreHost::from_cache(&engine, &store, render_core).await?;
        let ws = Arc::new(Self {
            store,
            engine,
            pool,
            core: Arc::new(std::sync::Mutex::new(rc)),
            registry: RwLock::new(registry),
            view: Mutex::new(View::default()),
            places: RwLock::new(()),
            changes,
        });
        crate::deleted::prune(&ws.store, crate::ids::unix_ms()).await;
        ws.reload().await;
        Ok(ws)
    }

    /// The data folder's store.
    pub fn store(&self) -> &LocalFs {
        &self.store
    }

    /// The wasmtime engine.
    pub fn engine(&self) -> &HostEngine {
        &self.engine
    }

    /// The change feed.
    pub fn changes(&self) -> &Arc<ChangeLog> {
        &self.changes
    }

    /// The installed modules.
    pub async fn registry(&self) -> RwLockReadGuard<'_, Registry> {
        self.registry.read().await
    }

    /// Keeps every entry where it is until the guard is dropped, so a write
    /// that looked an entry up lands beside it. Taken before the lookup.
    pub async fn stay(&self) -> RwLockReadGuard<'_, ()> {
        self.places.read().await
    }

    /// Moves of entries happen one at a time, with no write in between
    /// (DEC-35, 04 M8). Taken before the lookup.
    pub async fn relocate(&self) -> RwLockWriteGuard<'_, ()> {
        self.places.write().await
    }

    /// The view, locked. Hold it only briefly: the watcher and every write
    /// wait for it.
    pub async fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().await
    }

    /// The snapshot and the feed's rev, taken together (01 §6.2, §7.1).
    pub async fn snapshot(&self) -> (String, Value) {
        let view = self.view.lock().await;
        // Every change to the view pushes its event while holding this
        // lock, so the rev read here matches the snapshot.
        (self.changes.rev(), view.snapshot())
    }

    /// Runs `f` on render-core, on the call pool (01 §1.1, DEC-22: wasmtime
    /// calls never run on the async threads).
    pub async fn call<T, F>(&self, f: F) -> ApiResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut RenderCoreHost) -> T + Send + 'static,
    {
        let core = Arc::clone(&self.core);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.pool
            .submit(move || {
                // A panic in a host call is a bug in the host; the instance
                // is still usable, so a poisoned lock is taken as is.
                let mut c = core.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = tx.send(f(&mut c));
            })
            .map_err(|_| ApiError::busy("the editor is busy; try again"))?;
        rx.await
            .map_err(|_| ApiError::internal(&"a render-core call panicked"))
    }

    /// `editor.parse-entry` on `source`, with the header's id and module.
    pub async fn parse(&self, source: String) -> ApiResult<Parsed> {
        let source_copy = source.clone();
        let r = self
            .call(move |c| c.call(|rc, s| rc.site_module_editor().call_parse_entry(s, &source)))
            .await?;
        Ok(match r {
            Ok(Ok(json)) => parsed(&json),
            Ok(Err(ds)) => refused(&source_copy, &from_wit_list(ds, &Origin::RenderCore)),
            Err(trapped) => refused(&source_copy, &[*trapped.diagnostic]),
        })
    }

    /// `editor.serialize-entry`: the canonical source of a model JSON.
    pub async fn serialize(&self, model: String) -> ApiResult<Result<String, Vec<Diagnostic>>> {
        let r = self
            .call(move |c| c.call(|rc, s| rc.site_module_editor().call_serialize_entry(s, &model)))
            .await?;
        Ok(match r {
            Ok(Ok(source)) => Ok(source),
            Ok(Err(ds)) => Err(from_wit_list(ds, &Origin::RenderCore)),
            Err(trapped) => Err(vec![*trapped.diagnostic]),
        })
    }

    /// Reads everything again: the view, render-core's snapshot, and a
    /// feed reset so every client reloads (01 §7.2). A workspace that can't
    /// be loaded (a lock that doesn't match the installed modules, an
    /// unreadable file) leaves an empty view with its errors.
    pub async fn reload(&self) {
        let mut view = self.view.lock().await;
        let next = self.load().await;
        let snapshot = next.snapshot();
        let bytes = serde_json::to_vec(&snapshot).unwrap_or_default();
        let loaded = self
            .call(move |c| c.load_snapshot(&bytes).map_err(|t| t.diagnostic))
            .await;
        *view = match loaded {
            Ok(Ok(Ok(()))) => next,
            Ok(Ok(Err(ds))) => View {
                load_errors: ds,
                ..View::default()
            },
            Ok(Err(d)) => View {
                load_errors: vec![*d],
                ..View::default()
            },
            Err(e) => {
                tracing::error!(code = e.code(), "render-core can't load the workspace");
                View::default()
            }
        };
        if !view.load_errors.is_empty() {
            let codes: Vec<&str> = view.load_errors.iter().map(|d| d.code.as_str()).collect();
            tracing::warn!(codes = ?codes, "the workspace didn't load");
        }
        self.changes.reset();
    }

    async fn load(&self) -> View {
        let registry = self.registry.read().await;
        let mut inputs = match engine::gather(
            engine::Workspace::Store(&self.store),
            &self.store,
            &registry,
            &self.engine,
        )
        .await
        {
            Ok(i) => i,
            Err(ds) => {
                return View {
                    load_errors: ds,
                    ..View::default()
                };
            }
        };
        let manifests = inputs
            .modules
            .values()
            .filter_map(engine::manifest_item)
            .collect();
        let locked = std::mem::take(&mut inputs.modules);
        let modules = preview_modules(&registry, &inputs.lock, locked);
        drop(registry);
        let mut view = View {
            manifests,
            modules,
            ..View::default()
        };
        for (path, data) in &inputs.files {
            if engine::is_entry_file(path) {
                continue;
            }
            view.files.insert(
                path.clone(),
                engine::file_item(path, Some(data), data.len() as u64),
            );
        }
        for (path, bytes) in &inputs.oversized {
            if !engine::is_entry_file(path) {
                view.files
                    .insert(path.clone(), engine::file_item(path, None, *bytes));
            }
        }
        view.config = inputs
            .file(engine::CONFIG_PATH)
            .map(|d| String::from_utf8_lossy(d).into_owned());
        view.lock = inputs
            .file(engine::LOCK_PATH)
            .map(|d| String::from_utf8_lossy(d).into_owned());
        let mut errors = Vec::new();
        for (path, data) in &inputs.files {
            if !engine::is_entry_file(path) {
                continue;
            }
            let Ok(source) = std::str::from_utf8(data) else {
                errors.push(Diagnostic::error(
                    engine::codes::E_SOURCE_FILE,
                    format!("{path} isn't UTF-8"),
                ));
                continue;
            };
            let p = match self.parse(source.to_owned()).await {
                Ok(p) => p,
                Err(e) => {
                    tracing::error!(path = %path, code = e.code(), "an entry can't be parsed");
                    continue;
                }
            };
            view.entries
                .insert(path.clone(), entry_state(source.to_owned(), None, p));
        }
        // ETags, for telling the API's own writes from outside edits.
        if let Ok(list) = self
            .store
            .list(&Key::parse("workspace/_source").unwrap_or_else(|_| Namespace::Workspace.root()))
            .await
        {
            for meta in list {
                if let Some(p) = repo_path(&meta.key)
                    && let Some(e) = view.entries.get_mut(p)
                {
                    e.etag = meta.etag;
                }
            }
        }
        if !errors.is_empty() {
            return View {
                load_errors: errors,
                ..View::default()
            };
        }
        view
    }

    /// Applies the current contents of these repository paths to the view,
    /// render-core and the feed (01 §7.2). `origin` is the client change id
    /// of an API write, `None` for an outside edit. A path whose ETag the
    /// view already has is skipped, so the watcher's echo of an API write
    /// is a no-op.
    pub async fn refresh(&self, paths: &[String], origin: Option<&str>) -> ApiResult<()> {
        let mut view = self.view.lock().await;
        if !view.load_errors.is_empty() {
            drop(view);
            self.reload().await;
            return Ok(());
        }
        let mut next = view.clone();
        let mut ops = Vec::new();
        let mut diagnostics = Vec::new();
        let mut files_changed = false;
        for path in paths {
            let key = workspace_key(path)?;
            if path == engine::LOCK_PATH {
                drop(view);
                self.reload().await;
                return Ok(());
            }
            let meta = match self.store.head(&key).await {
                Ok(m) => m,
                Err(e) => return self.reload_after(view, &e).await,
            };
            if path == engine::CONFIG_PATH {
                let obj = match self.store.get(&key).await {
                    Ok(o) => o,
                    Err(e) => return self.reload_after(view, &e).await,
                };
                let Some(obj) = obj else {
                    // The ops can't remove the config: reload.
                    drop(view);
                    self.reload().await;
                    return Ok(());
                };
                let text = String::from_utf8_lossy(&obj.body).into_owned();
                if next.config.as_deref() != Some(&text) {
                    ops.push(json!({ "op": "put-config", "source": text }));
                    next.config = Some(text);
                }
                continue;
            }
            if engine::is_entry_file(path) {
                let obj = match &meta {
                    Some(m)
                        if m.etag.is_some()
                            && next.entries.get(path).and_then(|e| e.etag.as_ref())
                                == m.etag.as_ref() =>
                    {
                        continue;
                    }
                    Some(m) if m.size < engine::media::REFUSE_BYTES => {
                        match self.store.get(&key).await {
                            Ok(o) => o,
                            Err(e) => return self.reload_after(view, &e).await,
                        }
                    }
                    _ => None,
                };
                let text = obj.as_ref().and_then(|o| std::str::from_utf8(&o.body).ok());
                match (text, obj.as_ref()) {
                    (Some(text), Some(o)) => {
                        // The text the view has already: only the version is
                        // news (a load doesn't know it).
                        if let Some(e) = next.entries.get_mut(path)
                            && e.source == text
                        {
                            e.etag.clone_from(&o.meta.etag);
                            continue;
                        }
                        let p = self.parse(text.to_owned()).await?;
                        let state = entry_state(text.to_owned(), o.meta.etag.clone(), p);
                        diagnostics.push(json!({
                            "type": "diagnostics",
                            "entry": state.id,
                            "path": path,
                            "list": state.diagnostics,
                        }));
                        ops.push(json!({ "op": "put-entry", "path": path, "source": text }));
                        next.entries.insert(path.clone(), state);
                    }
                    _ => {
                        if next.entries.remove(path).is_some() {
                            ops.push(json!({ "op": "remove-entry", "path": path }));
                        }
                    }
                }
                continue;
            }
            match meta {
                Some(m) => {
                    let data = if m.size < engine::media::REFUSE_BYTES {
                        match self.store.get(&key).await {
                            Ok(o) => o.map(|o| o.body),
                            Err(e) => return self.reload_after(view, &e).await,
                        }
                    } else {
                        None
                    };
                    let item = engine::file_item(path, data.as_deref(), m.size);
                    if next.files.get(path) != Some(&item) {
                        next.files.insert(path.clone(), item);
                        files_changed = true;
                    }
                }
                None => files_changed |= next.files.remove(path).is_some(),
            }
        }
        if files_changed {
            ops.push(next.files_op());
        }
        if ops.is_empty() {
            *view = next;
            return Ok(());
        }
        let delta = serde_json::to_vec(&json!({ "version": 1, "ops": ops }))
            .map_err(|e| ApiError::internal(&e))?;
        let applied = self
            .call(move |c| c.apply_delta(&delta).map_err(|t| t.diagnostic))
            .await?;
        if !matches!(applied, Ok(Ok(()))) {
            tracing::warn!("render-core refused a delta; reloading the workspace");
            drop(view);
            self.reload().await;
            return Ok(());
        }
        *view = next;
        self.changes.push(json!({
            "type": "snapshot.delta",
            "origin": origin,
            "ops": ops,
        }));
        for d in diagnostics {
            self.changes.push(d);
        }
        Ok(())
    }

    /// A changed path the store refuses as it is now (a link, a case-fold
    /// collision) or can't read: the ops can't say why, so reload, whose
    /// scan leaves such paths out as a fresh start would (D4, D5).
    async fn reload_after(&self, view: MutexGuard<'_, View>, e: &store::Error) -> ApiResult<()> {
        tracing::warn!(error = %e, "a changed path can't be read as it is; reloading");
        drop(view);
        self.reload().await;
        Ok(())
    }

    /// Scans the installed modules again (after an install or delete),
    /// reloads the workspace and tells clients (`module.changed`).
    pub async fn rescan_modules(&self) -> ApiResult<()> {
        let (registry, scan) = Registry::scan(&self.store)
            .await
            .map_err(|e| ApiError::internal(&e))?;
        for d in &scan {
            tracing::warn!(code = %d.code, "installed module skipped");
        }
        *self.registry.write().await = registry;
        self.reload().await;
        self.changes.push(json!({ "type": "module.changed" }));
        Ok(())
    }

    /// Watches the workspace and applies outside edits until the service
    /// stops (01 §5.3 `watch`; 02 J8). Runs forever; spawn it.
    pub async fn watch(self: Arc<Self>) {
        loop {
            let mut stream = self.store.watch(&Namespace::Workspace.root());
            while let Some(first) = stream.next().await {
                let mut batch = vec![first];
                let deadline = tokio::time::sleep(DEBOUNCE);
                tokio::pin!(deadline);
                loop {
                    tokio::select! {
                        () = &mut deadline => break,
                        next = stream.next() => match next {
                            Some(c) => batch.push(c),
                            None => break,
                        },
                    }
                }
                self.apply_changes(batch).await;
            }
            // The watcher stopped (its folder went away, or the OS refused):
            // read everything again, then watch again.
            self.reload().await;
            tokio::time::sleep(REWATCH).await;
        }
    }

    async fn apply_changes(&self, batch: Vec<Change>) {
        if batch.iter().any(|c| matches!(c, Change::Rescan)) {
            self.reload().await;
            return;
        }
        let mut paths: Vec<String> = batch
            .iter()
            .filter_map(|c| match c {
                Change::Changed(k) | Change::Removed(k) => repo_path(k).map(str::to_owned),
                Change::Rescan => None,
            })
            .collect();
        paths.sort();
        paths.dedup();
        if paths.is_empty() {
            return;
        }
        if let Err(e) = self.refresh(&paths, None).await {
            tracing::warn!(
                code = e.code(),
                "an outside edit couldn't be applied; reloading"
            );
            self.reload().await;
        }
    }

    /// The header of an entry's source, when its front matter reads, with
    /// no render-core call: the entry list's `draft`, and the checks of
    /// `adopt` and `move` (plan G).
    pub fn header(source: &str) -> Option<model::header::Header> {
        front_matter(source)
            .and_then(|fm| model::header::Header::parse(fm).ok())
            .map(|(h, _)| h)
    }
}

fn parsed(json: &str) -> Parsed {
    let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
    let header = v["model"]["front_matter"]
        .as_str()
        .and_then(|fm| model::header::Header::parse(fm).ok())
        .map(|(h, _)| h);
    Parsed {
        id: header
            .as_ref()
            .and_then(|h| h.id.as_ref())
            .map(|i| i.as_str().to_owned()),
        module: header.and_then(|h| h.module),
        diagnostics: v.get("diagnostics").cloned().unwrap_or_else(|| json!([])),
        model: v.get("model").cloned(),
    }
}

/// An entry render-core refused: its errors, and the id and module from
/// its header if the header itself reads, so the editor can still open the
/// entry by id to fix it (plan G).
fn refused(source: &str, ds: &[Diagnostic]) -> Parsed {
    let header = front_matter(source)
        .and_then(|fm| model::header::Header::parse(fm).ok())
        .map(|(h, _)| h);
    Parsed {
        model: None,
        id: header
            .as_ref()
            .and_then(|h| h.id.as_ref())
            .map(|i| i.as_str().to_owned()),
        module: header.and_then(|h| h.module),
        diagnostics: diagnostics_json(ds),
    }
}

/// The TOML between the opening `+++` line and the next `+++` line (spec
/// §1.1 envelope), without its final line feed. `None` without both lines.
pub fn front_matter(source: &str) -> Option<&str> {
    let s = source.strip_prefix('\u{feff}').unwrap_or(source);
    let rest = s
        .strip_prefix("+++\n")
        .or_else(|| s.strip_prefix("+++\r\n"))?;
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\n', '\r']) == "+++" {
            return Some(rest[..at].trim_end_matches(['\n', '\r']));
        }
        at += line.len();
    }
    None
}

/// `source` with other front matter: every byte outside it stays. `None`
/// when it has none.
pub fn with_front_matter(source: &str, new: &str) -> Option<String> {
    let old = front_matter(source)?;
    // `old` is a part of `source`, so this is where it starts.
    let at = old.as_ptr().addr() - source.as_ptr().addr();
    let (before, after) = (source.get(..at)?, source.get(at + old.len()..)?);
    // Front matter without a line had no line feed of its own.
    let feed = if old.is_empty() && !new.is_empty() {
        "\n"
    } else {
        ""
    };
    Some(format!("{before}{new}{feed}{after}"))
}

fn entry_state(source: String, etag: Option<ETag>, p: Parsed) -> EntryState {
    let media = p.model.as_ref().map(engine::relocate::references);
    EntryState {
        media: media.map(Arc::new),
        source,
        etag,
        id: p.id,
        module: p.module,
        diagnostics: p.diagnostics,
    }
}

impl Workspace {
    /// The editor's one call pool, for other module hosts of the service
    /// (the install's `describe()`), so its bounds hold for all of them
    /// (04 M9, DEC-22).
    pub fn pool(&self) -> &Arc<CallPool> {
        &self.pool
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_matter_is_read_between_the_fences() {
        assert_eq!(front_matter("+++\nid = \"a\"\n+++\nx"), Some("id = \"a\""));
        assert_eq!(
            front_matter("\u{feff}+++\r\nid = 1\r\n+++\r\n"),
            Some("id = 1")
        );
        assert_eq!(front_matter("+++\n+++\n"), Some(""));
        assert_eq!(front_matter("id = 1\n+++\n"), None);
        assert_eq!(front_matter("+++\nid = 1\n"), None);
    }

    /// DEC-35: another header leaves every other byte.
    #[test]
    fn dec35_front_matter_is_replaced_in_place() {
        for (source, want) in [
            ("+++\nid = 1\n+++\nx\n", "+++\nnew\n+++\nx\n"),
            (
                "\u{feff}+++\r\nid = 1\r\n+++\r\nx",
                "\u{feff}+++\r\nnew\r\n+++\r\nx",
            ),
            ("+++\n+++\nx", "+++\nnew\n+++\nx"),
        ] {
            assert_eq!(with_front_matter(source, "new").as_deref(), Some(want));
        }
        assert_eq!(with_front_matter("no header", "new"), None);
    }

    /// Plan G: an entry render-core refuses keeps its id when its header
    /// reads, so it can be opened and fixed.
    #[test]
    fn g_refused_entry_keeps_its_header_id() {
        let p = refused(
            "+++\nid = \"01jd0000000000000000000000\"\nmodule = \"m\"\n+++\n",
            &[],
        );
        assert_eq!(p.id.as_deref(), Some("01jd0000000000000000000000"));
        assert_eq!(p.module.as_deref(), Some("m"));
        assert!(refused("no header", &[]).id.is_none());
    }
}
