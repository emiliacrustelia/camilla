//! Where an entry is: moving it to another address, back to the drafts,
//! and deleting and restoring it (DEC-35; 01 §5.1, §6.1; 02 J3.6, J3.9;
//! D13; 04 M8, M12).
//!
//! | Endpoint | What |
//! |---|---|
//! | `POST /entries/{id}/move` | a post to another address |
//! | `POST /entries/{id}/unpublish` | a post back to its draft folder |
//! | `DELETE /entries/{id}` | an entry into the kept ones ([`crate::deleted`]) |
//! | `GET /deleted` | the entries deleted in the last 30 days |
//! | `POST /deleted/{id}/restore` | one of them, as a draft |
//!
//! - **Media** go along ([`engine::relocate`]): nothing is written over, a
//!   file something else uses is copied, and a step that fails undoes the
//!   ones before it.
//! - **One at a time:** each holds [`Workspace::relocate`], so no other
//!   write lands in a folder that is being left.
//! - **Header:** only `aliases` and `draft` change, in place. An address is
//!   kept in `aliases` only if the entry was live there ([`crate::live`]).
//! - **The home page** stays where it is: 400 `home` for all three.
//! - Starting a publish for a live entry comes with phase 24.
//! - **Feed:** the `snapshot.delta` of each carries the client's change id
//!   as `origin`, like every write. The client can't work out the files that
//!   moved, so it applies this event instead of skipping it as its own echo.
//!
//! Logs carry ids and paths, never entry text or titles.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::header::IF_MATCH;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use engine::relocate::{self, EntryFile, Failed, Medium, MoveError, Place, Plan, Shows, Site};
use model::header_edit::{self, HeaderEditError};
use model::media_ref::is_markdown;
use model::{EntryId, EntryLocation, EntryPath, Header, SiteConfig, fold};
use module_host::rc::bindings::exports::site::module::editor::{
    AddressCheck, AddressHolder, AddressState, InboundKind,
};
use serde::Deserialize;
use serde_json::{Value, json};
use store::{ETag, Key, Store};

use super::entries::{
    MAX_SOURCE_BYTES, address, change_id, entry_id, find, if_match, is_draft, json_body, key,
    location, logical, no_entry, query, remembered, stale, store_error, titles, trapped, with_etag,
};
use crate::deleted::{self, Kept, Record};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::workspace::{Workspace, front_matter, with_front_matter};

/// The body limit of the small JSON requests here.
const SMALL_JSON_LIMIT: usize = 64 << 10;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/entries/{id}", axum::routing::delete(remove))
        .route("/entries/{id}/move", post(move_entry))
        .route("/entries/{id}/unpublish", post(unpublish))
        .route("/deleted", get(list_deleted))
        .route("/deleted/{id}/restore", post(restore))
        .layer(DefaultBodyLimit::max(SMALL_JSON_LIMIT))
}

// --- What the endpoints share ----------------------------------------------------

/// An entry on its way: its file, text and version, read together.
struct Leaving {
    file: String,
    source: String,
    etag: ETag,
    header: Header,
    media: Option<Arc<BTreeSet<String>>>,
}

/// Reads the entry with this id. When its file is newer than the view, the
/// view follows first, so its references are those of this text.
async fn leaving(ws: &Workspace, id: &EntryId) -> ApiResult<Leaving> {
    let (mut file, mut state) = find(ws, id).await?;
    let read =
        |file: String| async move { ws.store().get(&key(&file)?).await.map_err(store_error) };
    let mut object = read(file.clone()).await?;
    if object.as_ref().map(|o| &o.body[..]) != Some(state.source.as_bytes()) {
        ws.refresh(std::slice::from_ref(&file), None).await?;
        (file, state) = find(ws, id).await?;
        object = read(file.clone()).await?;
    }
    let object = object.ok_or_else(no_entry)?;
    let etag = object
        .meta
        .etag
        .ok_or_else(|| ApiError::internal(&"the store gave no ETag"))?;
    if object.body[..] != *state.source.as_bytes() {
        return Err(changed("the entry changed meanwhile; try again"));
    }
    Ok(Leaving {
        // An entry with an id has a header that reads.
        header: Workspace::header(&state.source).ok_or_else(no_entry)?,
        file,
        source: state.source,
        etag,
        media: state.media,
    })
}

fn changed(message: impl Into<String>) -> ApiError {
    ApiError::conflict("changed", message)
}

