//! Entries and the site config (01 §6.1; 02 J3; phase 14 task 7; plan
//! decisions B and G; L6, L11; DEC-24; 04 M8).
//!
//! - **Lookup:** an entry is found by id through the workspace's view.
//!   A `path` is an entry's address (`blog/a`, `` for the home page: D3).
//!   A draft in `_source/_drafts/` has none, so its `path` is null
//!   (DEC-35). `file` is the entry's `_source/…` file.
//! - **Drafts (DEC-35, 01 §5.1):** a new entry is a draft without a path.
//! - **One writer of the format:** a new or adopted entry's text comes
//!   from render-core's `editor.serialize-entry`. `PUT` stores the
//!   client's text as it is (the editor serialized it).
//! - **Optimistic writes:** `PUT` needs `If-Match` (428 without), and a
//!   version that isn't the current one is 412 with the current ETag; the
//!   store re-checks it atomically (`Precondition::IfMatch`). New files are
//!   written with `IfNoneMatch`, and the store refuses case-fold twins
//!   (04 M8), so a collision is 409 even in a race.
//! - **Dependents (L6):** `move` and `delete` answer 409 `dependents`
//!   unless `force`: the entries that embed this one (`editor.inbound`),
//!   and for `move` also the media that would no longer resolve from the
//!   new folder and the entries left behind under its folder. Media and
//!   child entries don't move with it in this phase.
//! - **Feed:** every write calls [`Workspace::refresh`] with the client's
//!   change id (`change`) as `origin` (01 §7.2).
//!
//! Logs carry ids, paths and codes, never entry text or diagnostic
//! messages (security-editor-service.md).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::header::{ETAG, IF_MATCH};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use model::{
    EntryId, EntryLocation, EntryPath, Header, ModuleRef, SafePath, fold, in_drafts_folder,
};
use module_host::rc::Trapped;
use module_host::rc::bindings::exports::site::module::editor::InboundKind;
use module_host::rc::bindings::exports::site::module::snapshot::Caller;
use module_host::rc::bindings::exports::site::module::types::Query as SiteQuery;
use serde::Deserialize;
use serde_json::{Value, json};
use store::{ETag, Key, Precondition, Store};

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::workspace::{EntryState, Workspace};

/// The largest entry source, and site config (DEC-24).
pub(crate) const MAX_SOURCE_BYTES: usize = 1 << 20;
/// The JSON body limit of these routes: a [`MAX_SOURCE_BYTES`] source even
/// if JSON escapes every byte as two (`\n`, `\"`), plus the other fields.
/// A larger body is 413 before it is parsed.
const JSON_BODY_LIMIT: usize = 2 * MAX_SOURCE_BYTES + (64 << 10);
/// The longest client change id echoed into the feed (01 §7.2).
const MAX_CHANGE_BYTES: usize = 128;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/entries", get(list).post(create))
        .route("/entries/adopt", post(adopt))
        .route("/entries/{id}", get(read).put(write).delete(remove))
        .route("/entries/{id}/move", post(move_entry))
        .route("/site/config", get(config).put(put_config))
        .layer(DefaultBodyLimit::max(JSON_BODY_LIMIT))
}

// --- Shared with the asset routes ----------------------------------------------

/// The body of a JSON request, or the API's own error: 413 past the body
/// limit, 400 for anything that isn't the expected JSON. The parser's
/// message isn't returned: it can quote the body.
pub(crate) fn json_body<T>(r: Result<Json<T>, JsonRejection>) -> ApiResult<T> {
    match r {
        Ok(Json(v)) => Ok(v),
        Err(e) if e.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            Err(ApiError::too_large("the request body is too large"))
        }
        Err(_) => Err(ApiError::bad_request(
            "json",
            "the request body isn't the JSON this endpoint takes",
        )),
    }
}

/// A query string, or 400.
pub(crate) fn query<T>(r: Result<Query<T>, QueryRejection>) -> ApiResult<T> {
    r.map(|Query(q)| q).map_err(|_| {
        ApiError::bad_request("query", "the query string isn't what this endpoint takes")
    })
}

/// The client's change id, echoed as the feed's `origin` (01 §7.2): at
/// most [`MAX_CHANGE_BYTES`], no control characters.
pub(crate) fn change_id(c: Option<String>) -> ApiResult<Option<String>> {
    match c {
        Some(c) if c.len() > MAX_CHANGE_BYTES || c.chars().any(char::is_control) => {
            Err(ApiError::bad_request(
                "change",
                format!("a change id is at most {MAX_CHANGE_BYTES} bytes of text"),
            ))
        }
        c => Ok(c),
    }
}

