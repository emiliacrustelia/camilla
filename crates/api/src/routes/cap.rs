//! The preview capability route, `/p/{cap}/…` (04 M4, T3.1, T3.2; 01 §6.2,
//! §6.4, §7.4; phase 14 task 10).
//!
//! It serves immutable resources only, to whoever holds a live session's
//! capability: the sandboxed, opaque-origin preview frame sends no cookie
//! and counts as cross-site, so the capability in the path is the only
//! credential. Today that is
//!
//! - render-core's wasm, `/p/{cap}/rc/<sha256>.wasm`, only under the hash
//!   of the bytes the binary embeds;
//! - jco glue, `/p/{cap}/g/<component-sha256>/<file>` (phase 15 decision
//!   D): only for a component whose glue the bundle made
//!   ([`crate::code`]), and only a file name it produced: the glue as
//!   `text/javascript`, core wasm as `application/wasm`;
//! - a package's library files and media assets,
//!   `/p/{cap}/m/<package-sha256>/<path>`: only for a package the bundle
//!   named, and only [`crate::code::servable`] files, never `module.toml`,
//!   the renderer, editor files or check probes;
//! - workspace media by content hash, `/p/{cap}/media/<sha256>` (DEC-14
//!   D6): only files on the media allowlist ([`engine::media::mime`]),
//!   served with that type.
//!
//! - the preview frame's bootstrap, `/p/{cap}/frame.html` with
//!   [`frame_csp`] and its script `/p/{cap}/frame.js` (01 §7.4; phase 15).
//!
//! It never serves sources, entries (`.md`), system files (`_source/_…`,
//! which holds `_source/_site/`; the media in a draft's folder,
//! `_source/_drafts/<id>/`, are served: DEC-35) or API data. The pre-flight build pages
//! come in phase 24, with [`frame_csp`] too.
//!
//! An unknown or ended capability, a hash that doesn't match, and a path
//! that doesn't exist are all the same 404, so a response confirms
//! nothing. Successes are `Cache-Control: public, max-age=31536000,
//! immutable` with the exact `Content-Type`; [`crate::guard`] adds M4's
//! headers to every response here (`CSP: sandbox`, `nosniff`,
//! `no-referrer`, `Access-Control-Allow-Origin: *` without credentials),
//! errors included, and refuses every method but GET and HEAD.
//!
//! Nothing here logs the capability, the request path or file contents.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use model::EntryId;
use model::lock::is_sha256_hex;
use store::{Key, Store};

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// `Cache-Control` of every resource served here: they are addressed by
/// content hash, so they never change (01 §7.4).
pub const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// A miss rescans the workspace's media only if the change feed moved
/// since the last scan, or after this long: a scan hashes every file, up to
/// the 1 GB site cap, so a preview asking again and again for a missing
/// hash mustn't keep the CPU busy (04 M9 spirit, SEC5 bugs).
const RESCAN_FLOOR: Duration = Duration::from_secs(10);

/// The capability prefix, `/p/<cap>/` (01 §6.2).
pub fn prefix(cap: &str) -> String {
    format!("/p/{cap}/")
}

/// The URL of render-core's wasm under the capability prefix.
pub fn render_core_url(cap: &str, sha256: &str) -> String {
    format!("/p/{cap}/rc/{sha256}.wasm")
}

/// The URL of a glue file of the component with this sha256.
pub fn glue_url(cap: &str, component_sha256: &str, file: &str) -> String {
    format!("/p/{cap}/g/{component_sha256}/{file}")
}

/// The URL of a file in the package with this sha256.
pub fn package_url(cap: &str, package_sha256: &str, path: &str) -> String {
    format!("/p/{cap}/m/{package_sha256}/{path}")
}

/// The CSP of `frame.html` and of pre-flight build pages (04 M4; 01 §6.4,
/// §7.4, §7.6): scripts may run, in the sandbox's opaque origin, and every
/// source is limited to the capability prefix, `blob:` (media not uploaded
/// yet) and `data:`. Scripts come from the prefix only. KaTeX's inline
/// styles need `style-src-attr 'unsafe-inline'`, as on the site (M7).
/// The page's `<base>` must be under the prefix, forms go nowhere, and
/// only the editor may frame it. `origin` is the editor's,
/// `http://127.0.0.1:<port>`.
pub fn frame_csp(origin: &str, cap: &str) -> String {
    let p = format!("{origin}{}", prefix(cap));
    format!(
        "sandbox allow-scripts; default-src 'none'; script-src {p}; \
         style-src {p} blob: data:; style-src-attr 'unsafe-inline'; img-src {p} blob: data:; \
         media-src {p} blob:; font-src {p} data:; connect-src {p}; base-uri {p}; \
         form-action 'none'; frame-ancestors {origin}"
    )
}

