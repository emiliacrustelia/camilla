//! The module registry endpoints (requirement M2; 01 §2.2, §2.5, §6.1;
//! phase 14 task 9 and plan decisions E and H):
//!
//! - `GET /modules`: the installed modules, each with its id, version,
//!   source and whether the site lock uses that version;
//! - `POST /modules/install`: the raw `.sitemod` bytes as
//!   `application/octet-stream` (decision E), checked and stored by
//!   [`module_host::install::install`]; a refusal is 400 with the
//!   diagnostics;
//! - `DELETE /modules/{id}/{ver}`: uninstalls a version the site lock
//!   doesn't use (409 while it does);
//! - `POST /modules/link`: 501 until phase 26 builds `module link <dir>`
//!   (decision H).
//!
//! An install or delete is audited (04 T1.5) and rescans the registry,
//! which reloads the workspace and pushes `module.changed` (01 §7.2). One
//! of them runs at a time, so two rescans can't leave the older registry
//! in place.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use model::{Diagnostic, ModuleId, ModuleSource, ModulesLock};
use module_host::HostError;
use module_host::install::{InstallOutcome, Installed, install};
use module_host::limits::PACKAGE_MAX_TOTAL_BYTES;
use module_host::linker::ModuleHost;
use module_host::rc::RenderCoreHost;
use module_host::registry::{ModuleError, RegistryEntry};
use serde_json::{Value, json};
use store::{Key, Store};

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// The largest install body. A package holds at most
/// [`PACKAGE_MAX_TOTAL_BYTES`] (128 MiB) uncompressed (module-host decision
/// C), and stored or deflated entries are never much larger compressed.
/// The rest is the zip's own structure: at most 4 096 entries, each with a
/// local and a central header of about 100 bytes plus its name twice (at
/// most 1 KiB, `SafePath`), so under 9 MiB. 16 MiB of headroom covers that
/// and deflate's worst-case growth; anything larger can't be a package the
/// host would accept, and is refused before it is buffered (413).
pub const INSTALL_BODY_LIMIT: usize = (PACKAGE_MAX_TOTAL_BYTES + (16 << 20)) as usize;

/// One install or delete at a time (see the module docs).
#[derive(Debug, Default)]
struct Mutations(tokio::sync::Mutex<()>);

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/modules", get(list))
        .route(
            "/modules/install",
            post(install_package).layer(DefaultBodyLimit::max(INSTALL_BODY_LIMIT)),
        )
        .route("/modules/link", post(link))
        .route("/modules/{id}/{ver}", delete(uninstall))
        .layer(Extension(Arc::new(Mutations::default())))
}

fn source_name(s: ModuleSource) -> &'static str {
    match s {
        ModuleSource::Builtin => "builtin",
        ModuleSource::Package => "package",
        ModuleSource::DevLink => "dev-link",
    }
}

/// The site lock, as the workspace has it now.
enum SiteLock {
    /// No `_source/_site/modules.lock`.
    Absent,
    /// The parsed lock.
    Parsed(ModulesLock),
    /// A lock that doesn't parse: which versions it uses is unknown.
    Unreadable,
}

impl SiteLock {
    /// Whether the lock uses exactly this module version; `None` when the
    /// lock can't be read.
    fn uses(&self, e: &RegistryEntry) -> Option<bool> {
        match self {
            Self::Absent => Some(false),
            Self::Parsed(lock) => Some(lock.get(&e.id).is_some_and(|r| r.version == e.version)),
            Self::Unreadable => None,
        }
    }
}

/// Reads the lock from the store, not the view: a workspace that failed to
/// load (a lock that doesn't match the installed modules, say) has an
/// empty view, but its lock still names the versions the site uses.
async fn site_lock(store: &dyn Store) -> ApiResult<SiteLock> {
    let key = Key::parse(&format!("workspace/{}", engine::LOCK_PATH))
        .map_err(|e| ApiError::internal(&e))?;
    let Some(obj) = store.get(&key).await.map_err(|e| ApiError::internal(&e))? else {
        return Ok(SiteLock::Absent);
    };
    let parsed = std::str::from_utf8(&obj.body)
        .ok()
        .and_then(|s| ModulesLock::parse(s).ok());
    Ok(parsed.map_or(SiteLock::Unreadable, SiteLock::Parsed))
}

