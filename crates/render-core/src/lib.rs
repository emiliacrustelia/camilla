//! render-core (01 §3): everything that turns entries into site output.
//!
//! Layering (01 §1.2, DEC-14 D1): depends only on `model`, the Markdown
//! parser and the sanitizer's HTML and XML parsers (html5ever, roxmltree;
//! phase 09). No I/O, clock, randomness, threads or environment access; only
//! ordered maps reach output. It ships only as `render-core.wasm`
//! (`render-core-wasm`); this native build exists for `cargo test`.
//!
//! The public API mirrors the WIT world `site:module/render-core`
//! (`wit/site-module.wit`): [`RenderCore`] holds the loaded snapshot and the
//! call stack, and each method matches one exported function. Functions that
//! later phases build return [`unimplemented_in`] diagnostics.

// No unchecked indexing on input outside tests (.claude/rules/rust.md).
#![cfg_attr(not(test), warn(clippy::indexing_slicing))]

pub mod address;
pub mod annotate;
pub mod assemble;
pub mod assets;
pub mod build;
pub mod cite;
pub mod diag;
pub mod editor;
pub mod entry;
mod entry_de;
pub mod envelope;
pub mod excerpt;
mod index;
pub mod json;
pub mod links;
pub mod markdown;
pub mod math;
mod publish;
pub mod query;
pub mod render;
pub mod sanitize;
#[cfg(any(test, feature = "selfcheck"))]
pub mod selfcheck;
pub mod snapshot;
pub mod transclude;
pub mod unicode;
mod unicode_tables;
pub mod write;

pub use address::{AddressCheck, AddressHolder, AddressState};
pub use editor::{AnnotatedEntry, HeadMeta, Output, Page};
pub use index::FileDiagnostic;

pub use model::{ByteRange, CitationStyle, Diagnostic, Origin, Severity};

/// The diagnostic code for a function a later phase implements.
pub const E_UNIMPLEMENTED: &str = "E-UNIMPLEMENTED";

/// An `E-UNIMPLEMENTED` error that names the WIT function and the phase that
/// builds it (phase 06 task 2).
pub fn unimplemented_in(function: &str, phase: u8) -> Diagnostic {
    Diagnostic::error(
        E_UNIMPLEMENTED,
        format!("`{function}` is not built yet; phase {phase:02} implements it"),
    )
    .with_origin(Origin::RenderCore)
}

/// A Markdown profile (01 §3.1; WIT `content.profile`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Profile {
    /// Title and subtitle: one paragraph of inline content.
    Inline,
    /// The body.
    Block,
    /// A note's content (spec §1.5).
    Note,
    /// A transclusion fragment (01 §3.3); parses like `Block`.
    Fragment,
}

/// A site query (WIT `types.query`; A2).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// Module ids (`core.blog`), without the `@major`.
    pub modules: Vec<String>,
    /// Whole leading path segments (`blog` matches `blog/x`, not `blogs/x`).
    pub path_prefix: Option<String>,
    /// Every one of these tags.
    pub tags_all: Vec<String>,
    /// This series.
    pub series: Option<String>,
    /// Header key (dotted for namespaces, `recipe.serves`) equals the JSON value.
    pub where_eq: Vec<(String, String)>,
    /// Header keys, ascending; a leading `-` sorts descending. Ties by path.
    pub order_by: Vec<String>,
    /// At most this many results.
    pub limit: Option<u32>,
}

/// One entry as queries return it (WIT `site.entry-summary`).
#[derive(Debug, Clone, PartialEq)]
pub struct EntrySummary {
    /// The entry's stable ID.
    pub id: String,
    /// The logical path (`blog/on-margins`, `""` for the root).
    pub path: String,
    /// The entry's page relative to the calling page: the page of the open
    /// call's instance, or the root outside a call (`../on-margins/` from
    /// `blog/a`, `./` from itself; DEC-21, 05 B9).
    pub url: String,
    /// The header's `module` value (`core.blog@1`).
    pub module: String,
    /// The title part as plain text.
    pub title: String,
    /// The subtitle part as plain text, if present and non-empty.
    pub subtitle: Option<String>,
    /// The header's `date` as an RFC 3339 string.
    pub date: Option<String>,
    /// The header's `tags`.
    pub tags: Vec<String>,
    /// The header's `series`.
    pub series: Option<String>,
    /// The header's `part`.
    pub part: Option<f64>,
}