/// The frame's bootstrap page (01 §7.4): no content of its own, only its
/// script, which runs after parsing and sets up the channel. Everything
/// else arrives over the channel.
const FRAME_HTML: &str = "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\
                          <script src=\"frame.js\" defer></script></head><body></body></html>\n";

/// The lowercase hex sha256 of render-core's wasm, hashed once off the
/// async threads (a few MiB) and then remembered.
pub(crate) async fn render_core_sha256(st: &AppState) -> ApiResult<String> {
    st.code.render_core_sha256(&st.render_core).await
}

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/p/{cap}/rc/{file}", get(render_core))
        .route("/p/{cap}/g/{sha256}/{file}", get(glue))
        .route("/p/{cap}/m/{sha256}/{*path}", get(package_file))
        .route("/p/{cap}/media/{hash}", get(media))
        .route("/p/{cap}/frame.html", get(frame_html))
        .route("/p/{cap}/frame.js", get(frame_js))
        .route("/p/{cap}/{*rest}", get(|| async { not_found() }))
        .layer(Extension(Arc::new(MediaIndex::default())))
}

/// The one answer for everything that isn't served (see the module docs).
fn not_found() -> ApiError {
    ApiError::not_found("no such resource")
}

fn immutable(mime: &'static str, body: Bytes) -> Response {
    ([(CONTENT_TYPE, mime), (CACHE_CONTROL, IMMUTABLE)], body).into_response()
}

/// `GET /p/{cap}/frame.html` (01 §7.4; 04 M4): the bootstrap, with
/// [`frame_csp`], which [`crate::guard`] keeps (it starts with `sandbox
/// allow-scripts`, nothing more). Opened top-level it is still sandboxed,
/// so its origin is opaque and it can't call the API (T3.2).
async fn frame_html(
    State(st): State<Arc<AppState>>,
    path: Result<Path<String>, PathRejection>,
) -> ApiResult<Response> {
    let Ok(Path(cap)) = path else {
        return Err(not_found());
    };
    if !st.sessions.cap_is_valid(&cap) || st.scripts.frame.is_empty() {
        return Err(not_found());
    }
    Ok((
        [
            (CONTENT_TYPE, "text/html; charset=utf-8"),
            (CACHE_CONTROL, IMMUTABLE),
            (
                CONTENT_SECURITY_POLICY,
                frame_csp(&st.origin, &cap).as_str(),
            ),
        ],
        FRAME_HTML,
    )
        .into_response())
}

/// `GET /p/{cap}/frame.js`: the frame's script, built from
/// `ui/preview-worker/src/frame.ts`.
async fn frame_js(
    State(st): State<Arc<AppState>>,
    path: Result<Path<String>, PathRejection>,
) -> ApiResult<Response> {
    let Ok(Path(cap)) = path else {
        return Err(not_found());
    };
    if !st.sessions.cap_is_valid(&cap) || st.scripts.frame.is_empty() {
        return Err(not_found());
    }
    Ok(immutable(
        "text/javascript; charset=utf-8",
        st.scripts.frame.clone(),
    ))
}

/// `GET /p/{cap}/rc/<sha256>.wasm`.
async fn render_core(
    State(st): State<Arc<AppState>>,
    path: Result<Path<(String, String)>, PathRejection>,
) -> ApiResult<Response> {
    let Ok(Path((cap, file))) = path else {
        return Err(not_found());
    };
    if !st.sessions.cap_is_valid(&cap) {
        return Err(not_found());
    }
    let Some(hash) = file.strip_suffix(".wasm").filter(|h| is_sha256_hex(h)) else {
        return Err(not_found());
    };
    if hash != render_core_sha256(&st).await? {
        return Err(not_found());
    }
    let body = Bytes::from_owner(Arc::clone(&st.render_core));
    Ok(immutable("application/wasm", body))
}

/// `GET /p/{cap}/g/<component-sha256>/<file>`: a file of a glue the
/// bundle made (phase 15 decision D).
async fn glue(
    State(st): State<Arc<AppState>>,
    path: Result<Path<(String, String, String)>, PathRejection>,
) -> ApiResult<Response> {
    let Ok(Path((cap, sha256, file))) = path else {
        return Err(not_found());
    };
    if !st.sessions.cap_is_valid(&cap) || !is_sha256_hex(&sha256) {
        return Err(not_found());
    }
    match st.code.glue_file(&sha256, &file) {
        Some((mime, body)) => Ok(immutable(mime, body)),
        None => Err(not_found()),
    }
}

