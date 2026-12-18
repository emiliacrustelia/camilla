//! The service's own endpoints: the boot exchange, status, the change feed,
//! logout, and the stubs of later phases (01 §6.1, §6.3, §6.4; phase 14
//! tasks 3, 5, 11).

use std::sync::Arc;
use std::time::Duration;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Query, State};
use axum::http::header::SET_COOKIE;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use secrecy::ExposeSecret;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{ApiError, ApiResult};
use crate::guard::SESSION_COOKIE;
use crate::state::AppState;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    let stub = |what: &'static str, phase: &'static str| {
        move || async move { ApiError::not_implemented(what, phase) }
    };
    Router::new()
        .route("/boot", post(boot))
        .route("/status", get(status))
        .route("/changes", get(changes))
        .route("/auth/logout", post(logout))
        .route("/publish", post(stub("Save", "phase 24")))
        .route("/publish/{job}/{action}", post(stub("Save", "phase 24")))
        .route("/discarded", get(stub("Discarded saves", "phase 24")))
        .route(
            "/discarded/{job}/restore",
            post(stub("Discarded saves", "phase 24")),
        )
        .route(
            "/setup/{*step}",
            get(stub("Setup", "phase 23")).post(stub("Setup", "phase 23")),
        )
        .route("/oauth/callback", get(stub("Sign-in", "phase 23")))
        .route(
            "/github/permissions",
            get(stub("GitHub permissions", "phase 23")),
        )
        .route(
            "/references/import",
            post(stub("Reference import", "phase 20")),
        )
        .route("/captures", post(stub("Captures", "iteration 2")))
        .route("/excerpts/{action}", post(stub("Excerpts", "iteration 2")))
}

#[derive(Debug, Deserialize)]
struct BootBody {
    token: String,
}

/// `POST /api/v1/boot` (01 §6.4): swaps a boot token for the `sid` cookie
/// and the header token, the only response that carries it (M3).
async fn boot(
    State(st): State<Arc<AppState>>,
    body: Result<Json<BootBody>, JsonRejection>,
) -> ApiResult<Response> {
    // The API's own 400 `json`, never the parser's text about the body.
    let body = super::entries::json_body(body)?;
    let redeemed = st
        .sessions
        .redeem(&body.token)
        .map_err(|e| ApiError::internal(&e))?;
    let Some((session, file)) = redeemed else {
        return Err(ApiError::new(
            axum::http::StatusCode::UNAUTHORIZED,
            "boot",
            "this link has expired or was already used; run `camilla open` again",
        ));
    };
    if let Some(f) = file {
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(f)).await;
    }
    let cookie = format!(
        "{SESSION_COOKIE}={}; HttpOnly; SameSite=Strict; Path=/",
        session.sid.expose_secret()
    );
    tracing::info!("session started");
    Ok((
        [(SET_COOKIE, cookie)],
        Json(json!({ "token": session.header.expose_secret() })),
    )
        .into_response())
}

/// `GET /api/v1/status` (01 §6.1): the service, workspace and auth state.
async fn status(State(st): State<Arc<AppState>>) -> Json<Value> {
    let view = st.workspace.view().await;
    let errors = serde_json::to_value(&view.load_errors).unwrap_or_else(|_| json!([]));
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "rev": st.changes.rev(),
        "workspace": {
            "entries": view.entries.len(),
            "files": view.files.len(),
            "errors": errors,
        },
        // GitHub sign-in arrives in phase 23; publishing in phase 24.
        "auth": { "github": "not-connected" },
        "job": null,
    }))
}

#[derive(Debug, Deserialize)]
struct ChangesQuery {
    since: Option<String>,
    wait: Option<u64>,
}

/// `GET /api/v1/changes?since=&wait=` (01 §6.3).
async fn changes(State(st): State<Arc<AppState>>, Query(q): Query<ChangesQuery>) -> Json<Value> {
    let wait = Duration::from_secs(q.wait.unwrap_or(0));
    Json(st.changes.wait(q.since.as_deref(), wait).await.to_json())
}

/// `POST /api/v1/auth/logout` (01 §6.1): ends every session. Revoking the
/// GitHub token and deleting it from the keychain arrive with sign-in in
/// phase 23.
async fn logout(State(st): State<Arc<AppState>>) -> Response {
    st.sessions.end_all();
    crate::audit::record(st.workspace.store(), "logout", json!({})).await;
    st.changes.push(json!({ "type": "auth" }));
    tracing::info!("logged out; sessions ended");
    (
        [(
            SET_COOKIE,
            format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"),
        )],
        Json(json!({})),
    )
        .into_response()
}
