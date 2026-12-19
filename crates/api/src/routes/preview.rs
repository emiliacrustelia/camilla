//! Preview delivery (01 §6.2, §7.1; DEC-10, DEC-14 D6; phase 14 plan
//! decision I):
//!
//! - `GET /preview/bundle`: what the preview worker loads, under the
//!   session's capability prefix: render-core's wasm and jco glue, and
//!   every locked module's glue, chain, imports, budget and libraries
//!   (phase 15; the glue is made in memory, [`crate::code`]).
//! - `GET /preview/snapshot`: the Editor-profile snapshot (drafts
//!   included) with the feed's `rev` taken with it, gzip-compressed. Media
//!   appear as metadata only, never as bytes (D6): the frame loads them
//!   from `/p/{cap}/media/<sha256>`.

use std::io::Write;
use std::sync::Arc;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::header::{CONTENT_ENCODING, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use flate2::Compression;
use flate2::write::GzEncoder;
use secrecy::ExposeSecret;
use serde_json::{Value, json};

use module_host::install::{WIT_PACKAGE, capability_name};
use module_host::transpile::Glue;

use crate::code::Renderer;
use crate::error::{ApiError, ApiResult};
use crate::guard::{TOKEN_HEADER, session_cookies};
use crate::routes::cap;
use crate::state::AppState;
use crate::workspace::PreviewModule;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/preview/bundle", get(bundle))
        .route("/preview/snapshot", get(snapshot))
}