/// `GET /p/{cap}/m/<package-sha256>/<path>`: a library file or media asset
/// of a package the bundle named ([`crate::code::servable`]).
async fn package_file(
    State(st): State<Arc<AppState>>,
    path: Result<Path<(String, String, String)>, PathRejection>,
) -> ApiResult<Response> {
    let Ok(Path((cap, sha256, file))) = path else {
        return Err(not_found());
    };
    if !st.sessions.cap_is_valid(&cap) || !is_sha256_hex(&sha256) {
        return Err(not_found());
    }
    match st.code.package_file(&sha256, &file) {
        Some((mime, body)) => Ok(immutable(mime, body)),
        None => Err(not_found()),
    }
}

/// `GET /p/{cap}/media/<sha256>` (DEC-14 D6).
async fn media(
    State(st): State<Arc<AppState>>,
    Extension(index): Extension<Arc<MediaIndex>>,
    path: Result<Path<(String, String)>, PathRejection>,
) -> ApiResult<Response> {
    let Ok(Path((cap, hash))) = path else {
        return Err(not_found());
    };
    if !st.sessions.cap_is_valid(&cap) || !is_sha256_hex(&hash) {
        return Err(not_found());
    }
    match index
        .find(st.workspace.store(), &hash, &st.changes.rev())
        .await
    {
        Ok(Some((mime, body))) => Ok(immutable(mime, body)),
        Ok(None) => Err(not_found()),
        Err(e) => Err(ApiError::internal(&e)),
    }
}

/// The MIME type of a workspace file that may be served as media, or
/// `None`: it must be under `_source/`, outside the reserved `_`-prefixed
/// system paths (01 §2.2, `_source/_site/` among them), not an entry, and
/// on the media allowlist (plan-13 C). The files in a draft's folder,
/// `_source/_drafts/<id>/`, are shown in the draft's preview (DEC-35).
fn servable(path: &str) -> Option<&'static str> {
    let rest = path.strip_prefix("_source/")?;
    let in_draft = rest
        .strip_prefix(model::entry::DRAFTS_DIR)
        .and_then(|r| r.strip_prefix('/'))
        .and_then(|r| r.split_once('/'))
        .is_some_and(|(id, file)| EntryId::parse(id).is_ok() && !file.starts_with('_'));
    if (rest.starts_with('_') && !in_draft) || engine::is_entry_file(path) {
        return None;
    }
    engine::media::mime(path)
}

/// Workspace media by content hash. The store's ETag is the sha256 hex
/// of a file's bytes, but a listing has no ETags, so the index hashes the
/// servable files once, and again on a miss when the change feed's rev
/// moved since (an upload or an outside edit) or [`RESCAN_FLOOR`] passed,
/// one rebuild at a time. A hit is read again and served only if its bytes
/// still have the hash.
#[derive(Debug, Default)]
pub(crate) struct MediaIndex {
    inner: tokio::sync::Mutex<IndexState>,
}

#[derive(Debug, Default)]
struct IndexState {
    /// Bumped by every rebuild, so requests that missed together rebuild
    /// once.
    generation: u64,
    /// sha256 hex → repository path.
    by_hash: HashMap<String, String>,
    /// The feed's rev at the last scan, and when it ran.
    scanned: Option<(String, Instant)>,
}

impl MediaIndex {
    async fn find(
        &self,
        store: &dyn Store,
        hash: &str,
        rev: &str,
    ) -> store::Result<Option<(&'static str, Bytes)>> {
        let (generation, known) = {
            let state = self.inner.lock().await;
            (state.generation, state.by_hash.get(hash).cloned())
        };
        // A known path that no longer reads, or no longer has the hash, is
        // a miss: the file changed, moved or was replaced.
        if let Some(path) = known
            && let Ok(Some(found)) = read(store, &path, hash).await
        {
            return Ok(Some(found));
        }
        let path = {
            let mut state = self.inner.lock().await;
            let stale = state
                .scanned
                .as_ref()
                .is_none_or(|(at_rev, at)| at_rev != rev || at.elapsed() >= RESCAN_FLOOR);
            if state.generation == generation && stale {
                state.by_hash = scan(store).await?;
                state.generation += 1;
                state.scanned = Some((rev.to_owned(), Instant::now()));
            }
            state.by_hash.get(hash).cloned()
        };
        match path {
            // Refused (now a link) or gone since the scan: the same 404.
            Some(path) => Ok(read(store, &path, hash).await.ok().flatten()),
            None => Ok(None),
        }
    }
}

fn workspace_key(path: &str) -> Option<Key> {
    Key::parse(&format!("workspace/{path}")).ok()
}

