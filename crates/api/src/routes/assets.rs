//! Media uploads and "strip location and camera data" (01 §6.1; R6, R7,
//! D10, DEC-15, DEC-19; 04 M6, M8, M9, M12(b); phase 14 task 8, plan
//! decision E).
//!
//! - `POST /entries/{id}/assets?name=<file>` takes the raw bytes as
//!   `application/octet-stream` (plan E) and writes them to the entry's
//!   media folder: the folder of its `.md` file, `_source/` for a
//!   top-level entry (L5). The name is one safe path segment (04 M8), not
//!   `_`-prefixed and not `.md`, so nothing lands where drafts or `_site/`
//!   live, and its type is on the media copy allowlist. A name that equals
//!   an existing file's apart from case is 409 `exists`; an upload never
//!   replaces a file.
//! - Size (02 §2.6, R7): 100 MiB or more is 413, from `Content-Length`
//!   before the body is read when the client sends it (04 M9); the large
//!   file warnings come back as diagnostics.
//! - An SVG passes render-core's `editor.sanitize-svg` (04 M6, T8.3): the
//!   sanitized text is stored; one it can't read is 400 `svg` with its
//!   `E-SVG` diagnostics.
//! - Location, owner and camera metadata, and author credit as its own
//!   kind, come back as `findings` (D10, DEC-19), named by field, never by
//!   value. Nothing is stripped until the author asks:
//!   `POST /entries/{id}/assets/{name}/strip-metadata` calls
//!   [`engine::strip_metadata`].
//!
//! Every write calls [`crate::workspace::Workspace::refresh`] with the
//! client's change id as `origin` (01 §7.2). Logs name ids and paths.

use std::sync::Arc;

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, FromRequest, Path, Query, Request, State};
use axum::http::StatusCode;
use axum::http::header::{CONTENT_LENGTH, ETAG};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use bytes::Bytes;
use engine::media::{MediaInfo, REFUSE_BYTES};
use model::diagnostic::Origin;
use model::{Diagnostic, EntryId, SafePath, fold};
use module_host::rc::from_wit_list;
use serde::Deserialize;
use serde_json::{Value, json};
use store::{Precondition, Store};

use super::entries::{
    change_id, entry_id, find, folder, json_body, key, query, quoted, store_error,
};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::workspace::Workspace;

/// render-core's code for an SVG its `svg` profile can't read (01 §3.4).
const E_SVG: &str = "E-SVG";
/// The body limit of an upload: past it reading stops with 413, and a body
/// of exactly [`REFUSE_BYTES`] is refused by the handler's own check.
#[expect(
    clippy::cast_possible_truncation,
    reason = "100 MiB fits every usize this builds for (32 and 64 bits)"
)]
const UPLOAD_LIMIT: usize = REFUSE_BYTES as usize;
/// The body limit of the small JSON requests here.
const SMALL_JSON_LIMIT: usize = 64 << 10;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/entries/{id}/assets",
            post(upload).layer(DefaultBodyLimit::max(UPLOAD_LIMIT)),
        )
        .route(
            "/entries/{id}/assets/{name}/strip-metadata",
            post(strip).layer(DefaultBodyLimit::max(SMALL_JSON_LIMIT)),
        )
}

/// The MIME type of an upload's file name, or 400 `name` (04 M8, L5): one
/// NFC path segment with a non-empty stem and an extension on the media
/// copy allowlist, not `_`-prefixed (system files) and not `.md`
/// (entries).
fn media_name(name: &str) -> ApiResult<&'static str> {
    let bad =
        |why: &str| ApiError::bad_request("name", format!("this file name can't be used: {why}"));
    let safe = SafePath::parse(name).map_err(|e| bad(&e.to_string()))?;
    if safe.as_str() != name || name.contains('/') {
        return Err(bad("it must be one file name, not a path"));
    }
    if name.starts_with('_') {
        return Err(bad(
            "names starting with '_' are kept for the site's own files",
        ));
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    if ext.eq_ignore_ascii_case("md") {
        return Err(bad("'.md' files are entries"));
    }
    match engine::media::mime(name) {
        Some(mime) if !stem.is_empty() => Ok(mime),
        _ => Err(bad(
            "only images, audio, video and PDF files can be added (avif, gif, heic, heif, jpeg, \
             jpg, m4a, mp3, mp4, ogg, pdf, png, svg, wav, webm, webp)",
        )),
    }
}