/// An entry id from the URL. One that isn't valid names no entry.
pub(crate) fn entry_id(raw: &str) -> ApiResult<EntryId> {
    EntryId::parse(raw).map_err(|_| no_entry())
}

pub(crate) fn no_entry() -> ApiError {
    ApiError::not_found("there is no entry with this id")
}

/// The `_source/…` file of the entry with this id, and its view state.
pub(crate) async fn find(ws: &Workspace, id: &EntryId) -> ApiResult<(String, EntryState)> {
    let view = ws.view().await;
    let file = view.path_of(id.as_str()).ok_or_else(no_entry)?.to_owned();
    let state = view.entries.get(&file).cloned().ok_or_else(no_entry)?;
    Ok((file, state))
}

/// The store key of a repository path.
pub(crate) fn key(path: &str) -> ApiResult<Key> {
    Key::parse(&format!("workspace/{path}"))
        .map_err(|_| ApiError::bad_request("path", "this isn't a valid workspace path"))
}

/// The folder of a repository path (`_source/blog` for
/// `_source/blog/a.md`): an entry's media folder (R6, L5).
pub(crate) fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// A store failure as an API error: a case-fold twin is 409 (04 M8);
/// anything else is internal.
pub(crate) fn store_error(e: store::Error) -> ApiError {
    match e {
        store::Error::CaseCollision { .. } => ApiError::conflict(
            "exists",
            "a file with this name, apart from case, already exists",
        ),
        e => ApiError::internal(&e),
    }
}

/// `"<etag>"`, the `ETag` header's form.
pub(crate) fn quoted(etag: &ETag) -> String {
    format!("\"{}\"", etag.as_str())
}

/// 412 with the current version, if there is one.
fn stale(current: Option<&ETag>) -> ApiError {
    ApiError::precondition_failed("this was changed since you read it; reload it and try again")
        .with("etag", json!(current.map(ETag::as_str)))
}

/// The versions `If-Match` names (quotes and `W/` dropped). Absent, empty
/// or `*` is 428: a write names the version it replaces.
fn if_match(headers: &HeaderMap) -> ApiResult<Vec<String>> {
    let tags: Vec<String> = headers
        .get_all(IF_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "*")
        .map(|t| {
            t.strip_prefix("W/")
                .unwrap_or(t)
                .trim_matches('"')
                .to_owned()
        })
        .collect();
    if tags.is_empty() {
        return Err(ApiError::precondition_required());
    }
    Ok(tags)
}

/// The current ETag of a stored object, `None` when there is none.
async fn current(ws: &Workspace, key: &Key) -> ApiResult<Option<ETag>> {
    Ok(ws
        .store()
        .head(key)
        .await
        .map_err(store_error)?
        .and_then(|m| m.etag))
}

/// Writes `body` over the version `If-Match` names: 412 when it isn't the
/// current one, also if it changes between the check and the write.
async fn replace(
    ws: &Workspace,
    key: &Key,
    tags: &[String],
    body: Bytes,
) -> ApiResult<Option<ETag>> {
    let Some(now) = current(ws, key).await? else {
        return Ok(None);
    };
    if !tags.iter().any(|t| t == now.as_str()) {
        return Err(stale(Some(&now)));
    }
    match ws.store().put(key, body, Precondition::IfMatch(now)).await {
        Ok(etag) => Ok(Some(etag)),
        Err(store::Error::PreconditionFailed { .. }) => {
            Err(stale(current(ws, key).await?.as_ref()))
        }
        Err(e) => Err(store_error(e)),
    }
}

/// Where an entry file is; `None` for a file that is no entry.
pub(crate) fn location(file: &str) -> Option<EntryLocation> {
    let file = SafePath::parse(file).ok()?;
    EntryLocation::from_source_file(&file).ok()
}

/// The logical key of an entry file: its address (`blog/a` for
/// `_source/blog/a.md`), or `_drafts/<id>`, as render-core names it.
fn logical(file: &str) -> String {
    location(file).map_or_else(|| file.to_owned(), |l| l.as_str().to_owned())
}

/// The entry's address in a response: null for a draft without one
/// (DEC-35).
pub(crate) fn address(file: &str) -> Value {
    json!(
        location(file)
            .and_then(|l| l.path())
            .map(|p| p.as_str().to_owned())
    )
}

/// Whether the entry is a draft (DEC-35, 01 §5.1): by its folder, or by
/// `draft = true`.
pub(crate) fn is_draft(file: &str, header: Option<&Header>) -> bool {
    in_drafts_folder(file) || header.and_then(|h| h.draft) == Some(true)
}