/// Hashes every servable file under `_source/`. A file that can't be read
/// now (removed, refused) is left out.
async fn scan(store: &dyn Store) -> store::Result<HashMap<String, String>> {
    let mut by_hash = HashMap::new();
    let Some(root) = workspace_key(engine::SOURCE_DIR) else {
        return Ok(by_hash);
    };
    for meta in store.list(&root).await? {
        let Some(path) = meta.key.as_str().strip_prefix("workspace/") else {
            continue;
        };
        // GitHub refuses such a file, so it is never published (02 §2.6);
        // reading it whole could exhaust memory.
        if servable(path).is_none() || meta.size >= engine::media::REFUSE_BYTES {
            continue;
        }
        if let Ok(Some(m)) = store.head(&meta.key).await
            && let Some(etag) = m.etag
        {
            by_hash.insert(etag.as_str().to_owned(), path.to_owned());
        }
    }
    Ok(by_hash)
}

/// The file at `path`, if it is still servable and its bytes have `hash`.
async fn read(
    store: &dyn Store,
    path: &str,
    hash: &str,
) -> store::Result<Option<(&'static str, Bytes)>> {
    let (Some(mime), Some(key)) = (servable(path), workspace_key(path)) else {
        return Ok(None);
    };
    let Some(obj) = store.get(&key).await? else {
        return Ok(None);
    };
    let same = obj.meta.etag.as_ref().is_some_and(|e| e.as_str() == hash);
    Ok(same.then_some((mime, obj.body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 04 M4: the frame's CSP, exactly.
    #[test]
    fn m4_frame_csp() {
        let cap = "ab".repeat(32);
        let p = format!("http://127.0.0.1:9/p/{cap}/");
        assert_eq!(
            frame_csp("http://127.0.0.1:9", &cap),
            format!(
                "sandbox allow-scripts; default-src 'none'; script-src {p}; \
                 style-src {p} blob: data:; style-src-attr 'unsafe-inline'; \
                 img-src {p} blob: data:; media-src {p} blob:; font-src {p} data:; \
                 connect-src {p}; base-uri {p}; form-action 'none'; \
                 frame-ancestors http://127.0.0.1:9"
            )
        );
        let csp = frame_csp("http://127.0.0.1:9", &cap);
        assert!(csp.starts_with("sandbox allow-scripts;"));
        for bad in ["'self'", "'unsafe-eval'", "*", "allow-same-origin", "/api"] {
            assert!(!csp.contains(bad), "{bad}");
        }
        // Inline style attributes only (KaTeX, as on the site, 04 M7);
        // scripts from the prefix alone, never inline or blob:.
        assert_eq!(csp.matches("'unsafe-inline'").count(), 1);
        assert!(csp.contains("style-src-attr 'unsafe-inline';"));
        assert!(csp.contains(&format!("script-src {p};")));
    }

    /// 04 M4: only media outside the system paths, never sources.
    #[test]
    fn m4_only_media_is_servable() {
        assert_eq!(servable("_source/blog/a.png"), Some("image/png"));
        assert_eq!(servable("_source/A.SVG"), Some("image/svg+xml"));
        assert_eq!(servable("_source/_drafts/d1/a.png"), Some("image/png"));
        assert_eq!(servable("_source/_drafts/d1/img/a.png"), Some("image/png"));
        // As below a post's folder, only the first name counts.
        assert_eq!(servable("_source/_drafts/d1/img/_x.png"), Some("image/png"));
        for path in [
            "_source/blog/a.md",
            "_source/_site/logo.png",
            "_source/_site/config.toml",
            "_source/_hidden.png",
            "_source/_drafts/a.png",
            "_source/_drafts/d1/entry.md",
            "_source/_drafts/d1/notes.md",
            "_source/_drafts/d1/_hidden.png",
            "_source/_drafts/D1/a.png",
            "_source/_Drafts/d1/a.png",
            "_source/blog/data.json",
            "_source/blog/x.html",
            "_source/blog/x.js",
            "workspace/_source/a.png",
            "site/a.png",
            "a.png",
        ] {
            assert_eq!(servable(path), None, "{path}");
        }
    }

    #[test]
    fn urls_are_under_the_prefix() {
        assert_eq!(prefix("c"), "/p/c/");
        assert_eq!(render_core_url("c", "h"), "/p/c/rc/h.wasm");
        assert_eq!(glue_url("c", "h", "component.js"), "/p/c/g/h/component.js");
        assert_eq!(package_url("c", "h", "lib/a.js"), "/p/c/m/h/lib/a.js");
    }
}
