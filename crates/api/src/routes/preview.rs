//! Preview delivery (01 §6.2, §7.1; DEC-10, DEC-14 D6; phase 14 plan
//! decision I):
//!
//! - `GET /preview/bundle`: what the preview worker loads, under the
//!   session's capability prefix. Today render-core's wasm; phase 15 adds
//!   the jco glue and the modules' files to the lists left empty here.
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

use crate::error::{ApiError, ApiResult};
use crate::guard::{TOKEN_HEADER, session_cookies};
use crate::routes::cap;
use crate::state::AppState;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/preview/bundle", get(bundle))
        .route("/preview/snapshot", get(snapshot))
}

/// `GET /api/v1/preview/bundle` (01 §6.2, §7.1 step 1):
///
/// ```json
/// { "prefix": "/p/<cap>/", "rev": "<rev>",
///   "render-core": { "wasm": "/p/<cap>/rc/<sha256>.wasm", "glue": [] },
///   "modules": [] }
/// ```
///
/// `glue` and `modules` stay empty until phase 15 transpiles components
/// with jco. The capability is the requesting session's own (04 M4).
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
    Ok(Json(json!({
        "prefix": cap::prefix(cap),
        "rev": st.changes.rev(),
        "render-core": {
            "wasm": cap::render_core_url(cap, &sha256),
            "glue": [],
        },
        "modules": [],
    })))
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