/// Runs a step to its end, also when the client goes away: axum drops the
/// handler then, and a move that stops half way would leave two entries
/// with one id (04 M8). The step owns its [`Workspace::relocate`] guard, so
/// nothing else moves before its last write is done.
async fn to_the_end<T, F>(step: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: Future<Output = ApiResult<T>> + Send + 'static,
{
    match tokio::spawn(step).await {
        Ok(done) => done,
        Err(e) => Err(ApiError::internal(&e)),
    }
}

/// A move that was refused or failed, as an API error. Copies that are
/// still there are logged: they are extra files, and nothing is lost.
fn failed(e: Failed) -> ApiError {
    for key in &e.left {
        if e.unsure {
            tracing::error!(path = %key, "a copied file is kept: the original may be gone");
        } else {
            tracing::error!(path = %key, "a copied file couldn't be taken back");
        }
    }
    move_error(e.why)
}

fn move_error(e: MoveError) -> ApiError {
    let message = e.to_string();
    match e {
        MoveError::Store(store::Error::Key(_)) => ApiError::conflict(
            "id",
            "this entry's id can't be used as the name of a folder",
        ),
        MoveError::Store(e) => store_error(e),
        MoveError::Taken => ApiError::conflict("exists", message),
        MoveError::Changed(_) => changed(message),
        MoveError::TooLarge(_) | MoveError::NoName(_) => ApiError::conflict("media", message),
        MoveError::Unreadable(_) => ApiError::bad_request("invalid-entry", message),
        MoveError::Edit(e) => edit_error(&e),
        e => ApiError::internal(&e),
    }
}

fn edit_error(e: &HeaderEditError) -> ApiError {
    ApiError::bad_request(
        "invalid-entry",
        format!("the entry's header can't be changed: {e}"),
    )
}

/// The entry's `aliases` once it left `from` for `to` (01 §5.1), or `None`
/// when they stay as they are: an address it was live at is added as the
/// last one, and the one it returns to is removed.
fn aliases(
    header: &Header,
    from: Option<&EntryPath>,
    to: Option<&EntryPath>,
    live: Option<&EntryPath>,
) -> ApiResult<Option<Vec<EntryPath>>> {
    let (fields, wrong) = header.site_fields();
    let same = |a: &EntryPath, b: Option<&EntryPath>| b.is_some_and(|b| a.folded() == b.folded());
    let mut list = fields.aliases.clone();
    if let Some(from) = from.filter(|f| same(f, live)) {
        list.retain(|a| !same(a, Some(from)));
        list.push(from.clone());
    }
    list.retain(|a| !same(a, to));
    if list == fields.aliases {
        return Ok(None);
    }
    if !wrong.is_empty() {
        return Err(ApiError::bad_request(
            "invalid-entry",
            "the entry's header has errors; fix them first",
        )
        .with("diagnostics", json!(wrong)));
    }
    Ok(Some(list))
}

/// The front matter with these `aliases`, and with `draft = true`.
fn front(old: &str, aliases: Option<&[EntryPath]>, draft: bool) -> Result<String, HeaderEditError> {
    let mut new = old.to_owned();
    if let Some(list) = aliases {
        new = header_edit::set_aliases(&new, list)?;
    }
    if draft {
        new = header_edit::set_draft(&new, true)?;
    }
    Ok(new)
}

/// The entry's text with this front matter and the plan's new names. Every
/// other byte stays, unless a file got another name: then render-core
/// writes the text.
async fn new_text(ws: &Workspace, source: &str, front: &str, plan: &Plan) -> ApiResult<Bytes> {
    let text = if plan.renamed.is_empty() {
        with_front_matter(source, front).ok_or_else(no_entry)?
    } else {
        let parsed = ws.parse(source.to_owned()).await?;
        let refused = |ds: Value| {
            ApiError::bad_request("invalid-entry", "the entry has errors; fix them first")
                .with("diagnostics", ds)
        };
        let Some(mut model) = parsed.model else {
            return Err(refused(parsed.diagnostics));
        };
        model["front_matter"] = json!(front);
        plan.rewrite(&mut model).map_err(move_error)?;
        ws.serialize(model.to_string())
            .await?
            .map_err(|ds| refused(json!(ds)))?
    };
    if text.len() > MAX_SOURCE_BYTES {
        return Err(ApiError::bad_request(
            "invalid-entry",
            "with its new header the entry's text would be over 1 MiB",
        ));
    }
    Ok(Bytes::from(text))
}

/// Whether an entry in folder `a` could show a file below folder `b`: one of
/// the folders is in the other (R6: an entry shows files from its own).
fn related(a: &str, b: &str) -> bool {
    let within = |x: &str, y: &str| x.strip_prefix(y).is_some_and(|r| r.starts_with('/'));
    a == b || within(a, b) || within(b, a)
}

/// Whether a name the store refuses (a link, a name that differs only in
/// case) could hide a user of this folder's files: the config, an entry, or
/// a folder of entries. Pictures and hidden files hide none.
fn may_hide(refused: &str, own: &str) -> bool {
    let (folder, name) = refused.rsplit_once('/').unwrap_or(("", refused));
    if engine::CONFIG_PATH == refused || engine::CONFIG_PATH.starts_with(&format!("{refused}/")) {
        return true;
    }
    if is_markdown(name) {
        return related(folder, own);
    }
    !name.starts_with('.') && engine::media::mime(name).is_none() && related(refused, own)
}

/// Brings the view up to date with the config and the entries that could
/// show a file of this entry's folder, so that a file one of them started
/// to use a moment ago stays (04 M8). Returns whether one of them can't be
/// read. The watcher tells of outside edits only after a while.
///
/// The files are read without the view's lock, and only those that differ
/// are applied to it (04 M9).
async fn catch_up(ws: &Workspace, entry: &Leaving) -> ApiResult<bool> {
    let folder = |file: &str| file.rsplit_once('/').map_or("", |(f, _)| f).to_owned();
    let own = folder(&entry.file);
    let repo = |k: &str| k.strip_prefix("workspace/").map(str::to_owned);
    let found = ws
        .store()
        .scan(&key("_source")?)
        .await
        .map_err(store_error)?;
    let hidden = found
        .refused
        .iter()
        .filter_map(|r| repo(&r.path))
        .any(|p| may_hide(&p, &own));
    let mut entries = Vec::new();
    let mut fresh = Vec::new();
    for meta in found.items {
        let Some(file) = repo(meta.key.as_str()) else {
            continue;
        };
        let is_entry = engine::is_entry_file(&file);
        if file != engine::CONFIG_PATH && !(is_entry && related(&folder(&file), &own)) {
            continue;
        }
        // `refresh` takes a file this large out of the view, unread.
        let text = if meta.size < engine::media::REFUSE_BYTES {
            ws.store().get(&meta.key).await.map_err(store_error)?
        } else {
            None
        };
        let view = ws.view().await;
        let known = if is_entry {
            view.entries.get(&file).map(|e| &e.source)
        } else {
            view.config.as_ref()
        };
        if text.is_none() || known.map(String::as_bytes) != text.as_ref().map(|o| &o.body[..]) {
            fresh.push(file.clone());
        }
        if is_entry {
            entries.push(file);
        }
    }
    if !fresh.is_empty() {
        ws.refresh(&fresh, None).await?;
    }
    let view = ws.view().await;
    if view.entries.get(&entry.file).map(|e| &e.source) != Some(&entry.source) {
        return Err(changed("the entry changed meanwhile; try again"));
    }
    Ok(hidden || entries.iter().any(|f| !view.entries.contains_key(f)))
}

/// The files an entry shows, or its text when it has errors.
type Uses = Result<Arc<BTreeSet<String>>, String>;

/// What the view knows of the rest of the site, taken out of it: a plan
/// reads whole files, and the view is locked only briefly (04 M9).
struct Rest {
    files: Vec<String>,
    /// Every other entry's file, and what it uses.
    entries: Vec<(String, Uses)>,
    /// The site's default image (`_source/…`).
    default_image: Option<String>,
    /// The config is there and can't be read.
    broken_config: bool,
}

impl Rest {
    async fn read(ws: &Workspace, file: &str) -> Self {
        let view = ws.view().await;
        let config = view.config.as_deref().map(SiteConfig::parse);
        Self {
            files: view.files.keys().cloned().collect(),
            entries: view
                .entries
                .iter()
                .filter(|(f, _)| *f != file)
                .map(|(f, e)| (f.clone(), e.media.clone().ok_or_else(|| e.source.clone())))
                .collect(),
            broken_config: matches!(config, Some(Err(_))),
            default_image: config
                .and_then(Result::ok)
                .and_then(|c| c.default_image)
                .map(|p| format!("_source/{p}")),
        }
    }
}

/// Plans where an entry of the workspace goes, and writes its new text.
/// Changes nothing.
async fn prepare(
    ws: &Workspace,
    entry: &Leaving,
    to: &Place,
    aliases: Option<Vec<EntryPath>>,
    draft: bool,
) -> ApiResult<(EntryFile, Vec<Medium>)> {
    let unreadable = catch_up(ws, entry).await?;
    let rest = Rest::read(ws, &entry.file).await;
    let others: Vec<Shows<'_>> = rest
        .entries
        .iter()
        .map(|(file, shows)| Shows {
            file,
            source: shows.as_ref().err().map_or("", String::as_str),
            references: shows.as_deref().ok(),
        })
        .collect();
    let plan = relocate::plan(
        ws.store(),
        Shows {
            file: &entry.file,
            source: &entry.source,
            references: entry.media.as_deref(),
        },
        None,
        to,
        Site {
            files: &rest.files.iter().map(String::as_str).collect(),
            others: &others,
            default_image: rest.default_image.as_deref(),
            unsure: unreadable || rest.broken_config,
        },
    )
    .await
    .map_err(move_error)?;
    let old = front_matter(&entry.source).ok_or_else(no_entry)?;
    let front = front(old, aliases.as_deref(), draft).map_err(|e| edit_error(&e))?;
    let file = EntryFile {
        from: key(&entry.file)?,
        etag: entry.etag.clone(),
        to: to.entry().map_err(|e| move_error(e.into()))?,
        text: new_text(ws, &entry.source, &front, &plan).await?,
    };
    Ok((file, plan.media))
}

/// The repository paths a move touched, for the view and the feed.
fn touched(entry: &EntryFile, media: &[Medium]) -> Vec<String> {
    let mut paths: Vec<String> = [&entry.from, &entry.to]
        .into_iter()
        .chain(media.iter().flat_map(|m| [&m.from, &m.to]))
        .filter_map(|k| k.as_str().strip_prefix("workspace/"))
        .map(str::to_owned)
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

/// Moves an entry within the workspace and tells the view and the feed.
/// Returns its new file and version.
async fn carry(
    ws: &Workspace,
    entry: &Leaving,
    to: &Place,
    aliases: Option<Vec<EntryPath>>,
    draft: bool,
    change: Option<&str>,
) -> ApiResult<(String, ETag)> {
    let (file, media) = prepare(ws, entry, to, aliases, draft).await?;
    let paths = touched(&file, &media);
    let new = file.to.as_str().trim_start_matches("workspace/").to_owned();
    let moved = relocate::run(ws.store(), file, media).await;
    let refreshed = ws.refresh(&paths, change).await;
    let moved = moved.map_err(failed)?;
    left_behind(&moved.left);
    refreshed?;
    Ok((new, moved.etag))
}

/// Old files that are still there after a move. The entry doesn't use them
/// any more.
fn left_behind(left: &[Key]) {
    for key in left {
        tracing::warn!(path = %key, "a moved file is still at its old place");
    }
}

/// The entry's address, unless it is the home page (400: DEC-35).
fn not_home(file: &str) -> ApiResult<Option<EntryPath>> {
    let path = location(file).and_then(|l| l.path());
    if path.as_ref().is_some_and(EntryPath::is_root) {
        return Err(ApiError::bad_request(
            "home",
            "the home page can't be moved, unpublished or deleted",
        ));
    }
    Ok(path)
}

fn draft_conflict(message: &str) -> ApiError {
    ApiError::conflict("draft", message)
}

/// The entries that link to entry `id` or show part of it, other than
/// itself, drafts included: `[{path, id, title, kind, anchor}]` from
/// render-core's `editor.inbound` (TR6, DEC-35). `path` is null for a draft
/// without one, `kind` is `link` or `embed`, and `anchor` is the anchor an
/// embed names. A trap fails the request rather than letting the entry go
/// unchecked.
async fn inbound(ws: &Workspace, id: &EntryId, file: &str) -> ApiResult<Vec<Value>> {
    let own = logical(file);
    let id = id.as_str().to_owned();
    let mut refs = ws
        .call(move |c| c.call(|rc, s| rc.site_module_editor().call_inbound(s, &id, None)))
        .await?
        .map_err(|t| trapped(&t))?;
    refs.retain(|r| r.path != own);
    if refs.is_empty() {
        return Ok(Vec::new());
    }
    let titles = titles(ws).await?;
    Ok(refs
        .into_iter()
        .map(|r| {
            let kind = match r.kind {
                InboundKind::Link => "link",
                InboundKind::Embed => "embed",
            };
            let title = r.id.as_ref().and_then(|id| titles.get(id));
            json!({
                "path": public(&r.path),
                "id": r.id,
                "title": title,
                "kind": kind,
                "anchor": r.anchor,
            })
        })
        .collect())
}

/// A logical path from render-core as the API shows it: none for a draft in
/// its folder (DEC-35).
fn public(logical: &str) -> Option<&str> {
    (!logical.starts_with("_drafts/")).then_some(logical)
}

/// 409 `dependents` with `{inbound}`, unless `force` or there are none.
async fn check_dependents(ws: &Workspace, id: &EntryId, file: &str, force: bool) -> ApiResult<()> {
    if force {
        return Ok(());
    }
    let inbound = inbound(ws, id, file).await?;
    if inbound.is_empty() {
        return Ok(());
    }
    Err(ApiError::conflict(
        "dependents",
        "other entries link to this entry or show part of it",
    )
    .with("dependents", json!({ "inbound": inbound })))
}

// --- POST /entries/{id}/move -----------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveBody {
    path: String,
    over: Option<String>,
    change: Option<String>,
}

/// `POST /entries/{id}/move {path, over?}` (01 §6.1, 02 J3.6, DEC-35):
/// moves a post and its media to another address and keeps its id. 200
/// `{id, path, file, etag}`.
///
/// The address is checked again here (`editor.check-address`): 400 `path`
/// when it can't be one; 409 `address` with `{state, entry}` when a post is
/// there, or when it forwards to a post or a draft remembers it and `over`
/// doesn't name that entry; `gives-way` is a draft that is at an address
/// that forwards, and would move to its own folder. Nothing is refused for
/// its dependents. 409
/// `draft` for a draft, which gets its address when it is published.
async fn move_entry(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    body: Result<Json<MoveBody>, JsonRejection>,
) -> ApiResult<Response> {
    let id = entry_id(&id)?;
    let b = json_body(body)?;
    let change = change_id(b.change)?;
    let to = EntryPath::parse(&b.path).map_err(|e| ApiError::bad_request("path", e.to_string()))?;
    to_the_end(async move {
        let ws = &st.workspace;
        let _alone = ws.relocate().await;
        let entry = leaving(ws, &id).await?;
        let from = not_home(&entry.file)?;
        if is_draft(&entry.file, Some(&entry.header)) {
            return Err(draft_conflict(
                "a draft gets its address when it is published",
            ));
        }
        if from.as_ref().is_some_and(|f| f.folded() == to.folded()) {
            return Err(ApiError::bad_request(
                "path",
                "the entry is already at this address",
            ));
        }
        check_address(ws, &id, &to, b.over.as_deref()).await?;
        let live = st.live.address(&id);
        let aliases = aliases(&entry.header, from.as_ref(), Some(&to), live.as_ref())?;
        let place = Place::Address(to.clone());
        if let Some((file, draft)) = entry_at(ws, &to).await {
            // The draft there moves only when the post can.
            prepare(ws, &entry, &place, aliases.clone(), false).await?;
            give_way(&st, &file, draft.as_deref(), change.as_deref()).await?;
        }
        let (file, etag) = carry(ws, &entry, &place, aliases, false, change.as_deref()).await?;
        tracing::info!(id = %id, from = %entry.file, to = %file, "entry moved");
        Ok(with_etag(
            StatusCode::OK,
            &etag,
            json!({ "id": id.as_str(), "path": to.as_str(), "file": file, "etag": etag.as_str() }),
        ))
    })
    .await
}

/// Refuses an address the author can't have, or wasn't told about (01
/// §5.1, §6.1).
async fn check_address(
    ws: &Workspace,
    id: &EntryId,
    to: &EntryPath,
    over: Option<&str>,
) -> ApiResult<()> {
    let (path, own) = (to.as_str().to_owned(), id.as_str().to_owned());
    let AddressCheck {
        state,
        holder,
        reason,
    } = ws
        .call(move |c| c.call(|rc, s| rc.site_module_editor().call_check_address(s, &path, &own)))
        .await?
        .map_err(|t| trapped(&t))?;
    let named = holder
        .as_ref()
        .and_then(|h| h.id.as_deref())
        .is_some_and(|h| over == Some(h));
    let (state, message) = match state {
        AddressState::Free => return Ok(()),
        AddressState::Forwards | AddressState::Remembered if named => return Ok(()),
        AddressState::Refused => {
            return Err(ApiError::bad_request(
                "path",
                reason.unwrap_or_else(|| "this can't be an address".to_owned()),
            ));
        }
        AddressState::InUse => ("in-use", "a post has this address"),
        AddressState::Forwards => ("forwards", "this address forwards to another post"),
        AddressState::Remembered => ("remembered", "another draft had this address"),
    };
    // A post that forwards from the address comes first; a draft made by
    // hand can be there as well, and it would have to move away.
    let there = entry_at(ws, to).await.and_then(|(_, id)| id);
    let gives_way = match there {
        Some(there) if holder.as_ref().and_then(|h| h.id.as_ref()) != Some(&there) => {
            let title = titles(ws).await?.remove(&there);
            Some(json!({ "id": there, "path": to.as_str(), "title": title }))
        }
        _ => None,
    };
    let entry = holder.map(|AddressHolder { path, id, title }| {
        json!({ "id": id, "path": public(&path), "title": title })
    });
    let e = ApiError::conflict("address", message)
        .with("state", json!(state))
        .with("entry", json!(entry));
    Err(match gives_way {
        Some(draft) => e.with("gives-way", draft),
        None => e,
    })
}

/// The file and id of the entry at an address, if there is one.
async fn entry_at(ws: &Workspace, at: &EntryPath) -> Option<(String, Option<String>)> {
    let view = ws.view().await;
    let folded = at.folded();
    view.entries
        .iter()
        .find(|(f, _)| fold(&logical(f)) == folded)
        .map(|(f, e)| (f.clone(), e.id.clone()))
}

/// A draft made by hand is at the address the author takes over (01 §5.1):
/// it moves to its own folder, with the files it shows.
async fn give_way(
    st: &AppState,
    file: &str,
    id: Option<&str>,
    change: Option<&str>,
) -> ApiResult<()> {
    let ws = &st.workspace;
    let id = id.and_then(|id| EntryId::parse(id).ok()).ok_or_else(|| {
        ApiError::conflict(
            "exists",
            "the draft at this address has no id, so it can't move to the drafts",
        )
    })?;
    let draft = leaving(ws, &id).await?;
    if draft.file != file || !is_draft(&draft.file, Some(&draft.header)) {
        return Err(changed("the entry at this address changed; try again"));
    }
    let live = st.live.address(&id);
    let from = location(file).and_then(|l| l.path());
    let aliases = aliases(&draft.header, from.as_ref(), None, live.as_ref())?;
    let place = Place::Draft(id.clone());
    let (new, _) = carry(ws, &draft, &place, aliases, true, change).await?;
    tracing::info!(id = %id, from = %file, to = %new, "draft gave up its address");
    Ok(())
}

// --- POST /entries/{id}/unpublish ------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UnpublishBody {
    #[serde(default)]
    force: bool,
    change: Option<String>,
}