fn diagnostics_json(ds: &[Diagnostic]) -> Value {
    serde_json::to_value(ds).unwrap_or_else(|_| json!([]))
}

/// `GET /api/v1/modules`: `{modules: [{id, version, source, locked}]}`,
/// by id then version. `locked` is `null` when the site lock can't be
/// read.
async fn list(State(st): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    let lock = site_lock(st.workspace.store()).await?;
    let registry = st.workspace.registry().await;
    let modules: Vec<Value> = registry
        .entries()
        .map(|e| {
            json!({
                "id": e.id.as_str(),
                "version": e.version.to_string(),
                "source": source_name(e.source),
                "locked": lock.uses(e),
            })
        })
        .collect();
    Ok(Json(json!({ "modules": modules })))
}

/// Runs [`install`] off the async threads: it compiles the renderer and
/// runs its `describe()`, which block (01 §1.1). `describe()` runs on a
/// module host of its own, on the editor's call pool (DEC-22).
async fn run_install(st: &AppState, bytes: Bytes) -> ApiResult<Result<Installed, ModuleError>> {
    let ws = Arc::clone(&st.workspace);
    let rc_wasm = Arc::clone(&st.render_core);
    // Installed into a copy: the rescan afterwards replaces the registry.
    let mut registry = ws.registry().await.clone();
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        handle.block_on(async {
            let (rc, _) = RenderCoreHost::from_cache(ws.engine(), ws.store(), &rc_wasm).await?;
            let host = ModuleHost::new(ws.engine(), rc, Arc::clone(ws.pool()));
            Ok::<_, HostError>(
                install(
                    ws.engine(),
                    ws.store(),
                    &mut registry,
                    bytes,
                    ModuleSource::Package,
                    &|c, m| host.describe_package(c, m),
                )
                .await,
            )
        })
    })
    .await
    .map_err(|e| ApiError::internal(&e))?
    .map_err(|e| host_error(&e))
}

fn host_error(e: &HostError) -> ApiError {
    match e {
        HostError::PoolBusy => ApiError::busy("the editor is busy; try again"),
        e => ApiError::internal(e),
    }
}

/// `POST /api/v1/modules/install` (decision E): the `.sitemod` bytes.
/// Answers `{id, version, sha256, outcome, warnings}`; `outcome` is
/// `installed`, or `already-installed` for the same bytes again.
async fn install_package(
    State(st): State<Arc<AppState>>,
    Extension(mutations): Extension<Arc<Mutations>>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Json<Value>> {
    let bytes = body.map_err(|e| {
        if e.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::too_large(format!(
                "a module package is at most {} MiB",
                INSTALL_BODY_LIMIT >> 20
            ))
        } else {
            ApiError::bad_request("body", "the package couldn't be read")
        }
    })?;
    let _one = mutations.0.lock().await;
    let installed = match run_install(&st, bytes).await? {
        Ok(i) => i,
        // The package's own text (04 M2: never entry text).
        Err(ModuleError::Refused(ds)) => {
            return Err(
                ApiError::bad_request("module-refused", "the module package was refused")
                    .with("diagnostics", diagnostics_json(&ds)),
            );
        }
        Err(ModuleError::Host(e)) => return Err(host_error(&e)),
        Err(e) => return Err(ApiError::internal(&e)),
    };
    let e = &installed.entry;
    let (id, version) = (e.id.as_str(), e.version.to_string());
    let outcome = match installed.outcome {
        InstallOutcome::Installed => {
            crate::audit::record(
                st.workspace.store(),
                "module.install",
                json!({ "id": id, "version": version, "sha256": e.sha256 }),
            )
            .await;
            tracing::info!(id, version = %version, "module installed");
            st.workspace.rescan_modules().await?;
            "installed"
        }
        InstallOutcome::AlreadyInstalled => {
            // Nothing was written. The service's registry may still lack
            // a package that was already on disk: then it learns it now.
            let known = st
                .workspace
                .registry()
                .await
                .get(&e.id, &e.version)
                .is_some();
            if !known {
                st.workspace.rescan_modules().await?;
            }
            "already-installed"
        }
    };
    Ok(Json(json!({
        "id": id,
        "version": version,
        "sha256": e.sha256,
        "outcome": outcome,
        "warnings": diagnostics_json(&installed.warnings),
    })))
}