/// Who is calling (WIT `snapshot.caller`), for diagnostic attribution and,
/// from phase 13, asset scoping (01 §3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// The calling module's id (`core.blog`).
    pub module_id: String,
    /// The instance being rendered, if any.
    pub instance: Option<String>,
}

/// How an entry depends on another (WIT `editor.inbound-kind`; DEC-35).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboundKind {
    /// It has a link that leads to it.
    Link,
    /// Its body embeds an anchor of it.
    Embed,
}

/// An entry that links to another, or whose body embeds an anchor of it
/// (01 §3.3, §5.1; TR6, DEC-35): what [`RenderCore::inbound`] returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inbound {
    /// The dependent entry's logical path (`blog/on-margins`), or
    /// `_drafts/<id>` for a draft without an address.
    pub path: String,
    /// Its ID, if its header has one.
    pub id: Option<String>,
    /// Whether it links or embeds.
    pub kind: InboundKind,
    /// The anchor it embeds; none for a link.
    pub anchor: Option<String>,
}

/// The `_source/` files a commit may carry and those that stay on this
/// machine (WIT `build.publish-files`; D9, DEC-15, 04 M12).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublishFiles {
    /// Published entries, `_source/_site/**` and media published entries use.
    pub carry: Vec<String>,
    /// Drafts, and media only drafts use or nothing uses.
    pub local_only: Vec<String>,
}

/// render-core's state: the loaded snapshot and the call stack.
#[derive(Debug, Default)]
pub struct RenderCore {
    /// The SiteIndex, once a snapshot is loaded.
    index: Option<index::SiteIndex>,
    /// The host's calls, for diagnostic attribution (01 §3.5).
    calls: diag::CallStack,
    /// Transclusion fragments rendered during the current top-level call
    /// (phase 11 decision G); emptied when one starts or ends, and when the
    /// snapshot changes.
    tx: std::cell::RefCell<transclude::Cache>,
    /// What `assets.resolve` resolved for each instance, by entry ID, for
    /// its copy plan (R6, requirement M5; phase 13); emptied when the
    /// snapshot changes.
    resolved: std::collections::BTreeMap<String, std::collections::BTreeSet<assets::MediaCopy>>,
}

/// At most 64 bytes of an ID for a message.
pub(crate) fn truncate_id(id: &str) -> &str {
    let mut end = id.len().min(64);
    while !id.is_char_boundary(end) {
        end -= 1;
    }
    id.get(..end).unwrap_or_default()
}

fn no_snapshot() -> Vec<Diagnostic> {
    vec![diag::rc_error(diag::E_SNAPSHOT, "no snapshot is loaded")]
}

impl RenderCore {
    /// An empty render-core: no snapshot loaded.
    pub fn new() -> Self {
        Self::default()
    }

    /// `snapshot.load`: replaces the state with a versioned JSON snapshot
    /// ([`snapshot`] describes the format; 05 S1: the one way to build a
    /// SiteIndex). On an error the previous state is kept.
    pub fn load(&mut self, data: &[u8]) -> Result<(), Vec<Diagnostic>> {
        let index = index::SiteIndex::load(data)?;
        self.index = Some(index);
        self.calls.reset();
        self.tx.get_mut().clear();
        self.resolved.clear();
        Ok(())
    }

    /// `snapshot.apply-delta`: applies a versioned JSON delta. All or
    /// nothing; the result equals a full load of the changed snapshot.
    pub fn apply_delta(&mut self, data: &[u8]) -> Result<(), Vec<Diagnostic>> {
        let r = match self.index.as_mut() {
            Some(index) => index.apply(data),
            None => Err(no_snapshot()),
        };
        if r.is_ok() {
            self.tx.get_mut().clear();
            self.resolved.clear();
        }
        r
    }

    /// `snapshot.enter-call`: the host starts a call on behalf of `caller`.
    pub fn enter_call(&mut self, caller: Caller) {
        self.outside_calls();
        self.calls.enter(caller);
    }

    /// `snapshot.exit-call`: ends the innermost call and returns the
    /// diagnostics reported during it, with origin `module:<id>` (DEC-20 D2).
    pub fn exit_call(&mut self) -> Vec<Diagnostic> {
        let out = self.calls.exit();
        self.outside_calls();
        out
    }