/// `POST /entries/{id}/unpublish {force?}` (01 §6.1, 02 J3.9, DEC-35):
/// moves a post and its media to `_source/_drafts/<id>/` and sets `draft =
/// true`. 200 `{id, path: null, file, etag, remembered}`, `remembered`
/// being the address it was live at. 409 `dependents` with `{inbound}`
/// unless `force`; 409 `draft` for a draft.
async fn unpublish(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    body: Result<Json<UnpublishBody>, JsonRejection>,
) -> ApiResult<Response> {
    let id = entry_id(&id)?;
    let b = json_body(body)?;
    let change = change_id(b.change)?;
    to_the_end(async move {
        let ws = &st.workspace;
        let _alone = ws.relocate().await;
        let entry = leaving(ws, &id).await?;
        let from = not_home(&entry.file)?;
        if is_draft(&entry.file, Some(&entry.header)) {
            return Err(draft_conflict("this entry is a draft already"));
        }
        check_dependents(ws, &id, &entry.file, b.force).await?;
        let live = st.live.address(&id);
        let aliases = aliases(&entry.header, from.as_ref(), None, live.as_ref())?;
        let place = Place::Draft(id.clone());
        let (file, etag) = carry(ws, &entry, &place, aliases, true, change.as_deref()).await?;
        tracing::info!(id = %id, from = %entry.file, to = %file, "entry unpublished");
        Ok(draft_response(ws, &id, &file, &etag).await)
    })
    .await
}