/// `POST /api/v1/modules/link` (decision H): `module link <dir>` arrives
/// in phase 26.
async fn link() -> ApiError {
    ApiError::not_implemented(
        "Linking a module build folder (`module link <dir>`)",
        "phase 26",
    )
}

fn no_such_module() -> ApiError {
    ApiError::not_found("no such module version is installed")
}

/// `DELETE /api/v1/modules/{id}/{ver}` (01 §2.5): 409 while the site lock
/// uses that version, or can't be read; 404 when it isn't installed.
async fn uninstall(
    State(st): State<Arc<AppState>>,
    Extension(mutations): Extension<Arc<Mutations>>,
    Path((id, ver)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let _one = mutations.0.lock().await;
    let Ok(id) = ModuleId::parse(&id) else {
        return Err(no_such_module());
    };
    let entry = st
        .workspace
        .registry()
        .await
        .versions(&id)
        .find(|e| e.version.to_string() == ver)
        .cloned()
        .ok_or_else(no_such_module)?;
    let store = st.workspace.store();
    match site_lock(store).await?.uses(&entry) {
        Some(false) => {}
        Some(true) => {
            return Err(ApiError::conflict(
                "module-in-use",
                format!(
                    "{} can't be uninstalled: the site lock ({}) uses it",
                    entry.label(),
                    engine::LOCK_PATH
                ),
            ));
        }
        None => {
            return Err(ApiError::conflict(
                "module-lock",
                format!(
                    "{} can't be uninstalled while the site lock ({}) can't be read",
                    entry.label(),
                    engine::LOCK_PATH
                ),
            ));
        }
    }
    let mut registry = st.workspace.registry().await.clone();
    // No lock row means no entry can use it (DEC-22: the chain uses
    // exactly the locked versions), so there are no `users` to pass.
    match registry
        .uninstall(store, &entry.id, &entry.version, &[])
        .await
    {
        Ok(true) => {}
        Ok(false) => return Err(no_such_module()),
        Err(ModuleError::Refused(ds)) => {
            return Err(
                ApiError::conflict("module-in-use", "this module can't be uninstalled")
                    .with("diagnostics", diagnostics_json(&ds)),
            );
        }
        Err(ModuleError::Host(e)) => return Err(host_error(&e)),
        Err(e) => return Err(ApiError::internal(&e)),
    }
    let version = entry.version.to_string();
    crate::audit::record(
        store,
        "module.delete",
        json!({ "id": entry.id.as_str(), "version": version, "sha256": entry.sha256 }),
    )
    .await;
    tracing::info!(id = entry.id.as_str(), version = %version, "module uninstalled");
    st.workspace.rescan_modules().await?;
    Ok(Json(json!({ "id": entry.id.as_str(), "version": version })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Task 9: the body cap admits every package the host's caps admit.
    #[test]
    fn m2_install_body_limit_covers_the_package_caps() {
        let limit = INSTALL_BODY_LIMIT as u64;
        assert!(limit > PACKAGE_MAX_TOTAL_BYTES);
        let headers = module_host::limits::PACKAGE_MAX_FILES as u64
            * (2 * (model::path::MAX_PATH_BYTES as u64 + 1) + 100);
        assert!(limit - PACKAGE_MAX_TOTAL_BYTES > headers);
    }
}