/// The address a draft remembers (01 §5.1): the path of a file made by hand
/// with `draft = true`, or the last of its former addresses.
fn remembered(file: &str, header: Option<&Header>) -> Option<EntryPath> {
    location(file).and_then(|l| l.path()).or_else(|| {
        let mut fields = header?.site_fields().0;
        fields.aliases.pop()
    })
}

/// The entry whose path folds like `path`'s (D3, 04 M8), if any.
async fn twin(ws: &Workspace, path: &EntryPath) -> Option<String> {
    let folded = path.folded();
    let view = ws.view().await;
    view.entries
        .keys()
        .map(|f| logical(f))
        .find(|p| fold(p) == folded)
}

fn with_etag(status: StatusCode, etag: &ETag, body: Value) -> Response {
    (status, [(ETAG, quoted(etag))], Json(body)).into_response()
}

fn trapped(t: &Trapped) -> ApiError {
    ApiError::internal(&format!("render-core trapped: {}", t.diagnostic.code))
}

// --- GET /entries --------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    q: Option<String>,
}

/// `GET /entries?q=` (01 §6.1): `[{id, path, file, module, group, mark,
/// remembered, title?, draft?, errors}]` in file order; `q` filters on path
/// and title, ignoring case. An older file without an `id` is listed with
/// `id: null` (L11).
///
/// `group` is `draft`, `post`, or `page` for the home page (DEC-35, 01
/// §5.1). `mark` is null until phase 24, which knows what is live.
/// `remembered` is the address a draft is offered again.
async fn list(
    State(st): State<Arc<AppState>>,
    q: Result<Query<ListQuery>, QueryRejection>,
) -> ApiResult<Json<Value>> {
    let q = query(q)?.q.map(|q| q.to_lowercase());
    let titles = titles(&st.workspace).await?;
    let view = st.workspace.view().await;
    let mut out = Vec::new();
    for (file, e) in &view.entries {
        let path = address(file);
        let title = e.id.as_ref().and_then(|id| titles.get(id));
        if let Some(q) = &q {
            let hit = path.as_str().is_some_and(|p| p.to_lowercase().contains(q))
                || title.is_some_and(|t| t.to_lowercase().contains(q));
            if !hit {
                continue;
            }
        }
        let errors = e.diagnostics.as_array().map_or(0, |ds| {
            ds.iter().filter(|d| d["severity"] == "error").count()
        });
        let header = Workspace::header(&e.source);
        let draft = is_draft(file, header.as_ref());
        let group = match (draft, path.as_str()) {
            (true, _) => "draft",
            (false, Some("")) => "page",
            (false, _) => "post",
        };
        let remembered = if draft {
            remembered(file, header.as_ref())
        } else {
            None
        };
        let mut item = json!({
            "id": e.id,
            "path": path,
            "file": file,
            "module": e.module,
            "group": group,
            "mark": null,
            "remembered": remembered,
            "errors": errors,
        });
        if let Some(t) = title {
            item["title"] = json!(t);
        }
        if draft {
            item["draft"] = json!(true);
        }
        out.push(item);
    }
    Ok(Json(Value::Array(out)))
}

/// Every entry's title as plain text, by id: render-core's `site.find`
/// with an empty query (one call for the whole list).
async fn titles(ws: &Workspace) -> ApiResult<BTreeMap<String, String>> {
    let query = SiteQuery {
        modules: Vec::new(),
        path_prefix: None,
        tags_all: Vec::new(),
        series: None,
        where_eq: Vec::new(),
        order_by: Vec::new(),
        limit: None,
    };
    let found = ws
        .call(move |c| c.call(|rc, s| rc.site_module_site().call_find(s, &query)))
        .await?;
    match found {
        Ok(list) => Ok(list.into_iter().map(|e| (e.id, e.title)).collect()),
        Err(t) => {
            tracing::warn!(code = %t.diagnostic.code, "entry titles unavailable");
            Ok(BTreeMap::new())
        }
    }
}

// --- POST /entries -------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBody {
    module: String,
    change: Option<String>,
}

