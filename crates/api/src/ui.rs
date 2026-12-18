//! The embedded UI (01 §1.3; phase 14 task 7): a placeholder `index.html`
//! until phase 16, the static boot page and its script. Files are embedded
//! in every build (rust-embed `debug-embed`), never read from disk.
//!
//! Caching: the entry documents (`/`, `/boot`) are never cached; an asset
//! whose name carries a content hash (`name.<8+ hex>.ext`, as phase 16's
//! bundler names them) is `immutable`; any other asset is revalidated.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

use crate::error::ApiError;

#[derive(RustEmbed)]
#[folder = "ui/"]
struct Assets;

/// The MIME type for a UI file's extension.
fn mime(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, e)| e) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// Whether a file name carries a content hash: `<stem>.<8+ hex>.<ext>`.
fn is_hashed(name: &str) -> bool {
    let mut parts = name.rsplit('.');
    let (_ext, hash) = (parts.next(), parts.next());
    parts.next().is_some()
        && hash.is_some_and(|h| h.len() >= 8 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn file(name: &str, cache: &'static str) -> Result<Response, ApiError> {
    let f = Assets::get(name).ok_or_else(|| ApiError::not_found("no such file"))?;
    Ok((
        [(CONTENT_TYPE, mime(name)), (CACHE_CONTROL, cache)],
        f.data.into_owned(),
    )
        .into_response())
}

/// `GET /`: the UI's entry document.
pub async fn index() -> Result<Response, ApiError> {
    file("index.html", "no-store")
}

/// `GET /boot`: the static boot page (01 §6.4). It carries no token: the
/// token is in the fragment, which only `boot.js` reads.
pub async fn boot_page() -> Result<Response, ApiError> {
    file("boot.html", "no-store")
}

/// `GET /ui/worker/preview.js`: the preview worker (01 §7.3). Its CSP,
/// the only one that may compile wasm, comes from [`crate::guard`]
/// (`Class::Worker`). Revalidated, like any unhashed asset.
pub async fn worker(
    axum::extract::State(st): axum::extract::State<std::sync::Arc<crate::state::AppState>>,
) -> Result<Response, ApiError> {
    if st.scripts.worker.is_empty() {
        return Err(ApiError::not_found("no such file"));
    }
    Ok((
        [
            (CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (CACHE_CONTROL, "no-cache"),
        ],
        st.scripts.worker.clone(),
    )
        .into_response())
}

/// `GET /ui/{*path}`: a UI asset. The entry documents aren't served here.
pub async fn asset(
    axum::extract::Path(path): axum::extract::Path<String>,
) -> Result<Response, ApiError> {
    if path.ends_with(".html") || path.contains("..") || path.contains('\\') {
        return Err(ApiError::not_found("no such file"));
    }
    let cache = if is_hashed(&path) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    file(&path, cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashed_names() {
        assert!(is_hashed("index.3f2a9c1d.js"));
        assert!(is_hashed("a/b.0123456789abcdef.css"));
        assert!(!is_hashed("boot.js"));
        assert!(!is_hashed("deadbeef.js"));
        assert!(!is_hashed("x.1234567.js"));
    }

    #[test]
    fn embedded_files_exist() {
        for f in ["index.html", "boot.html", "boot.js"] {
            assert!(Assets::get(f).is_some(), "{f}");
        }
    }

    /// M3: the boot page loads its script from /ui/, no inline script.
    #[test]
    fn m3_boot_page_has_no_inline_script() {
        let page = Assets::get("boot.html")
            .map(|f| f.data.into_owned())
            .unwrap_or_default();
        let page = String::from_utf8(page).unwrap_or_default();
        assert_eq!(page.matches("<script").count(), 1);
        assert!(page.contains("<script src=\"/ui/boot.js\""));
    }
}