/// An entry that is a draft in its folder now.
async fn draft_response(ws: &Workspace, id: &EntryId, file: &str, etag: &ETag) -> Response {
    let view = ws.view().await;
    let header = view
        .entries
        .get(file)
        .and_then(|e| Workspace::header(&e.source));
    with_etag(
        StatusCode::OK,
        etag,
        json!({
            "id": id.as_str(),
            "path": null,
            "file": file,
            "etag": etag.as_str(),
            "remembered": remembered(file, header.as_ref()),
        }),
    )
}

// --- DELETE /entries/{id} --------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteQuery {
    #[serde(default)]
    force: bool,
    change: Option<String>,
}

/// `DELETE /entries/{id}?force=&change=` (01 §6.1, 02 J3.9, D13, DEC-35):
/// keeps the entry and the files it shows for 30 days
/// ([`crate::deleted`]) and takes them out of the workspace. A file that
/// something else uses stays, and a copy is kept. 200 `{id, path,
/// deleted-at, days-left}`. 409 `dependents` with `{inbound}` unless
/// `force`. An `If-Match` header, when sent, must name the current version
/// (412 otherwise), so a client never deletes a version it hasn't seen.
async fn remove(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    q: Result<Query<DeleteQuery>, QueryRejection>,
) -> ApiResult<Json<Value>> {
    let id = entry_id(&id)?;
    let q = query(q)?;
    let change = change_id(q.change)?;
    to_the_end(async move {
        let ws = &st.workspace;
        let _alone = ws.relocate().await;
        let entry = leaving(ws, &id).await?;
        let from = not_home(&entry.file)?;
        if headers.contains_key(IF_MATCH)
            && !if_match(&headers)?.iter().any(|t| t == entry.etag.as_str())
        {
            return Err(stale(Some(&entry.etag)));
        }
        check_dependents(ws, &id, &entry.file, q.force).await?;

        let kept = Kept {
            id: id.clone(),
            at: crate::ids::unix_ms(),
        };
        let record = Record {
            title: titles(ws).await?.remove(id.as_str()),
            module: entry.header.module.clone(),
        };
        let live = st.live.address(&id);
        let aliases = aliases(&entry.header, from.as_ref(), None, live.as_ref())?;
        let folder = kept.files().map_err(|e| move_error(e.into()))?;
        let (file, media) = prepare(ws, &entry, &Place::Kept(folder), aliases, false).await?;
        let paths = touched(&file, &media);

        // The copy, its record, then the original (see `crate::deleted`).
        let store = ws.store();
        let copied = relocate::copy(store, file, media).await.map_err(failed)?;
        let done = match kept.write_record(store, &record).await {
            Ok(()) => copied.finish(store).await,
            Err(e) => Err(Failed::undone(e.into(), copied.undo(store).await)),
        };
        let moved = match done {
            Ok(moved) => moved,
            Err(e) => {
                // The entry is still there, so it isn't a deleted one. When the
                // store can't say, the copy stays, and the record with it.
                if !e.unsure
                    && let Err(undo) = kept.delete_record(store).await
                {
                    tracing::error!(id = %id, error = %undo.why, "a record couldn't be taken back");
                }
                return Err(failed(e));
            }
        };
        left_behind(&moved.left);
        ws.refresh(&paths, change.as_deref()).await?;
        tracing::info!(id = %id, path = %entry.file, "entry deleted");
        Ok(Json(json!({
            "id": id.as_str(),
            "path": address(&entry.file),
            "deleted-at": kept.at,
            "days-left": deleted::DAYS,
        })))
    })
    .await
}