/// `POST /entries {module}` (01 §6.1, 02 J3, DEC-35): mints the id, has
/// render-core write a minimal entry (front matter with `id`, `module` and
/// `draft = true`, empty title and body), and creates
/// `_source/_drafts/<id>/entry.md`. 201 `{id, path: null, file, etag,
/// source}`. A draft gets its address when it is published, so a `path` in
/// the request is refused with 400 like any other unknown field.
async fn create(
    State(st): State<Arc<AppState>>,
    body: Result<Json<CreateBody>, JsonRejection>,
) -> ApiResult<Response> {
    let b = json_body(body)?;
    let change = change_id(b.change)?;
    let module =
        ModuleRef::parse(&b.module).map_err(|e| ApiError::bad_request("module", e.to_string()))?;
    let ws = &st.workspace;
    let id = crate::ids::mint().map_err(|e| ApiError::internal(&e))?;
    let model = json!({
        "front_matter": format!("id = \"{id}\"\nmodule = \"{module}\"\ndraft = true"),
        "title": [],
        "subtitle": [],
        "body": [],
        "notes": {},
        "references": null,
        "excerpts": null,
    });
    let source = ws.serialize(model.to_string()).await?.map_err(|ds| {
        let codes: Vec<&str> = ds.iter().map(|d| d.code.as_str()).collect();
        ApiError::internal(&format!("serialize-entry refused a new entry: {codes:?}"))
    })?;
    let file = EntryLocation::draft(&id).source_file().as_str().to_owned();
    let _stay = ws.stay().await;
    let etag = ws
        .store()
        .put(
            &key(&file)?,
            Bytes::from(source.clone()),
            Precondition::IfNoneMatch,
        )
        .await
        .map_err(store_error)?;
    ws.refresh(std::slice::from_ref(&file), change.as_deref())
        .await?;
    tracing::info!(id = %id, path = %file, "draft created");
    Ok(with_etag(
        StatusCode::CREATED,
        &etag,
        json!({
            "id": id.as_str(),
            "path": null,
            "file": file,
            "etag": etag.as_str(),
            "source": source,
        }),
    ))
}

fn exists(path: &str) -> ApiError {
    ApiError::conflict("exists", "an entry with this path already exists").with("path", json!(path))
}

// --- POST /entries/adopt -------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdoptBody {
    path: Option<String>,
    file: Option<String>,
    module: String,
    change: Option<String>,
}

/// `POST /entries/adopt {path | file, module}` (L11, plan G): gives an
/// older file without an `id` a new id, and the `module` the author chose
/// (the API never guesses it). `file` names an entry's file as `GET
/// /entries` does, for one in a draft's folder, which has no path (DEC-35). render-core writes the text. 409 `has-id` when it
/// already has one; 409 `module` when its header names another module; 400
/// `invalid-entry` with its diagnostics when render-core can't read it.
async fn adopt(
    State(st): State<Arc<AppState>>,
    body: Result<Json<AdoptBody>, JsonRejection>,
) -> ApiResult<Response> {
    let b = json_body(body)?;
    let change = change_id(b.change)?;
    let module =
        ModuleRef::parse(&b.module).map_err(|e| ApiError::bad_request("module", e.to_string()))?;
    let bad = |e: &dyn std::fmt::Display| ApiError::bad_request("path", e.to_string());
    let at = match (&b.path, &b.file) {
        (Some(path), None) => EntryPath::parse(path).map_err(|e| bad(&e))?.into(),
        (None, Some(file)) => {
            location(file).ok_or_else(|| bad(&"this isn't an entry's file (_source/….md)"))?
        }
        _ => return Err(bad(&"name the entry by its path or by its file")),
    };
    let file = at.source_file().as_str().to_owned();
    let ws = &st.workspace;
    let _stay = ws.stay().await;
    let k = key(&file)?;
    let missing = || ApiError::not_found("there is no entry at this path");
    let obj = ws
        .store()
        .get(&k)
        .await
        .map_err(store_error)?
        .ok_or_else(missing)?;
    let etag = obj
        .meta
        .etag
        .ok_or_else(|| ApiError::internal(&"the store gave no ETag"))?;
    let source = String::from_utf8(obj.body.to_vec())
        .map_err(|_| ApiError::bad_request("invalid-entry", "this entry isn't UTF-8 text"))?;
    let parsed = ws.parse(source).await?;
    if let Some(id) = &parsed.id {
        return Err(
            ApiError::conflict("has-id", "this entry already has an id").with("id", json!(id))
        );
    }
    let Some(mut model) = parsed.model else {
        return Err(ApiError::bad_request(
            "invalid-entry",
            "this entry has errors; fix them before it gets an id",
        )
        .with("diagnostics", parsed.diagnostics));
    };
    let module = module.to_string();
    let mut add = String::new();
    let id = crate::ids::mint().map_err(|e| ApiError::internal(&e))?;
    add.push_str(&format!("id = \"{}\"\n", id.as_str()));
    match &parsed.module {
        Some(m) if *m != module => {
            return Err(ApiError::conflict(
                "module",
                "this entry's header already names another module",
            )
            .with("module", json!(m)));
        }
        Some(_) => {}
        None => add.push_str(&format!("module = \"{module}\"\n")),
    }
    // Top-level keys first, so they stay outside any table that follows.
    let front = match model["front_matter"].as_str() {
        Some(old) if !old.is_empty() => format!("{add}{old}"),
        _ => add.trim_end_matches('\n').to_owned(),
    };
    model["front_matter"] = json!(front);
    let source = ws.serialize(model.to_string()).await?.map_err(|ds| {
        ApiError::bad_request("invalid-entry", "render-core can't write this entry back")
            .with("diagnostics", json!(ds))
    })?;
    let etag = match ws
        .store()
        .put(&k, Bytes::from(source.clone()), Precondition::IfMatch(etag))
        .await
    {
        Ok(etag) => etag,
        Err(store::Error::PreconditionFailed { .. }) => {
            return Err(stale(current(ws, &k).await?.as_ref()));
        }
        Err(e) => return Err(store_error(e)),
    };
    ws.refresh(std::slice::from_ref(&file), change.as_deref())
        .await?;
    tracing::info!(id = %id, path = %file, "entry adopted");
    Ok(with_etag(
        StatusCode::OK,
        &etag,
        json!({
            "id": id.as_str(),
            "path": address(&file),
            "file": file,
            "etag": etag.as_str(),
            "source": source,
        }),
    ))
}