/// `GET /api/v1/preview/bundle` (01 §6.2, §7.1 step 1):
///
/// ```json
/// { "prefix": "/p/<cap>/", "rev": "<rev>",
///   "render-core": {
///     "wasm": "/p/<cap>/rc/<sha256>.wasm",
///     "glue": { "js": "/p/<cap>/g/<component-sha256>/component.js",
///               "core": { "component.core.wasm":
///                         "/p/<cap>/g/<component-sha256>/component.core.wasm" } } },
///   "modules": [ { "id": "…", "version": "…", "sha256": "<package sha256>",
///                  "parent": { "id": "…", "version": "…" } | null,
///                  "imports": ["site:module/content", …],
///                  "deadline-ms": 2000,
///                  "glue": { "js": …, "core": { … } } | null,
///                  "libraries": [ { "key": "lib:<owner>/<file>",
///                                   "url": "/p/<cap>/m/<package-sha256>/<file>" } ],
///                  "editor": null } ],
///   "runtime": [], "katex": null }
/// ```
///
/// - `modules`: every module the workspace's lock resolves, in id order
///   ([`PreviewModule`]). `sha256` is the package's, the lock's value.
///   `imports` are the manifest's `capabilities.imports`, spelled as the
///   glue's import object keys them. `deadline-ms` is the effective
///   manifest's (default 2000, at most 10000; 01 §4.3). `glue` is `null`
///   for a module without its own renderer: the nearest ancestor's runs
///   (01 §2.4). `libraries` are the effective manifest's files, ancestors
///   first, each served from its owner's package.
/// - `editor` stays `null` until module editors arrive (phase 17);
///   `runtime` and `katex` stay empty until the page runtime and KaTeX
///   are served (phase 18).
///
/// The capability is the requesting session's own (04 M4). A renderer jco
/// refuses (install refuses those, so only a package installed before
/// phase 15 could) fails the request rather than leave a module without
/// code.
async fn bundle(State(st): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    // The guard admitted this request with both credentials; this finds
    // the same session again for its capability.
    let header = headers
        .get(TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let cap = st
        .sessions
        .check(&session_cookies(&headers), header)
        .ok_or_else(ApiError::unauthorized)?;
    let cap = cap.expose_secret();
    let sha256 = cap::render_core_sha256(&st).await?;
    let rc_glue = st
        .code
        .glue(&sha256, Arc::clone(&st.render_core))
        .await?
        .map_err(|e| ApiError::internal(&format!("render-core's glue: {e}")))?;
    // The rev and the modules from one view (every change pushes its
    // event while holding the view's lock).
    let (rev, locked) = {
        let view = st.workspace.view().await;
        (st.changes.rev(), view.modules.clone())
    };
    let mut modules = Vec::with_capacity(locked.len());
    for m in locked.values() {
        modules.push(module_json(&st, cap, m).await?);
    }
    Ok(Json(json!({
        "prefix": cap::prefix(cap),
        "rev": rev,
        "render-core": {
            "wasm": cap::render_core_url(cap, &sha256),
            "glue": glue_json(cap, &rc_glue),
        },
        "modules": modules,
        // Phase 18 serves the page runtime and the pinned KaTeX.
        "runtime": [],
        "katex": null,
    })))
}

/// `{ "js": url, "core": { name: url } }` for a glue.
fn glue_json(cap: &str, glue: &Glue) -> Value {
    let core: serde_json::Map<String, Value> = glue
        .core
        .keys()
        .map(|name| {
            (
                name.clone(),
                json!(cap::glue_url(cap, &glue.component_sha256, name)),
            )
        })
        .collect();
    json!({
        "js": cap::glue_url(cap, &glue.component_sha256, &glue.js.name),
        "core": core,
    })
}

/// One `modules` item; makes the module's glue if it has a renderer, and
/// lets `/p/{cap}/m/` serve its package's files and its libraries' owners'.
async fn module_json(st: &AppState, cap: &str, m: &PreviewModule) -> ApiResult<Value> {
    let manifest = m.package.manifest();
    let id = &manifest.module.id;
    st.code.remember(&m.package);
    let glue = match &manifest.renderer {
        Some(r) => {
            let glue = st
                .code
                .glue(&r.sha256, Renderer(Arc::clone(&m.package)))
                .await?
                .map_err(|e| ApiError::internal(&format!("{id}'s glue: {e}")))?;
            glue_json(cap, &glue)
        }
        None => Value::Null,
    };
    let mut libraries = Vec::new();
    for f in &m.libraries {
        // Only what `/p/{cap}/m/` serves, so every URL resolves.
        if crate::code::servable(&f.package, &f.path).is_some() {
            st.code.remember(&f.package);
            libraries.push(json!({
                "key": f.key,
                "url": cap::package_url(cap, f.package.sha256(), &f.path),
            }));
        }
    }
    let imports: Vec<String> = manifest
        .capabilities
        .imports
        .iter()
        .map(|c| format!("{WIT_PACKAGE}/{}", capability_name(*c)))
        .collect();
    Ok(json!({
        "id": id.as_str(),
        "version": manifest.module.version.to_string(),
        "sha256": m.package.sha256(),
        "parent": m.parent.as_ref().map(|(id, v)| json!({ "id": id.as_str(), "version": v })),
        "imports": imports,
        "deadline-ms": m.deadline_ms,
        "glue": glue,
        "libraries": libraries,
        // Module editors come in phase 17.
        "editor": null,
    }))
}

/// `GET /api/v1/preview/snapshot` (01 §6.2, §7.1 step 3): `{rev,
/// snapshot}` as gzip-compressed JSON. The client long-polls the change
/// feed from that `rev`.
async fn snapshot(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let (rev, snapshot) = st.workspace.snapshot().await;
    let body = json!({ "rev": rev, "snapshot": snapshot });
    // A few MB for a personal site: compressed off the async threads.
    let gz = tokio::task::spawn_blocking(move || gzip_json(&body))
        .await
        .map_err(|e| ApiError::internal(&e))?
        .map_err(|e| ApiError::internal(&e))?;
    Ok((
        [
            (CONTENT_TYPE, "application/json"),
            (CONTENT_ENCODING, "gzip"),
        ],
        gz,
    )
        .into_response())
}

fn gzip_json(value: &Value) -> std::io::Result<Vec<u8>> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    serde_json::to_writer(&mut gz, value)?;
    gz.flush()?;
    gz.finish()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::io::Read;

    use super::*;

    #[test]
    fn i_gzip_json_round_trips() {
        let v = json!({ "rev": "e-1", "snapshot": { "profile": "editor" } });
        let gz = gzip_json(&v).unwrap();
        let mut out = String::new();
        flate2::read::GzDecoder::new(gz.as_slice())
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), v);
    }
}