    /// With no call open, forgets the transclusion copies: they are kept
    /// for one top-level call (phase 11 decision G; 04 M9), so an analysed
    /// source doesn't stay in memory after it and the cache's cap applies
    /// per call.
    fn outside_calls(&mut self) {
        if self.calls.is_empty() {
            self.tx.get_mut().clear();
        }
    }

    /// `diagnostics.report`: a module reports a diagnostic during a call.
    /// One whose `E-`/`W-` prefix disagrees with its severity, or one made
    /// outside any call, is replaced by an `E-MODULE-DIAGNOSTIC` error
    /// ([`diag`]).
    pub fn report(&mut self, diagnostic: Diagnostic) {
        self.calls.report(diagnostic);
    }

    /// render-core's own diagnostics for the loaded snapshot (entries, site
    /// files, duplicate IDs), then refused reports made outside any call.
    /// Not a WIT function yet.
    pub fn diagnostics(&self) -> Vec<FileDiagnostic> {
        let mut out: Vec<FileDiagnostic> = self
            .index
            .as_ref()
            .map(|i| i.diagnostics().to_vec())
            .unwrap_or_default();
        out.extend(self.calls.stray().iter().map(|d| FileDiagnostic {
            file: None,
            diagnostic: d.clone(),
        }));
        out
    }

    /// `site.get`: the entry with this ID, if it is in the profile's view
    /// (a draft is absent when publishing, DEC-14 D9).
    pub fn get(&self, id: &str) -> Option<EntrySummary> {
        self.index.as_ref()?.by_id(id)?.summary(&self.caller_page())
    }

    /// `site.find` ([`query`] describes the semantics).
    pub fn find(&self, query: &Query) -> Vec<EntrySummary> {
        self.index
            .as_ref()
            .map(|i| query::find(i, query, &self.caller_page()))
            .unwrap_or_default()
    }

    /// The logical path of the open call's instance's page, which summary
    /// URLs are relative to; the root outside a call or without an
    /// instance (phase 12 decision K). A draft's page counts: the editor
    /// renders it.
    fn caller_page(&self) -> String {
        self.calls
            .caller()
            .and_then(|c| c.instance.as_deref())
            .and_then(|id| self.index.as_ref()?.by_id_any(id))
            .map(|e| e.path.as_str().to_owned())
            .unwrap_or_default()
    }

    /// `site.header`: the whole header as a JSON object ([`json`]).
    pub fn header(&self, id: &str) -> Option<String> {
        let entry = self.index.as_ref()?.by_id(id)?;
        entry.header_json.as_ref().map(serde_json::Value::to_string)
    }

    /// `site.config`: the site config as a JSON object, or `{}` when there is
    /// none or it doesn't parse.
    pub fn config(&self) -> String {
        self.index
            .as_ref()
            .and_then(|i| i.config.as_ref())
            .map_or_else(|| "{}".to_owned(), |c| json::config_json(c).to_string())
    }