// --- GET, PUT /entries/{id} ----------------------------------------------------

/// `GET /entries/{id}` (01 §6.1): `{id, path, file, source, etag,
/// diagnostics}`
/// and the `ETag` header. The text and ETag are the store's, read together;
/// the diagnostics are the view's, or a fresh parse when an outside edit
/// hasn't reached the view yet.
async fn read(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let id = entry_id(&id)?;
    let ws = &st.workspace;
    let (file, state) = find(ws, &id).await?;
    let obj = ws
        .store()
        .get(&key(&file)?)
        .await
        .map_err(store_error)?
        .ok_or_else(no_entry)?;
    let etag = obj
        .meta
        .etag
        .ok_or_else(|| ApiError::internal(&"the store gave no ETag"))?;
    let source = String::from_utf8(obj.body.to_vec())
        .map_err(|_| ApiError::conflict("encoding", "this entry's file isn't UTF-8 text"))?;
    let diagnostics = if source == state.source {
        state.diagnostics
    } else {
        ws.parse(source.clone()).await?.diagnostics
    };
    Ok(with_etag(
        StatusCode::OK,
        &etag,
        json!({
            "id": id.as_str(),
            "path": address(&file),
            "file": file,
            "source": source,
            "etag": etag.as_str(),
            "diagnostics": diagnostics,
        }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PutBody {
    source: String,
    change: Option<String>,
}

/// `PUT /entries/{id} {source, change?}` with `If-Match` (01 §6.1, 02 J3
/// autosave): 428 without it, 413 over 1 MiB (DEC-24), 412 with the current
/// ETag when it isn't the current version. A text whose header reads must
/// keep this id (409 `id-changed`); one whose header doesn't read is saved
/// as it is, so a broken entry can be fixed in its raw text (RT4).
async fn write(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Result<Json<PutBody>, JsonRejection>,
) -> ApiResult<Response> {
    let id = entry_id(&id)?;
    let tags = if_match(&headers)?;
    let b = json_body(body)?;
    let change = change_id(b.change)?;
    if b.source.len() > MAX_SOURCE_BYTES {
        return Err(ApiError::too_large("an entry's text is at most 1 MiB"));
    }
    if let Some(h) = Workspace::header(&b.source)
        && h.id.as_ref() != Some(&id)
    {
        return Err(ApiError::conflict(
            "id-changed",
            "the text's header must keep this entry's id",
        ));
    }
    let ws = &st.workspace;
    let _stay = ws.stay().await;
    let (file, _) = find(ws, &id).await?;
    let etag = replace(ws, &key(&file)?, &tags, Bytes::from(b.source))
        .await?
        .ok_or_else(no_entry)?;
    ws.refresh(std::slice::from_ref(&file), change.as_deref())
        .await?;
    let diagnostics = ws
        .view()
        .await
        .entries
        .get(&file)
        .map_or_else(|| json!([]), |e| e.diagnostics.clone());
    tracing::info!(id = %id, path = %file, "entry saved");
    Ok(with_etag(
        StatusCode::OK,
        &etag,
        json!({
            "id": id.as_str(),
            "path": address(&file),
            "file": file,
            "etag": etag.as_str(),
            "diagnostics": diagnostics,
        }),
    ))
}

// --- POST /entries/{id}/move ---------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveBody {
    path: String,
    #[serde(default)]
    force: bool,
    change: Option<String>,
}

/// `POST /entries/{id}/move {path, force?}` (01 §6.1, L6, plan G): moves
/// the `.md` file only, byte for byte, so the id is kept. Without `force`,
/// 409 `dependents` with `{inbound, media, children}` when any is
/// non-empty. 409 `exists` when an entry has the new path.
async fn move_entry(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    body: Result<Json<MoveBody>, JsonRejection>,
) -> ApiResult<Response> {
    let id = entry_id(&id)?;
    let b = json_body(body)?;
    let change = change_id(b.change)?;
    let to = EntryPath::parse(&b.path).map_err(|e| ApiError::bad_request("path", e.to_string()))?;
    let ws = &st.workspace;
    let (from_file, state) = find(ws, &id).await?;
    let from = logical(&from_file);
    let to_file = to.source_file().as_str().to_owned();
    if fold(&from) == to.folded() {
        return Err(ApiError::bad_request(
            "path",
            "the entry is already at this path",
        ));
    }
    if let Some(other) = twin(ws, &to).await {
        return Err(exists(&other));
    }
    if !b.force {
        let inbound = inbound(ws, &id, &from).await?;
        let media = if folder(&from_file) == folder(&to_file) {
            Vec::new()
        } else {
            media_in_use(ws, &id, &state).await?
        };
        let children = children(ws, &from).await;
        if !(inbound.is_empty() && media.is_empty() && children.is_empty()) {
            return Err(dependents(
                "other entries, media or entries under it depend on where this entry is",
                json!({ "inbound": inbound, "media": media, "children": children }),
            ));
        }
    }
    let (from_key, to_key) = (key(&from_file)?, key(&to_file)?);
    let obj = ws
        .store()
        .get(&from_key)
        .await
        .map_err(store_error)?
        .ok_or_else(no_entry)?;
    let old = obj
        .meta
        .etag
        .ok_or_else(|| ApiError::internal(&"the store gave no ETag"))?;
    let new = match ws
        .store()
        .put(&to_key, obj.body, Precondition::IfNoneMatch)
        .await
    {
        Ok(etag) => etag,
        Err(store::Error::PreconditionFailed { .. } | store::Error::CaseCollision { .. }) => {
            return Err(exists(to.as_str()));
        }
        Err(e) => return Err(store_error(e)),
    };
    // The store has no rename: the old file goes only if it is still the
    // version copied, else the copy is taken back.
    if let Err(e) = ws
        .store()
        .delete(&from_key, Precondition::IfMatch(old))
        .await
    {
        if let Err(undo) = ws.store().delete(&to_key, Precondition::IfMatch(new)).await {
            tracing::error!(path = %to_file, error = %undo, "a moved copy couldn't be taken back");
        }
        return Err(match e {
            store::Error::PreconditionFailed { .. } => {
                stale(current(ws, &from_key).await?.as_ref())
            }
            e => store_error(e),
        });
    }
    ws.refresh(&[from_file.clone(), to_file.clone()], change.as_deref())
        .await?;
    tracing::info!(id = %id, from = %from_file, to = %to_file, "entry moved");
    Ok(with_etag(
        StatusCode::OK,
        &new,
        json!({ "id": id.as_str(), "path": to.as_str(), "etag": new.as_str() }),
    ))
}

fn dependents(message: &str, dependents: Value) -> ApiError {
    ApiError::conflict("dependents", message).with("dependents", dependents)
}

/// The entries that link to entry `id` or embed it, other than itself
/// (`own` is its logical path): `[{path, id, kind, anchor}]` from
/// render-core's `editor.inbound` (plan B; TR6, DEC-35), `kind` being
/// `link` or `embed` and `anchor` the anchor an embed names. A trap fails the request rather than
/// letting a move or delete through unchecked.
async fn inbound(ws: &Workspace, id: &EntryId, own: &str) -> ApiResult<Vec<Value>> {
    let id = id.as_str().to_owned();
    let refs = ws
        .call(move |c| c.call(|rc, s| rc.site_module_editor().call_inbound(s, &id, None)))
        .await?
        .map_err(|t| trapped(&t))?;
    Ok(refs
        .into_iter()
        .filter(|r| r.path != own)
        .map(|r| {
            let kind = match r.kind {
                InboundKind::Link => "link",
                InboundKind::Embed => "embed",
            };
            json!({ "path": r.path, "id": r.id, "kind": kind, "anchor": r.anchor })
        })
        .collect())
}

/// The media this entry uses (relative image destinations in its model,
/// and its header `image`) that resolve now, as render-core's
/// `assets.resolve` resolves them for it: `[{src}]`. Called when the
/// entry's folder changes, so none of them would resolve to the same file
/// from the new one (they stay where they are: L6).
async fn media_in_use(ws: &Workspace, id: &EntryId, state: &EntryState) -> ApiResult<Vec<Value>> {
    let mut refs = BTreeSet::new();
    if let Some(image) = Workspace::header(&state.source).and_then(|h| h.image) {
        refs.insert(image);
    }
    if let Some(model) = ws.parse(state.source.clone()).await?.model {
        images(&model, &mut refs);
    }
    if refs.is_empty() {
        return Ok(Vec::new());
    }
    let caller = Caller {
        module_id: state
            .module
            .as_deref()
            .and_then(|m| ModuleRef::parse(m).ok())
            .map(|m| m.id.as_str().to_owned())
            .unwrap_or_default(),
        instance: Some(id.as_str().to_owned()),
    };
    let refs: Vec<String> = refs.into_iter().collect();
    let resolved = ws
        .call(move |c| -> Result<Vec<String>, Trapped> {
            c.call(|rc, s| rc.site_module_snapshot().call_enter_call(s, &caller))?;
            let mut out = Vec::new();
            for r in &refs {
                match c.call(|rc, s| rc.site_module_assets().call_resolve(s, r)) {
                    Ok(Ok(_)) => out.push(r.clone()),
                    Ok(Err(_)) => {}
                    // The host rebuilt render-core: no call is open now.
                    Err(t) => return Err(t),
                }
            }
            c.call(|rc, s| rc.site_module_snapshot().call_exit_call(s))?;
            Ok(out)
        })
        .await?
        .map_err(|t| trapped(&t))?;
    Ok(resolved
        .into_iter()
        .map(|src| json!({ "src": src }))
        .collect())
}

/// Every image destination in a model JSON (docs/dev/entry-model.md:
/// `image` and `picture` items, at any depth: title, subtitle, body,
/// notes).
fn images(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(o) => {
            if matches!(
                o.get("type").and_then(Value::as_str),
                Some("image" | "picture")
            ) && let Some(src) = o.get("src").and_then(Value::as_str)
            {
                out.insert(src.to_owned());
            }
            o.values().for_each(|x| images(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| images(x, out)),
        _ => {}
    }
}

/// The entries under entry `own`'s folder (`own/…`; every other entry for
/// the root), which a move leaves behind: `[{id, path}]`.
async fn children(ws: &Workspace, own: &str) -> Vec<Value> {
    let prefix = format!("{own}/");
    let view = ws.view().await;
    view.entries
        .iter()
        .map(|(f, e)| (logical(f), e))
        .filter(|(p, _)| {
            if own.is_empty() {
                !p.is_empty()
            } else {
                p.starts_with(&prefix)
            }
        })
        .map(|(p, e)| json!({ "id": e.id, "path": p }))
        .collect()
}

// --- DELETE /entries/{id} ------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteQuery {
    #[serde(default)]
    force: bool,
    change: Option<String>,
}

/// `DELETE /entries/{id}?force=&change=` (01 §6.1): 409 `dependents` with
/// `{inbound}` unless `force`. Its media stay. An `If-Match` header, when
/// sent, must name the current version (412 otherwise), so a client never
/// deletes a version it hasn't seen (security review nit).
async fn remove(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    q: Result<Query<DeleteQuery>, QueryRejection>,
) -> ApiResult<Json<Value>> {
    let id = entry_id(&id)?;
    let q = query(q)?;
    let change = change_id(q.change)?;
    let ws = &st.workspace;
    let (file, _) = find(ws, &id).await?;
    let path = logical(&file);
    if !q.force {
        let inbound = inbound(ws, &id, &path).await?;
        if !inbound.is_empty() {
            return Err(dependents(
                "other entries link to this entry or embed it",
                json!({ "inbound": inbound }),
            ));
        }
    }
    let k = key(&file)?;
    let pre = if headers.contains_key(IF_MATCH) {
        let tags = if_match(&headers)?;
        let now = current(ws, &k).await?;
        match now {
            Some(now) if tags.iter().any(|t| t == now.as_str()) => Precondition::IfMatch(now),
            other => return Err(stale(other.as_ref())),
        }
    } else {
        Precondition::None
    };
    match ws.store().delete(&k, pre).await {
        Ok(()) => {}
        Err(store::Error::PreconditionFailed { .. }) => {
            return Err(stale(current(ws, &k).await?.as_ref()));
        }
        Err(e) => return Err(store_error(e)),
    }
    ws.refresh(std::slice::from_ref(&file), change.as_deref())
        .await?;
    tracing::info!(id = %id, path = %file, "entry deleted");
    Ok(Json(json!({ "id": id.as_str(), "path": path })))
}

// --- GET, PUT /site/config -----------------------------------------------------

/// `GET /site/config` (01 §6.1): `{source, etag}` and the `ETag` header;
/// 404 when the site has none yet (setup writes it, phase 23).
async fn config(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let obj = st
        .workspace
        .store()
        .get(&key(engine::CONFIG_PATH)?)
        .await
        .map_err(store_error)?
        .ok_or_else(no_config)?;
    let etag = obj
        .meta
        .etag
        .ok_or_else(|| ApiError::internal(&"the store gave no ETag"))?;
    let source = String::from_utf8(obj.body.to_vec())
        .map_err(|_| ApiError::conflict("encoding", "the site config isn't UTF-8 text"))?;
    Ok(with_etag(
        StatusCode::OK,
        &etag,
        json!({ "source": source, "etag": etag.as_str() }),
    ))
}

fn no_config() -> ApiError {
    ApiError::not_found("the site has no config yet")
}

/// `PUT /site/config {source, change?}` with `If-Match` (01 §6.1): as an
/// entry's `PUT`: 428, 413 over 1 MiB, 412 with the current ETag.
async fn put_config(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Result<Json<PutBody>, JsonRejection>,
) -> ApiResult<Response> {
    let tags = if_match(&headers)?;
    let b = json_body(body)?;
    let change = change_id(b.change)?;
    if b.source.len() > MAX_SOURCE_BYTES {
        return Err(ApiError::too_large("the site config is at most 1 MiB"));
    }
    let ws = &st.workspace;
    let etag = replace(ws, &key(engine::CONFIG_PATH)?, &tags, Bytes::from(b.source))
        .await?
        .ok_or_else(no_config)?;
    ws.refresh(&[engine::CONFIG_PATH.to_owned()], change.as_deref())
        .await?;
    tracing::info!(path = engine::CONFIG_PATH, "site config saved");
    Ok(with_etag(
        StatusCode::OK,
        &etag,
        json!({ "etag": etag.as_str() }),
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn g_if_match_reads_quoted_weak_and_listed_tags() {
        let mut h = HeaderMap::new();
        assert_eq!(
            if_match(&h).unwrap_err().status(),
            StatusCode::PRECONDITION_REQUIRED
        );
        h.insert(IF_MATCH, "*".parse().unwrap());
        assert!(if_match(&h).is_err(), "* names no version");
        h.insert(IF_MATCH, "\"a\", W/\"b\",c".parse().unwrap());
        assert_eq!(
            if_match(&h).ok(),
            Some(vec!["a".into(), "b".into(), "c".into()])
        );
    }

    #[test]
    fn g_images_are_found_at_any_depth() {
        let model = json!({
            "title": [{"type": "image", "src": "t.png", "alt": ""}],
            "body": [
                {"type": "picture", "src": "p.png", "alt": ""},
                {"type": "bullet_list", "items": [[{"type": "paragraph", "content": [
                    {"text": "x"}, {"type": "image", "src": "img/l.png", "alt": ""}]}]]},
                {"type": "paragraph", "content": [{"text": "image", "link": {"href": "a.png"}}]}
            ],
            "notes": {"n": [{"type": "image", "src": "n.png", "alt": ""}]}
        });
        let mut out = BTreeSet::new();
        images(&model, &mut out);
        assert_eq!(
            out.into_iter().collect::<Vec<_>>(),
            ["img/l.png", "n.png", "p.png", "t.png"]
        );
    }

    #[test]
    fn change_ids_are_short_text() {
        assert_eq!(change_id(None).ok(), Some(None));
        assert!(change_id(Some("c-1".into())).is_ok());
        assert!(change_id(Some("x".repeat(129))).is_err());
        assert!(change_id(Some("a\nb".into())).is_err());
    }

    #[test]
    fn logical_paths_and_folders() {
        assert_eq!(logical("_source/blog/a.md"), "blog/a");
        assert_eq!(logical("_source/index.md"), "");
        assert_eq!(logical("_source/_drafts/a1/entry.md"), "_drafts/a1");
        assert_eq!(address("_source/index.md"), "");
        assert_eq!(address("_source/_drafts/a1/entry.md"), Value::Null);
        assert_eq!(folder("_source/blog/a.md"), "_source/blog");
        assert_eq!(folder("_source/a.md"), "_source");
    }
}