fn too_large() -> ApiError {
    ApiError::too_large("a file of 100 MiB or more can't be published (GitHub's limit)")
}

/// The file in the folder whose path folds like `path`'s, if any (04 M8):
/// a name that differs only by case would be a second file on Linux and
/// the same one on macOS and Windows.
async fn twin(ws: &Workspace, path: &str) -> Option<String> {
    let folded = fold(path);
    let view = ws.view().await;
    view.files
        .keys()
        .chain(view.entries.keys())
        .find(|p| fold(p) == folded)
        .cloned()
}

/// The path of a new file `name` beside entry `id`, in the folder of a
/// draft without an address too (R6, L5, DEC-35); 409 `exists` when the
/// folder has one.
async fn free_name(ws: &Workspace, id: &EntryId, name: &str) -> ApiResult<String> {
    let (file, _) = find(ws, id).await?;
    let path = format!("{}/{name}", folder(&file));
    match twin(ws, &path).await {
        None => Ok(path),
        Some(other) => Err(ApiError::conflict(
            "exists",
            "this folder already has a file with this name",
        )
        .with("path", json!(other))),
    }
}

fn metadata(i: &MediaInfo) -> Value {
    json!({
        "mime": i.mime,
        "bytes": i.bytes,
        "width": i.size.map(|(w, _)| w),
        "height": i.size.map(|(_, h)| h),
    })
}

/// `[{kind, field, container}]` (D10, DEC-19): `location`, `owner`,
/// `serial`, `author-credit`, `maker-note` or `trailer`, by field, never
/// by value. Only the formats media-meta reads are scanned; one it can't
/// read gets `W-MEDIA-METADATA`, as in the build.
fn findings(f: &[engine::media_meta::Finding]) -> Value {
    Value::Array(
        f.iter()
            .map(|x| json!({ "kind": x.kind.as_str(), "field": x.field, "container": x.container }))
            .collect(),
    )
}

fn scan(bytes: &[u8], path: &str, diagnostics: &mut Vec<Diagnostic>) -> Value {
    if engine::media_meta::Format::sniff(bytes).is_none() {
        return json!([]);
    }
    match engine::media_meta::scan(bytes) {
        Ok(f) => findings(&f),
        Err(e) => {
            diagnostics.push(Diagnostic::warning(
                engine::codes::W_MEDIA_METADATA,
                format!("{path} can't be checked for photo metadata: {e}"),
            ));
            json!([])
        }
    }
}