    /// The entries that depend on entry `id` (01 §3.3, §5.1; TR6, DEC-35):
    /// those whose body embeds its `anchor`, or any of its anchors with
    /// `None`, in anchor then path order; then, with `None`, those with a
    /// link that leads to it, in path order: an `entry:ID` link, or an
    /// address on this site, a former one included, in any part. An entry's
    /// links to itself are left out. Before an anchor that other pages use
    /// is renamed or deleted the editor warns (phase 28), and `unpublish`
    /// and `delete` answer `409` with them. In the publish profile drafts
    /// are left out. WIT `editor.inbound` (phase 14 decision B).
    pub fn inbound(&self, id: &str, anchor: Option<&str>) -> Vec<Inbound> {
        self.index
            .as_ref()
            .map(|i| {
                i.inbound(id, anchor)
                    .into_iter()
                    .map(|(e, kind, a)| Inbound {
                        path: e.path.as_str().to_owned(),
                        id: e.id().map(str::to_owned),
                        kind,
                        anchor: a.map(str::to_owned),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `build.publish-view` (D9, DEC-15, 04 M12(a), T4.7): the `_source/`
    /// files the save commit may carry and those that stay local. Fails
    /// closed: an entry with an envelope or header error (`E-ENV`,
    /// `E-HEADER-TYPE`) gives those errors, never a list, unless its file is
    /// in `_source/_drafts/`, which makes it a draft whatever it holds
    /// (DEC-35). `carry` holds the published entries' files, every
    /// `_source/_site/**` file, the media a published entry uses (relative
    /// Markdown image destinations in its title, subtitle, body and notes,
    /// and the header `image`, resolved against the entry's folder and kept
    /// inside `_source/`; never an entry or `.md` file) and the config's
    /// `default-image`, and never a file of `_source/_drafts/`; `local_only`
    /// holds every other listed file and the draft entries' files. Module
    /// field media join in phase 13.
    pub fn publish_view(&self) -> Result<PublishFiles, Vec<Diagnostic>> {
        match self.index.as_ref() {
            Some(index) => publish::publish_view(index),
            None => Err(no_snapshot()),
        }
    }

    /// `build.entries` (01 §2.2, §2.6; D9, 04 M12(a)): every published
    /// entry, sorted by file, with its module and version as the lock
    /// resolves them; fails closed ([`build`] lists the reasons). Publish
    /// snapshots only.
    pub fn entries(&self) -> Result<Vec<build::BuildEntry>, Vec<Diagnostic>> {
        match self.index.as_ref() {
            Some(index) => build::entries(index),
            None => Err(no_snapshot()),
        }
    }

    /// `build.instance` (01 §2.6, A7): the published entry with ID `id` as
    /// its module renders it. Publish and preview snapshots only (phase 15:
    /// in a preview one, drafts too).
    pub fn instance(&self, id: &str) -> Result<build::Instance, Vec<Diagnostic>> {
        match self.index.as_ref() {
            Some(index) => build::instance(index, id),
            None => Err(no_snapshot()),
        }
    }

    /// `assets.resolve` (R6, R7, requirement M5; 01 §3.4; [`assets`]):
    /// `reference` resolved for the open call's instance, its URL relative
    /// to that instance's page. Each success is recorded for the instance's
    /// copy plan until the snapshot changes. `E-ASSET-CALLER` outside a
    /// call, or for a call without an instance that is a loaded entry.
    #[allow(
        clippy::result_large_err,
        reason = "the WIT signature returns one diagnostic by value"
    )]
    pub fn resolve_asset(&mut self, reference: &str) -> Result<assets::Asset, Diagnostic> {
        let index = self
            .index
            .as_ref()
            .ok_or_else(|| diag::rc_error(diag::E_SNAPSHOT, "no snapshot is loaded"))?;
        let caller = self.calls.caller().ok_or_else(|| {
            diag::rc_error(
                assets::E_ASSET_CALLER,
                "assets.resolve resolves for a call's instance; no call is open",
            )
        })?;
        let instance = caller.instance.as_deref().ok_or_else(|| {
            diag::rc_error(
                assets::E_ASSET_CALLER,
                format!(
                    "assets.resolve: the call of {} has no instance to resolve for",
                    diag::shown_code(&caller.module_id)
                ),
            )
        })?;
        let entry = index.by_id(instance).ok_or_else(|| {
            diag::rc_error(
                assets::E_ASSET_CALLER,
                format!(
                    "assets.resolve: the call's instance '{}' isn't a loaded entry",
                    truncate_id(instance)
                ),
            )
        })?;
        let id = entry.header.as_ref().and_then(|h| h.id.clone());
        let (asset, copy) =
            assets::resolve(index, entry, &caller.module_id, reference).map_err(|d| {
                let mut d = *d;
                d.entry.clone_from(&id);
                d
            })?;
        self.resolved
            .entry(instance.to_owned())
            .or_default()
            .insert(copy);
        Ok(asset)
    }

    /// `build.copy-plan` (R6, requirement M5; 01 §3.4; 04 M8, M12(a);
    /// [`assets::copy_plan`]): the files the page of the published entry
    /// with ID `id` uses, its own media and what its module resolved for
    /// it, sorted by `dest`. The host calls it after the entry's render.
    /// Publish snapshots only.
    pub fn copy_plan(&self, id: &str) -> Result<Vec<assets::MediaCopy>, Vec<Diagnostic>> {
        let index = self.index.as_ref().ok_or_else(no_snapshot)?;
        assets::copy_plan(index, id, self.resolved.get(id))
    }

    /// `editor.sanitize-svg` (01 §3.4; 04 M6, T8.3; phase 13): an SVG file
    /// through the `svg` profile, as the build applies it to every `.svg`
    /// it copies and the upload endpoint (phase 14) to every upload.
    /// `E-SVG` for a file the profile can't read, `E-BUDGET` over a cap,
    /// `E-POLICY` if the result doesn't read back as itself.
    pub fn sanitize_svg(&self, svg: &str) -> Result<String, Vec<Diagnostic>> {
        sanitize::sanitize(svg, &sanitize::Profile::Svg).map_err(|d| vec![*d])
    }

    /// `editor.parse-entry` (spec §4.6, DEC-8; [`editor::parse_entry`]):
    /// the model JSON and the warnings of a valid entry, or every error
    /// (RT4).
    pub fn parse_entry(&self, source: &str) -> Result<String, Vec<Diagnostic>> {
        editor::parse_entry(source)
    }

    /// `editor.serialize-entry` (spec §1.9, §4.6): the canonical source of a
    /// model, or the reasons it is refused.
    pub fn serialize_entry(&self, model: &str) -> Result<String, Vec<Diagnostic>> {
        editor::serialize_entry(model)
    }

    /// `editor.render-preview` (spec §4.6; phase 08 decision C): the entry
    /// with this ID in the loaded snapshot, as article markup with its head
    /// values. Calls no module; the module's page arrives with phase 12.
    /// Body transclusions carry their copy, or the TR2 message (spec §7.2;
    /// the editor shows it, TR2); `W-TX-MISSING` goes to the open call, if
    /// any.
    pub fn render_preview(&mut self, id: &str) -> Result<Output, Vec<Diagnostic>> {
        self.outside_calls();
        let out = self.render_preview_in(id);
        self.outside_calls();
        out
    }

    fn render_preview_in(&mut self, id: &str) -> Result<Output, Vec<Diagnostic>> {
        let index = self.index.as_ref().ok_or_else(no_snapshot)?;
        let entry = index.by_id(id).ok_or_else(|| {
            vec![diag::rc_error(
                diag::E_SNAPSHOT,
                format!("no entry with ID '{}' is loaded", truncate_id(id)),
            )]
        })?;
        let eid = entry.header.as_ref().and_then(|h| h.id.clone());
        let site = transclude::Site::new(index, self.citation_style(), Some(id), &self.tx);
        let out = editor::preview_in(&entry.source, self.citation_style(), Some(&site));
        for mut d in site.take_notes() {
            d.entry.clone_from(&eid);
            self.calls.note(d);
        }
        out.map_err(|ds| {
            ds.into_iter()
                .map(|mut d| {
                    if d.entry.is_none() {
                        d.entry.clone_from(&eid);
                    }
                    d
                })
                .collect()
        })
    }

    /// The site's `citation-style` (B4); Chicago, the reference checker's
    /// default, before a snapshot with a site config is loaded.
    pub fn citation_style(&self) -> CitationStyle {
        self.index
            .as_ref()
            .and_then(|i| i.config.as_ref())
            .map_or(CitationStyle::Chicago, |c| c.citation_style)
    }

    /// `content.markdown` (01 §4.1; [`editor::markdown_html`]): Markdown in a
    /// profile, as HTML; citations are markers in the site's style, their
    /// keys items of `refs` (plan D1).
    ///
    /// With a snapshot loaded, a link to one of the author's own entries
    /// leads from the caller's instance's page, or from the root page
    /// without one, and a link to no page is reported (spec §7.9).
    pub fn markdown(
        &mut self,
        src: &str,
        profile: Profile,
        refs: Option<&str>,
    ) -> Result<String, Vec<Diagnostic>> {
        let style = self.citation_style();
        let Some(index) = self.index.as_ref() else {
            return editor::markdown_html(src, profile, refs, style);
        };
        let page = self
            .calls
            .caller()
            .and_then(|c| index.by_id_any(c.instance.as_deref()?));
        let links = links::PageLinks::new(index, page);
        let out = editor::markdown_html_in(src, profile, refs, style, Some(&links));
        for d in links.take_notes() {
            self.calls.note(d);
        }
        out
    }

    /// `content.annotated` (01 §4.1; spec §3, §7.3): an annotated entry's
    /// parts, as name and source pairs, rendered with its citations in the
    /// site's style; `refs` items join the `references` part (plan D1).
    ///
    /// With a snapshot loaded, body transclusions carry their copy, or the
    /// TR2 message and `W-TX-MISSING` in the open call; `data-tx-src` is
    /// relative to the caller's instance's page, or to the root page
    /// without one (spec §7.2).
    pub fn annotated(
        &mut self,
        parts: &[(String, String)],
        refs: Option<&str>,
    ) -> Result<AnnotatedEntry, Vec<Diagnostic>> {
        self.outside_calls();
        let out = self.annotated_in(parts, refs);
        self.outside_calls();
        out
    }

    fn annotated_in(
        &mut self,
        parts: &[(String, String)],
        refs: Option<&str>,
    ) -> Result<AnnotatedEntry, Vec<Diagnostic>> {
        let style = self.citation_style();
        let Some(index) = self.index.as_ref() else {
            return editor::annotated(parts, refs, style);
        };
        let page = self.calls.caller().and_then(|c| c.instance.clone());
        let site = transclude::Site::new(index, style, page.as_deref(), &self.tx);
        let out = editor::annotated_in(parts, refs, style, Some(&site));
        for d in site.take_notes() {
            self.calls.note(d);
        }
        out
    }

    /// `transclusion.embed` (01 §3.3, §4.1; TR1, TR2, TR4, TR5): entry
    /// `source`'s anchor as `div.tx` with `data-tx-src` (relative to the
    /// caller's instance's page, or to the root page without one),
    /// `data-tx-anchor`, `data-tx-hash` and the fallback copy; for a missing
    /// source, the TR2 message, and `W-TX-MISSING` in the open call (phase
    /// 11 decision B). A malformed reference is `E-EMBED-SYNTAX`.
    #[allow(
        clippy::result_large_err,
        reason = "the WIT signature returns one diagnostic by value"
    )]
    pub fn embed(&mut self, source: &str, anchor: &str) -> Result<String, Diagnostic> {
        self.outside_calls();
        let out = self.embed_in(source, anchor);
        self.outside_calls();
        out
    }

    #[allow(
        clippy::result_large_err,
        reason = "the WIT signature returns one diagnostic by value"
    )]
    fn embed_in(&mut self, source: &str, anchor: &str) -> Result<String, Diagnostic> {
        let index = self
            .index
            .as_ref()
            .ok_or_else(|| diag::rc_error(diag::E_SNAPSHOT, "no snapshot is loaded"))?;
        // IDs are at most 64 bytes: longer module strings are refused before
        // they are copied (04 M9).
        let ok = source.len() <= 64
            && anchor.len() <= 64
            && annotate::tx_dest(&format!("tx:{source}#{anchor}")).is_some();
        if !ok {
            return Err(diag::rc_error(
                annotate::E_EMBED_SYNTAX,
                format!(
                    "transclusion.embed: {} and {} are not an entry ID and an anchor ID",
                    diag::shown_code(source),
                    diag::shown_code(anchor)
                ),
            ));
        }
        let page = self.calls.caller().and_then(|c| c.instance.clone());
        let site = transclude::Site::new(index, self.citation_style(), page.as_deref(), &self.tx);
        let (html, missing) = site.embed(source, anchor);
        if let Some(d) = missing {
            self.calls.note(d);
        }
        Ok(html)
    }

    /// `fragments.json` for the entry with this ID (spec §7.2; TR5): each
    /// anchor's `{hash, html}`, keys in order; `None` for an entry without
    /// anchors. No profile gives a draft's file, since its page isn't
    /// published (T4.7, DEC-28): the editor profile returns `None`, and in
    /// the publish profile a draft is unknown (`E-SNAPSHOT`), like a
    /// missing ID. The entry's errors, if it has any, and `E-BUDGET` past
    /// 16 MiB. Native tests and [`Self::fragments`] use it; phase 13's
    /// build writes the file (phase 11 decision F).
    ///
    /// An entry is anchored when its source holds an anchor token, even
    /// one its analysis refuses: a duplicate or misplaced anchor leaves the
    /// index without anchors, and the entry's errors fail the call rather
    /// than leave its page without `fragments.json` (phase 13; fail
    /// closed, TR5).
    pub fn fragments_json(&self, id: &str) -> Result<Option<String>, Vec<Diagnostic>> {
        let index = self.index.as_ref().ok_or_else(no_snapshot)?;
        let entry = index.by_id(id).ok_or_else(|| {
            vec![diag::rc_error(
                diag::E_SNAPSHOT,
                format!("no entry with ID '{}' is loaded", truncate_id(id)),
            )]
        })?;
        if entry.is_draft()
            || (entry.anchors.is_empty() && !annotate::has_anchor_token(&entry.source))
        {
            return Ok(None);
        }
        let doc = annotate::analyse(&entry.source);
        if doc.has_errors() {
            return Err(doc.diagnostics);
        }
        if doc.anchors.is_empty() {
            return Ok(None);
        }
        let links = links::PageLinks::of_copy(index, entry);
        transclude::fragments_json(&doc, self.citation_style(), &links)
    }

    /// `build.assemble-page` (01 §3.2, §4.1; phase 12 decision A): the
    /// whole page of the entry with ID `id`, from what its module's
    /// `render` returned and the shared files the host publishes. Publish
    /// and preview snapshots only; a preview one assembles in the preview
    /// output profile (phase 15, 01 §7.5).
    pub fn assemble_page(
        &self,
        id: &str,
        out: &Output,
        resources: &[assemble::Resource],
    ) -> Result<assemble::Assembled, Vec<Diagnostic>> {
        let index = self.index.as_ref().ok_or_else(no_snapshot)?;
        assemble::assemble_page(index, id, out, resources)
    }

    /// `build.fragments` (01 §3.5, amended by the phase 12 security
    /// review; spec §7.2, TR5): the `fragments.json` of the entry with ID
    /// `id`, as [`Self::fragments_json`] makes it, from a publish snapshot
    /// only (`E-ASSEMBLY-PROFILE`). One call per entry bounds a call's
    /// cost by one entry (04 M9). Errors name the entry.
    pub fn fragments(&self, id: &str) -> Result<Option<String>, Vec<Diagnostic>> {
        let index = self.index.as_ref().ok_or_else(no_snapshot)?;
        assemble::publish_only(index, "fragments.json is made only from a publish snapshot")?;
        self.fragments_json(id).map_err(|ds| {
            let entry = index
                .by_id(id)
                .and_then(|e| e.header.as_ref())
                .and_then(|h| h.id.clone());
            ds.into_iter()
                .map(|mut d| {
                    if d.entry.is_none() {
                        d.entry.clone_from(&entry);
                    }
                    d
                })
                .collect()
        })
    }

    /// `content.bibliography` (01 §4.1; plan D1): the bibliography section
    /// of `refs`, CSL-JSON items, in the site's style.
    pub fn bibliography(&self, refs: &str) -> Result<String, Vec<Diagnostic>> {
        editor::bibliography(refs, self.citation_style())
    }

    /// The address to offer for entry `id` with the title part `title`, as
    /// written (01 §3.5; R4, DEC-35): the one it remembers, unless a post
    /// has taken it; otherwise the title's words in lowercase, without
    /// accents and apostrophes, with a number when another entry uses it,
    /// forwards from it or remembers it. `None` for a title without a
    /// letter or digit, and for the home page. The entry needn't be in the
    /// index. WIT `editor.suggest-address`.
    pub fn suggest_address(&self, title: &str, id: &str) -> Option<String> {
        let title = editor::plain_text(title, Profile::Inline);
        address::suggest(self.index.as_ref(), &title, id)
    }

    /// What the address `path` is to entry `id` (01 §3.5, §5.1; R4,
    /// DEC-35): free, in use by another post, forwarding to one, remembered
    /// by a draft, or refused with a reason; with the entry concerned. The
    /// entry's own addresses, present and former, are free to it. WIT
    /// `editor.check-address`.
    pub fn check_address(&self, path: &str, id: &str) -> AddressCheck {
        address::check(self.index.as_ref(), path, id)
    }

    /// `content.plain-text` (01 §4.1; [`editor::plain_text`]): plain text,
    /// markers removed; formulas as TeX, code as its text, pictures as alt
    /// text.
    pub fn plain_text(&self, src: &str, profile: Profile) -> String {
        editor::plain_text(src, profile)
    }
}
