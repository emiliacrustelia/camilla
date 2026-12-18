//! The test-only preview dev page (phase 15 task 10, decision G), built
//! only with the `dev-pages` feature, which no release build has.
//!
//! `camilla`'s build script embeds the Vite output of
//! `ui/preview-worker/dev/` (`<target>/ui/preview-worker/dev/`) when the
//! feature is on, and the service serves it at `/ui/dev/preview/`. The
//! files are a fixed table in the binary: nothing is read from disk at
//! runtime. They are UI documents, so [`crate::guard`] gives them the UI
//! CSP and checks like any other `/ui/` path: the page reaches the API
//! with the session in its tab, as the editor will.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::error::ApiError;
use crate::state::AppState;

/// Where the dev page is served.
pub const DEV_PREVIEW_PATH: &str = "/ui/dev/preview/";

/// The embedded files, by path under the dev page's folder.
#[derive(Debug, Clone, Default)]
pub struct DevPages(Arc<BTreeMap<String, Bytes>>);

impl DevPages {
    /// The table `camilla`'s build script generates.
    pub fn from_static(files: &'static [(&'static str, &'static [u8])]) -> Self {
        Self(Arc::new(
            files
                .iter()
                .map(|(name, bytes)| ((*name).to_owned(), Bytes::from_static(bytes)))
                .collect(),
        ))
    }

    fn get(&self, path: &str) -> Option<Bytes> {
        self.0.get(path).cloned()
    }
}

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/ui/dev/preview/", get(index))
        .route("/ui/dev/preview/{*path}", get(file))
}

fn mime(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, e)| e) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        _ => "application/octet-stream",
    }
}

fn serve(st: &AppState, path: &str) -> Result<Response, ApiError> {
    let Some(body) = st.dev_pages.get(path) else {
        return Err(ApiError::not_found("no such file"));
    };
    Ok((
        [(CONTENT_TYPE, mime(path)), (CACHE_CONTROL, "no-store")],
        body,
    )
        .into_response())
}

async fn index(State(st): State<Arc<AppState>>) -> Result<Response, ApiError> {
    serve(&st, "index.html")
}

async fn file(
    State(st): State<Arc<AppState>>,
    Path(path): Path<String>,
) -> Result<Response, ApiError> {
    serve(&st, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_embedded_files() {
        let pages = DevPages::from_static(&[("index.html", b"<!DOCTYPE html>")]);
        assert!(pages.get("index.html").is_some());
        for missing in ["", "../index.html", "index.htm", "/index.html"] {
            assert!(pages.get(missing).is_none(), "{missing}");
        }
        assert_eq!(
            mime("assets/main-1a2b.js"),
            "text/javascript; charset=utf-8"
        );
    }
}