/// The `svg` profile's text for an uploaded SVG, or 400 `svg` with
/// render-core's diagnostics (04 M6).
async fn sanitized(ws: &Workspace, bytes: &[u8]) -> ApiResult<Bytes> {
    let refused = |ds: Vec<Diagnostic>| {
        ApiError::bad_request("svg", "this SVG file can't be read").with("diagnostics", json!(ds))
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(refused(vec![Diagnostic::error(
            E_SVG,
            "the SVG file isn't UTF-8 text",
        )]));
    };
    let text = text.to_owned();
    let r = ws
        .call(move |c| c.call(|rc, s| rc.site_module_editor().call_sanitize_svg(s, &text)))
        .await?;
    match r {
        Ok(Ok(clean)) => Ok(Bytes::from(clean)),
        Ok(Err(ds)) => Err(refused(from_wit_list(ds, &Origin::RenderCore))),
        Err(t) => Err(refused(vec![*t.diagnostic])),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadQuery {
    name: String,
    change: Option<String>,
}

/// `POST /entries/{id}/assets?name=&change=` with the file's bytes (plan
/// E): 201 `{path, etag, metadata, findings, diagnostics}`, `path` being
/// the file's `_source/…` path.
async fn upload(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    q: Result<Query<UploadQuery>, QueryRejection>,
    req: Request,
) -> ApiResult<Response> {
    let id = entry_id(&id)?;
    let q = query(q)?;
    let change = change_id(q.change)?;
    let mime = media_name(&q.name)?;
    // The declared size first, so a refused file is never read (04 M9).
    let declared = req
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|n| n >= REFUSE_BYTES) {
        return Err(too_large());
    }
    let ws = &st.workspace;
    // A name that is taken now is refused before the file is read. The
    // folder is looked up again for the write, as the entry can move while
    // a large file arrives (DEC-35).
    free_name(ws, &id, &q.name).await?;
    let bytes = match Bytes::from_request(req, &()).await {
        Ok(b) => b,
        Err(e) if e.status() == StatusCode::PAYLOAD_TOO_LARGE => return Err(too_large()),
        Err(_) => {
            return Err(ApiError::bad_request(
                "body",
                "the file couldn't be read from the request",
            ));
        }
    };
    if bytes.len() as u64 >= REFUSE_BYTES {
        return Err(too_large());
    }
    let stored = if mime == "image/svg+xml" {
        sanitized(ws, &bytes).await?
    } else {
        bytes
    };
    let _stay = ws.stay().await;
    let path = free_name(ws, &id, &q.name).await?;
    let mut diagnostics = Vec::new();
    let size = stored.len() as u64;
    diagnostics.extend(engine::media::size_diagnostics(
        &path,
        size,
        mime.starts_with("image/"),
    ));
    let found = scan(&stored, &path, &mut diagnostics);
    let meta = engine::media::info(&q.name, &stored).map_or(Value::Null, |i| metadata(&i));
    let etag = match ws
        .store()
        .put(&key(&path)?, stored, Precondition::IfNoneMatch)
        .await
    {
        Ok(etag) => etag,
        Err(store::Error::PreconditionFailed { .. } | store::Error::CaseCollision { .. }) => {
            return Err(ApiError::conflict(
                "exists",
                "this folder already has a file with this name",
            ));
        }
        Err(e) => return Err(store_error(e)),
    };
    ws.refresh(std::slice::from_ref(&path), change.as_deref())
        .await?;
    tracing::info!(id = %id, path = %path, bytes = size, "medium uploaded");
    Ok((
        StatusCode::CREATED,
        [(ETAG, quoted(&etag))],
        Json(json!({
            "path": path,
            "etag": etag.as_str(),
            "metadata": meta,
            "findings": found,
            "diagnostics": diagnostics,
        })),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct StripBody {
    /// Also strip author credit (DEC-19: kept unless the author ticks it).
    #[serde(default)]
    author_credit: bool,
    change: Option<String>,
}

/// `POST /entries/{id}/assets/{name}/strip-metadata {author-credit?,
/// change?}` (D10, DEC-19, 04 M12(b)): rewrites the file losslessly
/// without location, owner and camera data (and author credit when asked),
/// and returns `{path, etag, findings}` with what is left. 404 when the
/// entry's folder has no such file; 400 `strip` with `E-MEDIA-STRIP` when
/// it can't be stripped.
async fn strip(
    State(st): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    body: Result<Json<StripBody>, JsonRejection>,
) -> ApiResult<Response> {
    let id = entry_id(&id)?;
    let b = json_body(body)?;
    let change = change_id(b.change)?;
    media_name(&name)?;
    let ws = &st.workspace;
    let _stay = ws.stay().await;
    let (file, _) = find(ws, &id).await?;
    let path = format!("{}/{name}", folder(&file));
    let k = key(&path)?;
    let missing = || ApiError::not_found("this entry's folder has no file with this name");
    ws.store()
        .head(&k)
        .await
        .map_err(store_error)?
        .ok_or_else(missing)?;
    let opts = engine::media_meta::StripOptions {
        author_credit: b.author_credit,
    };
    let left = engine::strip_metadata(ws.store(), &path, opts)
        .await
        .map_err(|d| {
            ApiError::bad_request("strip", "photo details can't be stripped from this file")
                .with("diagnostics", json!([*d]))
        })?;
    let etag = ws
        .store()
        .head(&k)
        .await
        .map_err(store_error)?
        .and_then(|m| m.etag)
        .ok_or_else(missing)?;
    ws.refresh(std::slice::from_ref(&path), change.as_deref())
        .await?;
    tracing::info!(id = %id, path = %path, "photo details stripped");
    Ok((
        [(ETAG, quoted(&etag))],
        Json(json!({ "path": path, "etag": etag.as_str(), "findings": findings(&left) })),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m8_upload_names_are_one_safe_media_segment() {
        assert_eq!(media_name("fig.PNG").ok(), Some("image/png"));
        assert_eq!(media_name("clip.webm").ok(), Some("video/webm"));
        for bad in [
            "",
            "a/b.png",
            "../x.png",
            "_x.png",
            "notes.md",
            "draft.MD",
            "page.html",
            "x.js",
            ".png",
            "png",
            "CON.png",
            "a:b.png",
            "x.svgz",
        ] {
            assert!(media_name(bad).is_err(), "{bad}");
        }
    }
}