// --- GET /deleted, POST /deleted/{id}/restore ------------------------------------

/// `GET /deleted` (01 §6.1, D13): `[{id, title, module, deleted-at,
/// days-left}]`, the latest deletion first; `deleted-at` is in milliseconds
/// since 1970. What is older than 30 days isn't listed, and is removed
/// after a week more ([`deleted::prune`]).
async fn list_deleted(State(st): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    to_the_end(async move {
        let ws = &st.workspace;
        let _alone = ws.relocate().await;
        let now = crate::ids::unix_ms();
        deleted::prune(ws.store(), now).await;
        let list = deleted::list(ws.store()).await.map_err(store_error)?;
        Ok(Json(
            list.into_iter()
                .filter_map(|(kept, record)| {
                    Some(json!({
                        "days-left": kept.days_left(now)?,
                        "id": kept.id.as_str(),
                        "title": record.title,
                        "module": record.module,
                        "deleted-at": kept.at,
                    }))
                })
                .collect(),
        ))
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RestoreBody {
    change: Option<String>,
}

/// `POST /deleted/{id}/restore` (01 §6.1, D13, DEC-35): puts the entry and
/// its files in `_source/_drafts/<id>/`, with its id and `draft = true`.
/// 200 as for `unpublish`; 404 when it isn't kept (any more); 409 `exists`
/// when the site has an entry with this id.
async fn restore(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    body: Result<Json<RestoreBody>, JsonRejection>,
) -> ApiResult<Response> {
    let missing = || ApiError::not_found("no deleted entry with this id is kept");
    let id = EntryId::parse(&id).map_err(|_| missing())?;
    let change = change_id(json_body(body)?.change)?;
    to_the_end(async move {
        let ws = &st.workspace;
        let store = ws.store();
        let _alone = ws.relocate().await;
        let kept = deleted::find(store, &id)
            .await
            .map_err(store_error)?
            .filter(|k| k.days_left(crate::ids::unix_ms()).is_some())
            .ok_or_else(missing)?;
        if let Some(file) = ws.view().await.path_of(id.as_str()) {
            return Err(
                ApiError::conflict("exists", "the site has an entry with this id")
                    .with("path", address(file)),
            );
        }
        let folder = kept.files().map_err(store_error)?;
        let from = Place::Kept(folder.clone()).entry().map_err(store_error)?;
        let object = store
            .get(&from)
            .await
            .map_err(store_error)?
            .ok_or_else(missing)?;
        let etag = object
            .meta
            .etag
            .ok_or_else(|| ApiError::internal(&"the store gave no ETag"))?;
        let source = String::from_utf8(object.body.to_vec()).map_err(|e| ApiError::internal(&e))?;
        let references = ws
            .parse(source.clone())
            .await?
            .model
            .map(|m| relocate::references(&m));

        // Its files, named as those of the draft it becomes.
        let at = EntryLocation::draft(&id);
        let prefix = format!("{}/", folder.as_str());
        let files: Vec<String> = store
            .list(&folder)
            .await
            .map_err(store_error)?
            .iter()
            .filter(|m| m.key != from)
            .filter_map(|m| m.key.as_str().strip_prefix(&prefix))
            .map(|name| format!("{}/{name}", at.media_folder()))
            .collect();
        let to = Place::Draft(id.clone());
        let plan = relocate::plan(
            store,
            Shows {
                file: at.source_file().as_str(),
                source: &source,
                references: references.as_ref(),
            },
            Some(&folder),
            &to,
            Site {
                files: &files.iter().map(String::as_str).collect(),
                others: &[],
                default_image: None,
                unsure: false,
            },
        )
        .await
        .map_err(move_error)?;
        let front = front_matter(&source)
            .ok_or_else(missing)
            .and_then(|f| front(f, None, true).map_err(|e| edit_error(&e)))?;
        let file = EntryFile {
            text: new_text(ws, &source, &front, &plan).await?,
            to: to.entry().map_err(|e| move_error(e.into()))?,
            from,
            etag,
        };
        let paths = touched(&file, &plan.media);

        // The copy, then the record, then the kept files.
        let copied = relocate::copy(store, file, plan.media)
            .await
            .map_err(failed)?;
        if let Err(e) = kept.delete_record(store).await {
            // Without its record the kept copy counts as a leftover, so the
            // restored one goes only when the record is certainly there.
            return Err(failed(if e.unsure {
                copied.unsure(e.why.into())
            } else {
                Failed::undone(e.why.into(), copied.undo(store).await)
            }));
        }
        let new = copied.keep();
        kept.delete_files(store).await;
        ws.refresh(&paths, change.as_deref()).await?;
        let file = at.source_file().as_str().to_owned();
        tracing::info!(id = %id, path = %file, "entry restored");
        Ok(draft_response(ws, &id, &file, &new).await)
    })
    .await
}
