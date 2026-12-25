//! The SiteIndex (01 §3.1 row "SiteIndex"; A2, A6, A7; DEC-10, 05 S1):
//! entries by stable ID and by path, their headers and summaries, the site
//! config, the lock and the manifests.
//!
//! **One code path** (05 S1): the index is only ever built from a snapshot
//! ([`SiteIndex::load`]) and changed by deltas ([`SiteIndex::apply`]).
//! Entries are parsed here, with the one envelope and Markdown parser. A
//! delta re-parses only the entries it changes, then rebuilds the derived
//! maps from scratch, so the state is exactly what a full load of the
//! result gives.
//!
//! - Where an entry is comes from its file path
//!   ([`EntryLocation::from_source_file`]): its address, or the folder of a
//!   draft without one (DEC-35); the ID comes from the header. `id` is
//!   optional in the model (DEC-20 D7): an entry without one is indexed by
//!   path only and is never returned by an ID lookup or a query.
//! - Two entries with one ID: the first by path order keeps it; the other
//!   gets an `E-ENTRY-ID-DUP` error and is left out of lookups and queries.
//!   Entries at an address come before those in `_source/_drafts/`, so a
//!   copied draft can't take a post's ID and keep it off the site (DEC-35).
//! - An entry is a draft when it has `draft = true` or its file is in
//!   `_source/_drafts/` (DEC-35). In the `publish` profile a draft is absent
//!   from every lookup, query and header (DEC-14 D9, 04 M12(a), T4.7). So is an
//!   entry whose envelope or header has an error, since its draft status
//!   can't be trusted (fail closed).
//! - Each entry's anchors and the `tx:` references in its body (01 §3.3,
//!   §5.1; TR6), and the inverse: which entries embed which anchor
//!   ([`SiteIndex::inbound`]), for the editor's warning before an anchor
//!   that other pages use is renamed or deleted, and `409` on `unpublish`
//!   and `delete` (phases 14, 28). Its links that can lead to a page of
//!   the site too, in every part (DEC-35). Both are kept compactly and the
//!   inverse is found by a scan when asked, so a site of many references
//!   costs about their bytes in memory (04 M9).

use std::collections::{BTreeMap, BTreeSet};

use model::effective::{EffectiveManifest, MAX_CHAIN_LEN, fold};
use model::header::{E_ENV, E_HEADER_TYPE};
use model::validate;
use model::{
    Diagnostic, EntryId, EntryLocation, Header, LockRow, Manifest, ModuleId, ModuleRef,
    ModulesLock, Origin, SafePath, SiteConfig,
};
use serde_json::Value;

use crate::annotate;
use crate::diag::{E_ENTRY_ID_DUP, E_SITE_FILE, E_SNAPSHOT, rc_error};
use crate::envelope::PartName;
use crate::json::{self, header_json};
use crate::links::LinkRefs;
use crate::markdown::{self, AtomKind, Markdown};
use crate::render;
use crate::snapshot::{Delta, FileInfo, FileItem, IndexProfile, Op, Snapshot, VERSION};
use crate::{EntrySummary, InboundKind, Profile};

/// A file's size, media type and pixel dimensions, as the snapshot gives
/// them (phase 13; 01 §3.4, R7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileMeta {
    pub bytes: u64,
    pub mime: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// The bytes' sha256, lowercase hex, when the host read them (phase 15).
    pub sha256: Option<String>,
}

impl FileMeta {
    /// Width and height, when the snapshot gives both and neither is 0:
    /// what an `<img>`'s `width` and `height` take (R7, DEC-15).
    pub(crate) fn size(&self) -> Option<(u32, u32)> {
        match (self.width, self.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
            _ => None,
        }
    }
}

/// Whether `m` is a bare media type, `type/subtype` in RFC 6838's
/// restricted-name characters, at most 127 bytes: modules get it back
/// from `assets.resolve`, so it is checked like any other host input.
fn mime_ok(m: &str) -> bool {
    let token = |s: &str| {
        !s.is_empty()
            && s.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || matches!(
                        b,
                        b'!' | b'#' | b'$' | b'&' | b'^' | b'_' | b'.' | b'+' | b'-'
                    )
            })
    };
    m.len() <= 127 && m.split_once('/').is_some_and(|(t, s)| token(t) && token(s))
}

/// [`FileMeta`] from a snapshot item, or why it is refused.
fn file_meta(info: &FileInfo) -> Result<FileMeta, Vec<Diagnostic>> {
    if !mime_ok(&info.mime) {
        return Err(snapshot_error(format!(
            "file {:?}: mime {:?} isn't a media type (type/subtype)",
            info.path, info.mime
        )));
    }
    if let Some(h) = info
        .sha256
        .as_deref()
        .filter(|h| !model::lock::is_sha256_hex(h))
    {
        return Err(snapshot_error(format!(
            "file {:?}: sha256 {h:?} isn't 64 lowercase hex digits",
            info.path
        )));
    }
    Ok(FileMeta {
        bytes: info.bytes,
        mime: info.mime.clone(),
        width: info.width,
        height: info.height,
        sha256: info.sha256.clone(),
    })
}

/// Adds `path` to `map` with `meta`; a path listed twice must carry the
/// same metadata both times, so the state doesn't depend on which listing
/// came last.
fn insert_once(
    map: &mut BTreeMap<String, Option<FileMeta>>,
    path: String,
    meta: Option<FileMeta>,
) -> Result<(), Vec<Diagnostic>> {
    match map.get(&path) {
        Some(old) if *old != meta => Err(snapshot_error(format!(
            "file {path:?} is listed twice with different metadata"
        ))),
        Some(_) => Ok(()),
        None => {
            map.insert(path, meta);
            Ok(())
        }
    }
}

/// Every listed file, and the metadata of those that carry it.
type Files = (BTreeSet<String>, BTreeMap<String, FileMeta>);

/// The `files` list: every path (safe, under `_source/`), and the metadata
/// of those that carry it (phase 13).
fn file_list(items: &[FileItem]) -> Result<Files, Vec<Diagnostic>> {
    let mut all = BTreeMap::new();
    for item in items {
        let path = file_path(item.path())?;
        let meta = match item {
            FileItem::Path(_) => None,
            FileItem::Meta(info) => Some(file_meta(info)?),
        };
        insert_once(&mut all, path, meta)?;
    }
    let files = all.keys().cloned().collect();
    let meta = all.into_iter().filter_map(|(p, m)| Some((p, m?))).collect();
    Ok((files, meta))
}

/// A manifest's `assets`: package-relative safe paths with their metadata
/// (requirement M5; phase 13).
fn asset_list(
    id: &str,
    version: &str,
    items: &[FileInfo],
) -> Result<BTreeMap<String, FileMeta>, Vec<Diagnostic>> {
    let mut all = BTreeMap::new();
    for info in items {
        let safe = SafePath::parse(&info.path).map_err(|e| {
            snapshot_error(format!("{id}@{version}: asset path {:?}: {e}", info.path))
        })?;
        insert_once(&mut all, safe.as_str().to_owned(), Some(file_meta(info)?))?;
    }
    Ok(all.into_iter().filter_map(|(p, m)| Some((p, m?))).collect())
}

/// An entry's module can't be resolved through the site lock to a folded
/// manifest chain (01 §2.4; phase 12).
pub const E_ASSEMBLY_MODULE: &str = "E-ASSEMBLY-MODULE";

/// A diagnostic and the file it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiagnostic {
    /// The repository path (`_source/blog/x.md`), if a file applies.
    pub file: Option<String>,
    /// The diagnostic.
    pub diagnostic: Diagnostic,
}

/// Codes the index reports although the annotation layer finds them: the
/// whole entry's limits (spec §1.3, §2; 04 M9).
const INDEX_CODES: [&str; 3] = [E_ENV, crate::math::E_MATH_BUDGET, annotate::E_BUDGET];

/// One parsed entry.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IndexedEntry {
    /// `_source/<path>.md`, or `_source/_drafts/<id>/entry.md`.
    pub file: String,
    /// Where it is: its logical path, or the folder of a draft without an
    /// address (DEC-35).
    pub path: EntryLocation,
    /// The header, when the envelope and the TOML are valid.
    pub header: Option<Header>,
    /// The header's `aliases`, as far as they are valid: the addresses the
    /// entry had while it was live, oldest first (DEC-35, spec §7.6).
    pub aliases: Aliases,
    /// The header's `moved_post`: the entry that moved away from this
    /// entry's address (DEC-35, spec §7.6).
    pub moved_post: Option<EntryId>,
    /// The header as JSON (for `site.header` and `where_eq`).
    pub header_json: Option<Value>,
    /// The title part as plain text.
    pub title: String,
    /// The subtitle part as plain text, if present and non-empty.
    pub subtitle: Option<String>,
    /// Image destinations (decoded) in the title, subtitle, body and notes,
    /// in document order; then the `copy` files of the excerpts placed in
    /// the body, in placement order (spec §7.5).
    pub media: Vec<String>,
    /// Its anchors by ID: part and gap range (spec §7.1; 01 §5.1 Anchor).
    pub anchors: BTreeMap<String, annotate::AnchorSpan>,
    /// The `tx:` references in its body, each once, in document order
    /// (spec §7.2; 01 §3.3, TR6).
    pub tx_refs: TxRefs,
    /// Its links that can lead to a page of the site, in every part (01
    /// §3.3, DEC-35).
    pub links: LinkRefs,
    /// Envelope, header, single-paragraph, formula-budget and source-size
    /// diagnostics. Annotation rules are checked when the entry renders.
    pub diagnostics: Vec<Diagnostic>,
    /// The source, for `editor.render-preview` (phase 08 decision C).
    pub source: String,
}

/// The image destinations in `mds`, in document order: images only, not
/// citations or embeds.
fn images<'a>(mds: impl Iterator<Item = &'a Markdown>) -> Vec<String> {
    let mut out = Vec::new();
    for md in mds {
        for img in &md.images {
            if md
                .atoms
                .get(img.atom)
                .is_some_and(|a| a.kind == AtomKind::Image)
            {
                out.push(img.dest.clone());
            }
        }
    }
    out
}

/// The valid `tx:` references of a body, `(entry ID, anchor)`, each once,
/// in document order (spec §7.2), kept as one string of `entry#anchor`
/// lines: two strings per reference made 1.8 million references in 32
/// entries exhaust render-core's memory (04 M9; phase 11 measurement).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TxRefs(String);

impl TxRefs {
    /// The references of `body`.
    pub(crate) fn of(body: &annotate::PartDoc) -> Self {
        let md = &body.md;
        let mut seen = BTreeSet::new();
        let mut out = String::new();
        for img in &md.images {
            if md.atoms.get(img.atom).map(|a| a.kind) != Some(AtomKind::Embed) {
                continue;
            }
            let dest = img.raw_dest.as_deref().unwrap_or(&img.dest);
            // `entry#anchor`: IDs hold no `#` or line break.
            let Some(r) = dest
                .strip_prefix("tx:")
                .filter(|_| annotate::tx_dest(dest).is_some())
            else {
                continue;
            };
            if seen.insert(r) {
                out.push_str(r);
                out.push('\n');
            }
        }
        Self(out)
    }

    /// `(entry ID, anchor)` of each reference, in document order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.lines().filter_map(|l| l.split_once('#'))
    }
}

/// An entry's former addresses, oldest first, kept as one string of lines:
/// a header can list many, and a string for each would cost several times
/// their bytes (04 M9, as for [`TxRefs`]). No address holds a line break.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Aliases(String);

impl Aliases {
    fn of(paths: &[model::EntryPath]) -> Self {
        let mut out = String::new();
        for p in paths {
            out.push_str(p.as_str());
            out.push('\n');
        }
        Self(out)
    }

    /// The addresses, oldest first.
    pub(crate) fn iter(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.0.lines()
    }
}

impl IndexedEntry {
    /// Parses one entry file (spec §1.2 steps 1–4): the envelope, then L2
    /// and L3 of each part through [`annotate::analyse_with_rest`], so
    /// titles hold no marker text. The envelope is read once, for the
    /// analysis and the index alike, and the source is moved in, not
    /// copied, so a snapshot's sources are held once (04 M9, DEC-24).
    pub(crate) fn parse(file: &str, path: EntryLocation, source: String) -> IndexedEntry {
        let (mut doc, rest) = annotate::analyse_with_rest(&source);
        let mut diagnostics: Vec<Diagnostic> = doc
            .diagnostics
            .iter()
            .filter(|d| INDEX_CODES.contains(&d.code.as_str()) || !annotate::is_rule_code(&d.code))
            .cloned()
            .collect();
        let title = doc
            .part(PartName::Title)
            .map(render::part_text)
            .unwrap_or_default();
        let subtitle = doc
            .part(PartName::Subtitle)
            .map(render::part_text)
            .filter(|s| !s.is_empty());
        let span_media = images(
            doc.parts
                .iter()
                .filter(|p| p.name != PartName::Notes)
                .map(|p| &p.md),
        );
        // An excerpt placed in the body shows its `copy` files, so the
        // publish view keeps them as it keeps images (spec §7.5, 04
        // M12(a); phase 10 decision, the user, 2026-12-15). A file is a
        // plain relative path (plan D5).
        let mut excerpt_media = Vec::new();
        if let Some(body) = doc.part(PartName::Body) {
            for img in &body.md.images {
                let capture = body
                    .md
                    .atoms
                    .get(img.atom)
                    .filter(|a| a.kind == AtomKind::Embed)
                    .and_then(|_| annotate::ex_dest(img.raw_dest.as_deref().unwrap_or(&img.dest)))
                    .and_then(|id| doc.captures.get(id));
                if let Some(c) = capture {
                    excerpt_media.extend(c.copies().map(str::to_owned));
                }
            }
        }
        let anchors = std::mem::take(&mut doc.anchors);
        let tx_refs = doc.part(PartName::Body).map(TxRefs::of).unwrap_or_default();
        let links = LinkRefs::of(
            (!path.in_drafts()).then(|| path.as_str()),
            doc.parts
                .iter()
                .map(|p| (p.clean(), &p.md))
                .chain(doc.notes.iter().map(|n| (n.content.as_str(), &n.md))),
        );
        let header = doc.header.take().or(rest.header);
        // The site layer checks these two, not the annotation layer (spec
        // §7.6).
        let (site_fields, wrong) = header.as_ref().map(Header::site_fields).unwrap_or_default();
        diagnostics.extend(wrong);
        // The analysis is dropped before the notes part is parsed again
        // whole, so the two are never in memory together (04 M9, DEC-24).
        drop(doc);
        let mut media = Vec::new();
        // An entry over the source cap has only its envelope read: its
        // parts aren't parsed, the notes included, and a published one
        // blocks the publish view (04 M9, M12(a); DEC-24).
        let oversized = annotate::source_too_big(source.len()).is_some();
        if header.is_some() && !oversized {
            // The notes part is read whole, as before phase 08, so an image
            // on a line that isn't a note definition still counts: the
            // publish view keeps every file a published entry names
            // (04 M12(a)). `references` and `excerpts` are TOML data. The
            // analysis has lexed it, and it is parsed again only if it holds
            // `![`: every image starts so, and the note profile's input adds
            // none. AN4 allows no image in a note, so a valid notes part is
            // parsed once, note by note, in the analysis (04 M9, DEC-24).
            let notes = rest
                .notes_clean
                .as_deref()
                .filter(|clean| clean.contains("!["))
                .map(|clean| markdown::parse(clean, Profile::Note));
            media = span_media;
            media.extend(images(notes.iter()));
            media.extend(excerpt_media);
        }
        let id = header.as_ref().and_then(|h| h.id.clone());
        if let Some(id) = &id {
            for d in &mut diagnostics {
                d.entry = Some(id.clone());
            }
        }
        IndexedEntry {
            file: file.to_owned(),
            path,
            header_json: header.as_ref().map(header_json),
            header,
            aliases: Aliases::of(&site_fields.aliases),
            moved_post: site_fields.moved_post,
            title,
            subtitle,
            media,
            anchors,
            tx_refs,
            links,
            diagnostics,
            source,
        }
    }

    /// The entry's ID, if its header has one.
    pub(crate) fn id(&self) -> Option<&str> {
        self.header.as_ref()?.id.as_ref().map(|id| id.as_str())
    }

    /// Whether the entry is a draft: its file is in `_source/_drafts/`,
    /// whatever its header says, or it has `draft = true` (D9, DEC-35;
    /// 04 M12(a)).
    pub(crate) fn is_draft(&self) -> bool {
        self.path.in_drafts() || self.header.as_ref().and_then(|h| h.draft) == Some(true)
    }

    /// The errors the publish view fails closed on (04 M12(a)): an
    /// envelope or header error, as the entry can't be trusted, and, unless
    /// the entry is a draft, `E-BUDGET`, as it can't be rendered and its
    /// media weren't read (DEC-24).
    pub(crate) fn blocking_errors(&self) -> impl Iterator<Item = &Diagnostic> {
        let published = !self.is_draft();
        self.diagnostics.iter().filter(move |d| {
            d.is_error()
                && (d.code == E_ENV
                    || d.code == E_HEADER_TYPE
                    || (published && d.code == annotate::E_BUDGET))
        })
    }

    /// The errors that keep the site from being published: the
    /// [`IndexedEntry::blocking_errors`] of an entry at an address. One in
    /// `_source/_drafts/` is a draft even when its header can't be read, so
    /// it holds up nothing (DEC-35).
    pub(crate) fn publish_blockers(&self) -> impl Iterator<Item = &Diagnostic> {
        let at_an_address = !self.path.in_drafts();
        self.blocking_errors().filter(move |_| at_an_address)
    }

    /// The entry as a query result (WIT `site.entry-summary`), its `url`
    /// relative to the page at logical path `page` (05 B9; DEC-21: from
    /// phase 12, page-relative).
    pub(crate) fn summary(&self, page: &str) -> Option<EntrySummary> {
        let h = self.header.as_ref()?;
        let id = h.id.as_ref()?;
        let path = self.path.as_str().to_owned();
        Some(EntrySummary {
            id: id.to_string(),
            url: crate::transclude::relative_url(page, &path),
            path,
            module: h.module.clone().unwrap_or_default(),
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            date: h.date.as_ref().map(json::rfc3339),
            tags: h.tags.clone().unwrap_or_default(),
            series: h.series.clone(),
            part: h.part.map(|p| match p {
                model::PartNumber::Integer(i) => i as f64,
                model::PartNumber::Float(f) => wit_f64(f),
            }),
        })
    }
}

/// The quiet NaN with a clear sign bit, which JavaScript engines keep.
const CANONICAL_NAN: f64 = f64::from_bits(0x7ff8_0000_0000_0000);

/// An f64 as it crosses the WIT boundary (`entry-summary.part`, the only
/// float in the WIT): every NaN becomes [`CANONICAL_NAN`]. Firefox and
/// WebKit don't keep a NaN's sign or payload in a JavaScript number, so a
/// `-nan` would reach the preview as `+nan` and differ from wasmtime (01
/// §3.6 item 4c; phase 15 CONFLICT B, user decision 2026-12-18). Inside
/// render-core the header keeps its value, so sorting is unchanged.
pub(crate) fn wit_f64(x: f64) -> f64 {
    if x.is_nan() { CANONICAL_NAN } else { x }
}

/// A module chain, child first: each manifest with its `(id, version)`
/// key in [`SiteIndex::manifests`].
pub(crate) type Chain<'s> = Vec<(&'s (String, String), &'s Manifest)>;

/// A manifest as parsed (later phases resolve module chains from these).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManifestEntry {
    pub parsed: Option<Manifest>,
    diagnostic: Option<Diagnostic>,
    /// Its assets by package-relative path (requirement M5; phase 13).
    pub assets: BTreeMap<String, FileMeta>,
}

/// The SiteIndex.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SiteIndex {
    pub profile: IndexProfile,
    /// The capability prefix of a `preview` snapshot, `/p/<cap>/` (phase
    /// 15; 01 §6.2, §7.5); `None` in every other profile.
    pub prefix: Option<String>,
    /// Entries by logical path.
    pub entries: BTreeMap<String, IndexedEntry>,
    pub config: Option<SiteConfig>,
    config_error: Option<Diagnostic>,
    pub lock: Option<ModulesLock>,
    lock_error: Option<Diagnostic>,
    pub manifests: BTreeMap<(String, String), ManifestEntry>,
    /// Every file under `_source/`.
    pub files: BTreeSet<String>,
    /// The metadata of the files that carry it (phase 13).
    pub meta: BTreeMap<String, FileMeta>,
    // Derived by `rebuild`.
    /// ID -> logical path of the entry that keeps it.
    by_id: BTreeMap<String, String>,
    /// Each entry `module` value -> its manifest folded with its ancestors'
    /// through the site lock (01 §2.4), or why it can't be.
    effective: BTreeMap<String, Result<EffectiveManifest, Box<Diagnostic>>>,
    diagnostics: Vec<FileDiagnostic>,
}

fn snapshot_error(message: impl Into<String>) -> Vec<Diagnostic> {
    vec![rc_error(E_SNAPSHOT, message)]
}

/// The most bytes a preview's capability prefix may have.
const MAX_PREFIX_BYTES: usize = 256;

/// A `preview` snapshot's capability prefix, checked (phase 15; 01 §6.2):
/// required there and refused elsewhere; a rooted path of one or more
/// segments of ASCII letters, digits, `-` and `_`, ending in `/`
/// (`/p/<cap>/`). It goes into URLs and the `<base>` element render-core
/// writes, so nothing else may be in it.
fn preview_prefix(
    profile: IndexProfile,
    prefix: Option<String>,
) -> Result<Option<String>, Vec<Diagnostic>> {
    match (profile, prefix) {
        (IndexProfile::Preview, Some(p)) => {
            let ok = p.len() <= MAX_PREFIX_BYTES
                && p.strip_prefix('/')
                    .and_then(|r| r.strip_suffix('/'))
                    .is_some_and(|r| {
                        r.split('/').all(|seg| {
                            !seg.is_empty()
                                && seg
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                        })
                    });
            if ok {
                Ok(Some(p))
            } else {
                Err(snapshot_error(
                    "the preview prefix must be a rooted path of letters, digits, - and _ \
                     segments ending in / (/p/<cap>/)",
                ))
            }
        }
        (IndexProfile::Preview, None) => Err(snapshot_error(
            "a preview snapshot needs its capability prefix",
        )),
        (_, Some(_)) => Err(snapshot_error(
            "only a preview snapshot has a capability prefix",
        )),
        (_, None) => Ok(None),
    }
}

/// Validates an entry file path: a safe path that maps to an entry.
fn entry_path(file: &str) -> Result<EntryLocation, Vec<Diagnostic>> {
    let safe =
        SafePath::parse(file).map_err(|e| snapshot_error(format!("entry path {file:?}: {e}")))?;
    EntryLocation::from_source_file(&safe)
        .map_err(|e| snapshot_error(format!("entry path {file:?}: {e}")))
}

/// Validates a file path: a safe path under `_source/`.
fn file_path(file: &str) -> Result<String, Vec<Diagnostic>> {
    let safe =
        SafePath::parse(file).map_err(|e| snapshot_error(format!("file path {file:?}: {e}")))?;
    if !safe.as_str().starts_with("_source/") {
        return Err(snapshot_error(format!(
            "file path {file:?} is not under _source/"
        )));
    }
    Ok(safe.as_str().to_owned())
}

fn parse_config(source: Option<&str>) -> (Option<SiteConfig>, Option<Diagnostic>) {
    match source {
        None => (None, None),
        Some(src) => match SiteConfig::parse(src) {
            Ok(c) => (Some(c), None),
            Err(e) => (None, Some(rc_error(E_SITE_FILE, e.to_string()))),
        },
    }
}

fn parse_lock(source: Option<&str>) -> (Option<ModulesLock>, Option<Diagnostic>) {
    match source {
        None => (None, None),
        Some(src) => match ModulesLock::parse(src) {
            Ok(l) => (Some(l), None),
            Err(e) => (None, Some(rc_error(E_SITE_FILE, e.to_string()))),
        },
    }
}

fn parse_manifest(
    id: &str,
    version: &str,
    source: &str,
    assets: BTreeMap<String, FileMeta>,
) -> ManifestEntry {
    let (parsed, diagnostic) = match Manifest::parse(source) {
        Ok(m) if m.module.id.to_string() == id && m.module.version.to_string() == version => {
            (Some(m), None)
        }
        Ok(m) => (
            None,
            Some(rc_error(
                E_SITE_FILE,
                format!(
                    "manifest listed as {id}@{version} declares {}@{}",
                    m.module.id, m.module.version
                ),
            )),
        ),
        Err(d) => (None, Some(d.with_origin(Origin::RenderCore))),
    };
    ManifestEntry {
        parsed,
        diagnostic,
        assets,
    }
}

impl SiteIndex {
    /// `snapshot.load` (01 §3.5).
    pub(crate) fn load(data: &[u8]) -> Result<SiteIndex, Vec<Diagnostic>> {
        let mut snap: Snapshot = serde_json::from_slice(data)
            .map_err(|e| snapshot_error(format!("the snapshot is not valid: {e}")))?;
        if snap.version != VERSION {
            return Err(snapshot_error(format!(
                "snapshot version {} is not supported (expected {VERSION})",
                snap.version
            )));
        }
        let mut entries = BTreeMap::new();
        let mut folded: BTreeMap<String, String> = BTreeMap::new();
        for e in std::mem::take(&mut snap.entries) {
            let path = entry_path(&e.path)?;
            let key = path.as_str().to_owned();
            if let Some(other) = folded.insert(path.folded(), key.clone()) {
                return Err(snapshot_error(format!(
                    "entry paths {other:?} and {key:?} are the same path (D3)"
                )));
            }
            entries.insert(key, IndexedEntry::parse(&e.path, path, e.source));
        }
        let (files, meta) = file_list(&snap.files)?;
        let mut manifests = BTreeMap::new();
        for m in snap.manifests {
            let key = (m.id.clone(), m.version.clone());
            if manifests.contains_key(&key) {
                return Err(snapshot_error(format!(
                    "manifest {}@{} is listed twice",
                    m.id, m.version
                )));
            }
            let assets = asset_list(&m.id, &m.version, &m.assets)?;
            manifests.insert(key, parse_manifest(&m.id, &m.version, &m.source, assets));
        }
        let prefix = preview_prefix(snap.profile, snap.prefix)?;
        let (config, config_error) = parse_config(snap.config.as_deref());
        let (lock, lock_error) = parse_lock(snap.lock.as_deref());
        let mut index = SiteIndex {
            profile: snap.profile,
            prefix,
            entries,
            config,
            config_error,
            lock,
            lock_error,
            manifests,
            files,
            meta,
            by_id: BTreeMap::new(),
            effective: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        index.rebuild();
        Ok(index)
    }

    /// `snapshot.apply-delta` (01 §3.5, §7.2). All or nothing: on an error
    /// the index is unchanged.
    pub(crate) fn apply(&mut self, data: &[u8]) -> Result<(), Vec<Diagnostic>> {
        let delta: Delta = serde_json::from_slice(data)
            .map_err(|e| snapshot_error(format!("the delta is not valid: {e}")))?;
        if delta.version != VERSION {
            return Err(snapshot_error(format!(
                "delta version {} is not supported (expected {VERSION})",
                delta.version
            )));
        }
        // Stage every change, checking it against the state as the earlier
        // ops leave it.
        let mut entry_ops: BTreeMap<String, Option<(String, EntryLocation, String)>> =
            BTreeMap::new();
        let mut folded: BTreeMap<String, String> = self
            .entries
            .values()
            .map(|e| (e.path.folded(), e.path.as_str().to_owned()))
            .collect();
        let mut config: Option<String> = None;
        let mut lock: Option<String> = None;
        type Staged = (String, BTreeMap<String, FileMeta>);
        let mut manifest_ops: BTreeMap<(String, String), Option<Staged>> = BTreeMap::new();
        let mut files: Option<Files> = None;
        for op in delta.ops {
            match op {
                Op::PutEntry { path, source } => {
                    let ep = entry_path(&path)?;
                    let key = ep.as_str().to_owned();
                    if let Some(other) = folded.get(&ep.folded())
                        && *other != key
                    {
                        return Err(snapshot_error(format!(
                            "entry paths {other:?} and {key:?} are the same path (D3)"
                        )));
                    }
                    folded.insert(ep.folded(), key.clone());
                    entry_ops.insert(key, Some((path, ep, source)));
                }
                Op::RemoveEntry { path } => {
                    let ep = entry_path(&path)?;
                    let key = ep.as_str().to_owned();
                    let exists = match entry_ops.get(&key) {
                        Some(staged) => staged.is_some(),
                        None => self.entries.contains_key(&key),
                    };
                    if !exists {
                        return Err(snapshot_error(format!(
                            "remove-entry: no entry at {path:?}"
                        )));
                    }
                    folded.remove(&ep.folded());
                    entry_ops.insert(key, None);
                }
                Op::PutConfig { source } => config = Some(source),
                Op::PutLock { source } => lock = Some(source),
                Op::PutManifest {
                    id,
                    version,
                    source,
                    assets,
                } => {
                    let assets = asset_list(&id, &version, &assets)?;
                    manifest_ops.insert((id, version), Some((source, assets)));
                }
                Op::RemoveManifest { id, version } => {
                    let key = (id, version);
                    let exists = match manifest_ops.get(&key) {
                        Some(staged) => staged.is_some(),
                        None => self.manifests.contains_key(&key),
                    };
                    if !exists {
                        return Err(snapshot_error(format!(
                            "remove-manifest: no manifest {}@{}",
                            key.0, key.1
                        )));
                    }
                    manifest_ops.insert(key, None);
                }
                Op::PutFiles { files: list } => {
                    files = Some(file_list(&list)?);
                }
            }
        }
        // Commit.
        for (key, op) in entry_ops {
            match op {
                Some((file, ep, source)) => {
                    let entry = IndexedEntry::parse(&file, ep, source);
                    self.entries.insert(key, entry);
                }
                None => {
                    self.entries.remove(&key);
                }
            }
        }
        if let Some(src) = config {
            (self.config, self.config_error) = parse_config(Some(&src));
        }
        if let Some(src) = lock {
            (self.lock, self.lock_error) = parse_lock(Some(&src));
        }
        for ((id, version), op) in manifest_ops {
            match op {
                Some((src, assets)) => {
                    let m = parse_manifest(&id, &version, &src, assets);
                    self.manifests.insert((id, version), m);
                }
                None => {
                    self.manifests.remove(&(id, version));
                }
            }
        }
        if let Some((set, meta)) = files {
            self.files = set;
            self.meta = meta;
        }
        self.rebuild();
        Ok(())
    }

    /// Rebuilds the derived maps and the diagnostics from the entries.
    fn rebuild(&mut self) {
        self.by_id.clear();
        self.effective = self
            .entries
            .values()
            .filter_map(|e| e.header.as_ref()?.module.clone())
            .collect::<BTreeSet<String>>()
            .into_iter()
            .map(|m| {
                let r = self.resolve(&m);
                (m, r)
            })
            .collect();
        self.diagnostics.clear();
        let site = |d: &Option<Diagnostic>, file: &str| {
            d.clone().map(|diagnostic| FileDiagnostic {
                file: Some(file.to_owned()),
                diagnostic,
            })
        };
        self.diagnostics
            .extend(site(&self.config_error, "_source/_site/config.toml"));
        self.diagnostics
            .extend(site(&self.lock_error, "_source/_site/modules.lock"));
        for ((id, version), m) in &self.manifests {
            if let Some(d) = &m.diagnostic {
                self.diagnostics.push(FileDiagnostic {
                    file: None,
                    diagnostic: {
                        let mut d = d.clone();
                        d.message = format!("{id}@{version}: {}", d.message);
                        d
                    },
                });
            }
        }
        // Entries at an address first: they keep their ID (DEC-35).
        let (drafts, posts): (Vec<_>, Vec<_>) =
            self.entries.iter().partition(|(_, e)| e.path.in_drafts());
        for (key, e) in posts.into_iter().chain(drafts) {
            for d in &e.diagnostics {
                self.diagnostics.push(FileDiagnostic {
                    file: Some(e.file.clone()),
                    diagnostic: d.clone(),
                });
            }
            let Some(id) = e.id() else { continue };
            match self.by_id.get(id) {
                None => {
                    self.by_id.insert(id.to_owned(), key.clone());
                }
                Some(first) => {
                    let first_file = self
                        .entries
                        .get(first)
                        .map_or_else(String::new, |f| f.file.clone());
                    let mut d = rc_error(
                        E_ENTRY_ID_DUP,
                        format!(
                            "entry ID '{id}' is already used by {first_file}; \
                             this entry is left out of the site index"
                        ),
                    )
                    .with_field("id");
                    d.entry = e.header.as_ref().and_then(|h| h.id.clone());
                    self.diagnostics.push(FileDiagnostic {
                        file: Some(e.file.clone()),
                        diagnostic: d,
                    });
                }
            }
        }
    }

    /// The folded manifest of the module `reference` names (`core.blog@1`):
    /// the lock's version of that id, which must have the major, then each
    /// parent at the lock's version, which must match the parent's range
    /// (01 §2.3, §2.4). A site uses one version per id, so the lock decides.
    fn resolve(&self, reference: &str) -> Result<EffectiveManifest, Box<Diagnostic>> {
        let fail = |m: String| Box::new(rc_error(E_ASSEMBLY_MODULE, m));
        let r =
            ModuleRef::parse(reference).map_err(|e| fail(format!("module {reference:?}: {e}")))?;
        let lock = self
            .lock
            .as_ref()
            .ok_or_else(|| fail(format!("{reference}: the site has no usable modules.lock")))?;
        let row = lock
            .get(&r.id)
            .ok_or_else(|| fail(format!("{reference}: {} isn't in modules.lock", r.id)))?;
        if row.version.major != r.major {
            return Err(fail(format!(
                "{reference}: modules.lock uses {} {}, another major version",
                r.id, row.version
            )));
        }
        let chain: Vec<&Manifest> = self
            .chain(reference, lock, row)?
            .into_iter()
            .map(|(_, m)| m)
            .collect();
        // Install checked these (01 §2.1), but a snapshot can be
        // hand-edited, and both reach the page: custom element names widen
        // the `module` sanitizer profile (04 M6), and added check ids name
        // probe files in the check plan (04 T7.8; phase 12 security review).
        for m in &chain {
            let id = &m.module.id;
            for element in m.libraries.iter().flat_map(|l| &l.custom_elements) {
                if !validate::custom_element_name_ok(element) {
                    return Err(fail(format!(
                        "{reference}: {id} declares {element:?}, which isn't a valid custom element name"
                    )));
                }
            }
            if let Some(check) = m.checks.add.iter().find(|c| !validate::check_id_ok(c)) {
                return Err(fail(format!(
                    "{reference}: {id} adds the check {check:?}, which isn't a check id"
                )));
            }
        }
        fold(&chain).map_err(|e| fail(format!("{reference}: {e}")))
    }

    /// The module `id` at the lock's version, then each parent at the
    /// lock's version, which must match the parent's range (01 §2.3,
    /// §2.4): the order of `module:` asset lookups (requirement M5; 01
    /// §2.4 "Assets": the child first, then its ancestors). Each with its
    /// `(id, version)` key in the snapshot's manifests.
    pub(crate) fn module_chain(&self, id: &str) -> Result<Chain<'_>, Box<Diagnostic>> {
        let fail = |m: String| Box::new(rc_error(E_ASSEMBLY_MODULE, m));
        let shown = crate::diag::shown_code(id);
        let mid = ModuleId::parse(id).map_err(|e| fail(format!("module {shown}: {e}")))?;
        let lock = self
            .lock
            .as_ref()
            .ok_or_else(|| fail(format!("{shown}: the site has no usable modules.lock")))?;
        let row = lock
            .get(&mid)
            .ok_or_else(|| fail(format!("{shown}: {mid} isn't in modules.lock")))?;
        self.chain(&mid.to_string(), lock, row)
    }

    /// The chain from the lock's `start` row up through its parents
    /// (01 §2.4), each a parsed manifest of the snapshot; `reference`
    /// names the chain in errors.
    fn chain<'s>(
        &'s self,
        reference: &str,
        lock: &ModulesLock,
        start: &LockRow,
    ) -> Result<Chain<'s>, Box<Diagnostic>> {
        let fail = |m: String| Box::new(rc_error(E_ASSEMBLY_MODULE, m));
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let (mut id, mut version) = (start.id.clone(), start.version.clone());
        loop {
            if !seen.insert(id.clone()) {
                return Err(fail(format!(
                    "{reference}: the parent chain has a cycle at {id}"
                )));
            }
            if chain.len() >= MAX_CHAIN_LEN {
                return Err(fail(format!(
                    "{reference}: the parent chain is longer than {MAX_CHAIN_LEN} modules"
                )));
            }
            let (key, m) = self
                .manifests
                .get_key_value(&(id.to_string(), version.to_string()))
                .and_then(|(k, m)| Some((k, m.parsed.as_ref()?)))
                .ok_or_else(|| {
                    fail(format!("{reference}: {id} {version} has no valid manifest"))
                })?;
            chain.push((key, m));
            let Some(parent) = &m.module.parent else {
                break;
            };
            let prow = lock.get(&parent.id).ok_or_else(|| {
                fail(format!(
                    "{reference}: {id}'s parent {} isn't in modules.lock",
                    parent.id
                ))
            })?;
            if !parent.version.matches(&prow.version) {
                return Err(fail(format!(
                    "{reference}: {id} needs its parent {} {}, but modules.lock uses {}",
                    parent.id, parent.version, prow.version
                )));
            }
            (id, version) = (parent.id.clone(), prow.version.clone());
        }
        Ok(chain)
    }

    /// The folded manifest of `e`'s module (01 §2.4), resolved when the
    /// snapshot loaded.
    pub(crate) fn effective(
        &self,
        e: &IndexedEntry,
    ) -> Result<&EffectiveManifest, Box<Diagnostic>> {
        let m = e
            .header
            .as_ref()
            .and_then(|h| h.module.as_deref())
            .ok_or_else(|| Box::new(rc_error(E_ASSEMBLY_MODULE, "the entry names no module")))?;
        match self.effective.get(m) {
            Some(Ok(f)) => Ok(f),
            Some(Err(d)) => Err(d.clone()),
            None => Err(Box::new(rc_error(
                E_ASSEMBLY_MODULE,
                format!("{m}: not resolved"),
            ))),
        }
    }

    /// The index's diagnostics: site files, then entries in path order,
    /// those in the drafts' folder last.
    pub(crate) fn diagnostics(&self) -> &[FileDiagnostic] {
        &self.diagnostics
    }

    /// Whether this entry is in the profile's view (DEC-14 D9).
    pub(crate) fn visible(&self, e: &IndexedEntry) -> bool {
        match self.profile {
            IndexProfile::Editor | IndexProfile::Preview => true,
            IndexProfile::Publish => e.blocking_errors().next().is_none() && !e.is_draft(),
        }
    }

    /// The entries that queries see: with an ID they keep, in the profile's
    /// view, in path order.
    pub(crate) fn queryable(&self) -> impl Iterator<Item = &IndexedEntry> {
        self.entries.iter().filter_map(|(key, e)| {
            let id = e.id()?;
            let keeps = self.by_id.get(id).is_some_and(|k| k == key);
            (keeps && self.visible(e)).then_some(e)
        })
    }

    /// The entry that holds `id`, if it is in the profile's view.
    pub(crate) fn by_id(&self, id: &str) -> Option<&IndexedEntry> {
        let key = self.by_id.get(id)?;
        self.entries.get(key).filter(|e| self.visible(e))
    }

    /// The entry that holds `id`, in the profile's view or not: a
    /// transclusion tells a draft from a missing entry (phase 11
    /// decision C), and the page being rendered is found by its ID.
    pub(crate) fn by_id_any(&self, id: &str) -> Option<&IndexedEntry> {
        self.entries.get(self.by_id.get(id)?)
    }

    /// The entries in the profile's view that depend on entry `id` (01
    /// §3.3, §5.1; TR6, DEC-35), each with how: first those whose body
    /// embeds `anchor`, or any of its anchors, in anchor then path order;
    /// then, without an `anchor`, those with a link that leads to it, once
    /// each, in path order: `entry:ID`, or an address on this site, a
    /// former one included. An entry's links to itself are left out. An
    /// entry is listed whether or not `id` exists, so a dangling reference
    /// is found too. A scan of every entry's references: asked before a
    /// rename, an unpublish or a delete.
    pub(crate) fn inbound<'s>(
        &'s self,
        id: &'s str,
        anchor: Option<&'s str>,
    ) -> Vec<(&'s IndexedEntry, InboundKind, Option<&'s str>)> {
        let visible = || self.entries.values().filter(|e| self.visible(e));
        let mut found: Vec<_> = visible()
            .flat_map(|e| {
                e.tx_refs
                    .iter()
                    .filter(move |(i, a)| *i == id && anchor.is_none_or(|x| x == *a))
                    .map(move |(_, a)| (e, InboundKind::Embed, Some(a)))
            })
            .collect();
        // Stable: entries stay in path order within an anchor.
        found.sort_by(|x, y| x.2.cmp(&y.2));
        if anchor.is_some() {
            return found;
        }
        let own = self.by_id_any(id);
        let addresses: BTreeSet<&str> = own
            .map(|e| crate::address::leading_to(self, e))
            .unwrap_or_default()
            .into_iter()
            .collect();
        let base = self.config.as_ref().map(|c| &c.url);
        found.extend(
            visible()
                .filter(|e| own.is_none_or(|own| own.file != e.file))
                .filter(|e| {
                    let page = (!e.path.in_drafts()).then(|| e.path.as_str());
                    e.links.lead_to(page, base, id, &addresses)
                })
                .map(|e| (e, InboundKind::Link, None)),
        );
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope;

    /// 01 §3.6 item 4c (phase 15 CONFLICT B): every NaN crosses the WIT as
    /// the one NaN all engines keep; other values pass unchanged.
    #[test]
    fn dec10_nan_parts_cross_the_wit_as_one_canonical_nan() {
        let negative = f64::from_bits(0xfff8_0000_0000_0000);
        let payload = f64::from_bits(0x7ff0_0000_0000_0001);
        for nan in [negative, payload, f64::NAN, -f64::NAN] {
            assert_eq!(wit_f64(nan).to_bits(), 0x7ff8_0000_0000_0000);
        }
        for x in [
            0.0,
            -0.0,
            2.5,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MIN_POSITIVE,
        ] {
            assert_eq!(wit_f64(x).to_bits(), x.to_bits());
        }
    }

    /// Indexes `source` as `_source/blog/e1.md`, and counts the envelope
    /// reads.
    fn index_one(source: &str) -> (IndexedEntry, usize) {
        let (e, reads, _) = index_counting(source);
        (e, reads)
    }

    /// [`index_one`], also counting the texts parsed in the note profile.
    fn index_counting(source: &str) -> (IndexedEntry, usize, usize) {
        let path = entry_path("_source/blog/e1.md").unwrap();
        let reads = envelope::READS.with(std::cell::Cell::get);
        let notes = markdown::NOTE_PARSES.with(std::cell::Cell::get);
        let e = IndexedEntry::parse("_source/blog/e1.md", path, source.to_owned());
        (
            e,
            envelope::READS.with(std::cell::Cell::get) - reads,
            markdown::NOTE_PARSES.with(std::cell::Cell::get) - notes,
        )
    }

    /// 04 M9 (DEC-24): a notes part without `![`, so without images (AN4
    /// allows none), is parsed once, note by note, in the analysis: the
    /// index doesn't parse it again whole.
    #[test]
    fn m9_index_parses_valid_notes_once() {
        let src = "::: title\nT\n:::\n::: body\n\
                   B []{ann-start=a}x[]{ann-end=a} []{ann-start=b}y[]{ann-end=b}\n:::\n\
                   ::: notes\n[^a]: One *note*!\n\n[^b]: Two [links](https://example.org).\n:::\n";
        let (e, reads, note_parses) = index_counting(src);
        assert_eq!((reads, note_parses), (1, 2));
        assert!(e.media.is_empty());
    }

    /// 04 M9, M12(a) (DEC-24): a notes part that holds `![` is still read
    /// whole, so an image on a line that isn't a note definition counts.
    #[test]
    fn m12_index_reads_notes_with_an_image_whole() {
        let src = "::: title\nT\n:::\n::: body\nB []{ann-start=a}x[]{ann-end=a}\n:::\n\
                   ::: notes\n[^a]: A note.\n\nStray ![s](stray.png)\n:::\n";
        let (e, reads, note_parses) = index_counting(src);
        assert_eq!((reads, note_parses), (1, 2));
        assert_eq!(e.media, ["stray.png"]);
    }

    /// 04 M9 (DEC-24): the index reads an entry's envelope once, for the
    /// analysis and its own header and notes alike, and still finds the
    /// header, the title and the media of the body and the notes.
    #[test]
    fn m9_index_reads_each_envelope_once() {
        let src = "+++\nid = \"e1\"\n+++\n::: title\nT\n:::\n::: body\n\
                   B ![b](body.png) []{ann-start=a}x[]{ann-end=a}\n:::\n\
                   ::: notes\n[^a]: See ![n](note.png).\n\n![m](more.png)\n:::\n";
        let (e, reads) = index_one(src);
        assert_eq!(reads, 1);
        assert_eq!(e.id(), Some("e1"));
        assert_eq!(e.title, "T");
        assert_eq!(e.media, ["body.png", "note.png", "more.png"]);
    }

    /// 04 M9 (DEC-35): the links an entry keeps for `inbound` are each held
    /// once, as written, without what can't lead to a page: never more bytes
    /// than the source has.
    #[test]
    fn m9_inbound_links_are_stored_once() {
        let src = "+++\nid = \"e1\"\n+++\n::: title\nT [a](entry:x)\n:::\n::: body\n\
                   [b](entry:x) [c](entry:x#s) [d](../b/) [e](../b/#t) [f](paper.pdf)\n\
                   [g](#here) [h](mailto:a@example.org) <https://example.org/p/>\n\
                   [i](https://example.org/p/) [j](entry:No) [k](../../../up/) [l](&#10;x)\n:::\n";
        let (e, _) = index_one(src);
        assert_eq!(
            e.links,
            LinkRefs::from_lines("entry:x\n../b/\nhttps://example.org/p/\n")
        );
    }

    /// 04 M9, M12(a) (DEC-24): with a BOM and CRLF line ends, the notes
    /// part the index keeps from the analysis is the same clean text, so
    /// its media are still found.
    #[test]
    fn m9_index_reads_a_crlf_entry_with_a_bom_once() {
        let src = "\u{feff}+++\r\nid = \"e1\"\r\n+++\r\n::: title\r\nT\r\n:::\r\n\
                   ::: body\r\nB []{ann-start=a}x[]{ann-end=a}\r\n:::\r\n\
                   ::: notes\r\n[^a]: See ![n](note.png).\r\n\r\n![m](more.png)\r\n:::\r\n";
        let (e, reads) = index_one(src);
        assert_eq!(reads, 1);
        assert_eq!(e.id(), Some("e1"));
        assert_eq!(e.title, "T");
        assert_eq!(e.media, ["note.png", "more.png"]);
    }

    /// 04 M9, M12(a) (DEC-24): an entry over the source cap is read once
    /// too, and keeps its header, so the publish view can fail closed on it
    /// or leave it local as a draft.
    #[test]
    fn m9_oversized_entry_reads_its_envelope_once() {
        let body = "x".repeat(annotate::MAX_SOURCE_BYTES);
        let src = format!(
            "+++\nid = \"e1\"\ndraft = true\n+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n"
        );
        let (e, reads) = index_one(&src);
        assert_eq!(reads, 1);
        assert_eq!(e.id(), Some("e1"));
        assert!(e.is_draft());
        assert!(e.media.is_empty());
        assert!(e.diagnostics.iter().any(|d| d.code == annotate::E_BUDGET));
    }
}

#[cfg(test)]
mod module_tests {
    use super::*;

    const ROOT: &str = "[module]\nid = \"t.root\"\nversion = \"1.2.0\"\nhost-api = \"^0.1\"\n\
        format = \"root/1\"\nrequires-js = true\n[renderer]\nwasm = \"renderer.wasm\"\n\
        sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\
        [slots]\nprovides = [\"aside\"]\n";
    const CHILD: &str = "[module]\nid = \"t.kid\"\nversion = \"0.3.1\"\n\
        parent = { id = \"t.root\", version = \"^1.1\" }\nhost-api = \"^0.1\"\nformat = \"kid/1\"\n";

    fn lock(rows: &[(&str, &str)]) -> String {
        let mut s = String::from("version = 1\n");
        for (id, v) in rows {
            s.push_str(&format!(
                "[[module]]\nid = \"{id}\"\nversion = \"{v}\"\nsha256 = \"{}\"\nsource = \"package\"\n",
                "0".repeat(64)
            ));
        }
        s
    }

    fn index(lock_src: Option<String>, module: &str) -> SiteIndex {
        let entry = format!(
            "+++\nid = \"e\"\nmodule = \"{module}\"\n+++\n::: title\nT\n:::\n::: body\nB\n:::\n"
        );
        let snap = serde_json::json!({
            "version": 1, "profile": "publish", "config": null, "lock": lock_src,
            "manifests": [
                {"id": "t.root", "version": "1.2.0", "source": ROOT},
                {"id": "t.kid", "version": "0.3.1", "source": CHILD},
            ],
            "files": [], "entries": [{"path": "_source/e.md", "source": entry}],
        });
        let data = serde_json::to_vec(&snap).unwrap_or_default();
        let index = SiteIndex::load(&data);
        assert!(index.is_ok(), "{index:?}");
        index.unwrap_or_else(|_| unreachable!())
    }

    fn effective(i: &SiteIndex) -> Result<&EffectiveManifest, Box<Diagnostic>> {
        let e = i.entries.get("e").expect("the entry");
        i.effective(e)
    }

    /// 01 §2.4 (phase 12): an entry's module resolves through the lock to
    /// its chain, and the fold carries the ancestors' slots and JS need.
    #[test]
    fn a5_entry_module_folds_through_the_lock() {
        let i = index(
            Some(lock(&[("t.kid", "0.3.1"), ("t.root", "1.2.0")])),
            "t.kid@0",
        );
        let f = effective(&i).expect("resolves");
        let chain: Vec<&str> = f.chain.iter().map(|m| m.as_str()).collect();
        assert_eq!(chain, ["t.kid", "t.root"]);
        assert!(f.requires_js);
        assert_eq!(f.slots_provided, ["aside"]);
    }

    /// 04 M6, T7.8 (phase 12 security review): install checked custom
    /// element names and added check ids, but a snapshot can be hand-edited,
    /// so resolution checks them again: one would widen the sanitizer's
    /// profile, the other names a probe file in the check plan.
    #[test]
    fn m6_chain_names_checked_again() {
        for (extra, want) in [
            (
                "[[libraries]]\nname = \"w\"\nscript = \"w.js\"\ncustom-elements = [\"script\"]\n",
                "isn't a valid custom element name",
            ),
            ("[checks]\nadd = [\"../probe\"]\n", "isn't a check id"),
        ] {
            let entry = "+++\nid = \"e\"\nmodule = \"t.root@1\"\n+++\n::: title\nT\n:::\n\
                         ::: body\nB\n:::\n";
            let snap = serde_json::json!({
                "version": 1, "profile": "publish", "config": null,
                "lock": lock(&[("t.root", "1.2.0")]),
                "manifests": [{"id": "t.root", "version": "1.2.0", "source": format!("{ROOT}{extra}")}],
                "files": [], "entries": [{"path": "_source/e.md", "source": entry}],
            });
            let i = SiteIndex::load(&serde_json::to_vec(&snap).unwrap_or_default());
            assert!(i.is_ok(), "{i:?}");
            let i = i.unwrap_or_else(|_| unreachable!());
            let d = effective(&i).expect_err(want);
            assert_eq!(d.code, E_ASSEMBLY_MODULE);
            assert!(d.message.contains(want), "{}", d.message);
        }
    }

    /// Each way resolution fails gives `E-ASSEMBLY-MODULE` with the reason.
    #[test]
    fn a5_unresolvable_modules_are_errors() {
        let cases = [
            (None, "t.kid@0", "no usable modules.lock"),
            (
                Some(lock(&[("t.root", "1.2.0")])),
                "t.kid@0",
                "isn't in modules.lock",
            ),
            (
                Some(lock(&[("t.kid", "0.3.1"), ("t.root", "1.2.0")])),
                "t.kid@1",
                "another major",
            ),
            (
                Some(lock(&[("t.kid", "0.3.1")])),
                "t.kid@0",
                "parent t.root isn't in",
            ),
            (
                Some(lock(&[("t.kid", "0.3.1"), ("t.root", "1.0.0")])),
                "t.kid@0",
                "needs its parent",
            ),
            (
                Some(lock(&[("t.kid", "0.3.2"), ("t.root", "1.2.0")])),
                "t.kid@0",
                "no valid manifest",
            ),
            (Some(lock(&[])), "nope", "module \"nope\""),
        ];
        for (l, m, want) in cases {
            let i = index(l, m);
            let d = effective(&i).expect_err(m);
            assert_eq!(d.code, E_ASSEMBLY_MODULE);
            assert!(d.message.contains(want), "{m}: {}", d.message);
        }
    }
}

#[cfg(test)]
mod meta_tests {
    use super::*;
    use serde_json::{Value, json};

    const ROOT: &str = "[module]\nid = \"t.root\"\nversion = \"1.2.0\"\nhost-api = \"^0.1\"\n\
        format = \"root/1\"\n[renderer]\nwasm = \"renderer.wasm\"\n\
        sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n";

    fn load(files: Value, assets: Value) -> Result<SiteIndex, Vec<Diagnostic>> {
        let snap = json!({
            "version": 1, "profile": "publish", "files": files,
            "manifests": [{"id": "t.root", "version": "1.2.0", "source": ROOT, "assets": assets}],
        });
        SiteIndex::load(&serde_json::to_vec(&snap).unwrap_or_default())
    }

    fn png(path: &str) -> Value {
        json!({"path": path, "bytes": 12345, "mime": "image/png", "width": 800, "height": 600})
    }

    /// `png(path)` with `extra`'s fields set.
    fn png_with(path: &str, extra: Value) -> Value {
        let mut v = png(path);
        if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        v
    }

    fn manifest(i: &SiteIndex) -> &ManifestEntry {
        i.manifests
            .get(&("t.root".to_owned(), "1.2.0".to_owned()))
            .expect("manifest")
    }

    /// R7, 01 §3.4 (phase 13): a `files` item is a path or an object with
    /// the file's metadata; both are files, only the object has metadata.
    #[test]
    fn r7_file_items_carry_metadata() {
        let i = load(
            json!([
                "_source/_site/config.toml",
                png("_source/blog/fig.png"),
                {"path": "_source/blog/a.pdf", "bytes": 9, "mime": "application/pdf"}
            ]),
            json!([]),
        )
        .expect("loads");
        assert_eq!(
            i.files.iter().map(String::as_str).collect::<Vec<_>>(),
            [
                "_source/_site/config.toml",
                "_source/blog/a.pdf",
                "_source/blog/fig.png"
            ]
        );
        let fig = i.meta.get("_source/blog/fig.png").expect("metadata");
        assert_eq!((fig.bytes, fig.mime.as_str()), (12345, "image/png"));
        assert_eq!(fig.size(), Some((800, 600)));
        let pdf = i.meta.get("_source/blog/a.pdf").expect("metadata");
        assert_eq!((pdf.width, pdf.height, pdf.size()), (None, None, None));
        assert!(!i.meta.contains_key("_source/_site/config.toml"));
        // A zero dimension is no size for an `<img>`.
        let i = load(
            json!([png_with("_source/z.png", json!({"width": 0}))]),
            json!([]),
        )
        .expect("loads");
        assert_eq!(i.meta.get("_source/z.png").and_then(FileMeta::size), None);
    }

    /// DEC-14 D6 (phase 15): a file item may carry its bytes' sha256, which
    /// the preview names a medium by; the index keeps it.
    #[test]
    fn d6_file_items_carry_sha256() {
        let h = "ab".repeat(32);
        let i = load(
            json!([png_with("_source/blog/fig.png", json!({ "sha256": h }))]),
            json!([]),
        )
        .expect("loads");
        let fig = i.meta.get("_source/blog/fig.png").expect("metadata");
        assert_eq!(fig.sha256.as_deref(), Some(h.as_str()));
        let i = load(json!([png("_source/blog/fig.png")]), json!([])).expect("loads");
        assert_eq!(
            i.meta.get("_source/blog/fig.png").expect("metadata").sha256,
            None
        );
    }

    /// Requirement M5, 04 M8 (phase 13): a manifest's assets are
    /// package-relative safe paths with metadata.
    #[test]
    fn m5_manifest_assets_load() {
        let i = load(json!([]), json!([png("icons/rss.png")])).expect("loads");
        assert_eq!(
            manifest(&i)
                .assets
                .get("icons/rss.png")
                .and_then(FileMeta::size),
            Some((800, 600))
        );
    }

    /// 04 M8, M9 (phase 13): the snapshot refuses metadata it can't trust:
    /// unknown fields, a missing size, a media type that isn't a bare
    /// `type/subtype`, a sha256 that isn't lowercase hex (phase 15), a
    /// negative dimension, an unsafe asset path, and one path with two
    /// different metadata.
    #[test]
    fn m8_bad_metadata_is_refused() {
        let none = json!([]);
        let cases = [
            (
                json!([png_with("_source/a.png", json!({"colour": "red"}))]),
                none.clone(),
                "colour",
            ),
            (
                json!([{"path": "_source/a.png", "mime": "image/png"}]),
                none.clone(),
                "bytes",
            ),
            (
                json!([png_with("_source/a.png", json!({"mime": "image/png; x=1"}))]),
                none.clone(),
                "media type",
            ),
            (
                json!([png_with("_source/a.png", json!({"mime": "png"}))]),
                none.clone(),
                "media type",
            ),
            (
                json!([png_with("_source/a.png", json!({"width": -1}))]),
                none.clone(),
                "-1",
            ),
            (
                json!([png_with(
                    "_source/a.png",
                    json!({"sha256": "AB".repeat(32)})
                )]),
                none.clone(),
                "lowercase hex",
            ),
            (
                json!([png_with("_source/a.png", json!({"sha256": "ab"}))]),
                none.clone(),
                "lowercase hex",
            ),
            (json!([42]), none.clone(), "a path, or an object"),
            (json!([png("/abs.png")]), none.clone(), "file path"),
            (none.clone(), json!([png("../x.png")]), "asset path"),
            (none.clone(), json!([png("/x.png")]), "asset path"),
            (none.clone(), json!(["x.png"]), "invalid type"),
            (
                json!([
                    png("_source/a.png"),
                    png_with("_source/a.png", json!({"bytes": 1}))
                ]),
                none.clone(),
                "listed twice",
            ),
            (
                json!(["_source/a.png", png("_source/a.png")]),
                none.clone(),
                "listed twice",
            ),
            (
                none.clone(),
                json!([png("a.png"), png_with("a.png", json!({"bytes": 2}))]),
                "listed twice",
            ),
        ];
        for (files, assets, want) in cases {
            let e = load(files.clone(), assets.clone()).expect_err(want);
            assert_eq!(e[0].code, E_SNAPSHOT, "{files} {assets}");
            assert!(e[0].message.contains(want), "{want}: {}", e[0].message);
        }
        // The same listing twice is one file, as before metadata.
        let i = load(json!([png("_source/a.png"), png("_source/a.png")]), none).expect("loads");
        assert_eq!(i.files.len(), 1);
    }

    /// 05 S1 (phase 13): `put-files` and `put-manifest` carry metadata and
    /// assets, and the delta leaves the state a full load of the result
    /// gives; a refused item changes nothing.
    #[test]
    fn s1_metadata_delta_equals_reload() {
        let before = load(json!(["_source/a.png"]), json!([])).expect("loads");
        let after = load(
            json!([png("_source/a.png"), "_source/b.txt"]),
            json!([png("icons/rss.png")]),
        )
        .expect("loads");
        let delta = json!({"version": 1, "ops": [
            {"op": "put-files", "files": [png("_source/a.png"), "_source/b.txt"]},
            {"op": "put-manifest", "id": "t.root", "version": "1.2.0", "source": ROOT,
             "assets": [png("icons/rss.png")]},
        ]});
        let mut i = before.clone();
        i.apply(&serde_json::to_vec(&delta).unwrap_or_default())
            .expect("applies");
        assert_eq!(i, after);
        let bad = json!({"version": 1, "ops": [
            {"op": "put-files", "files": []},
            {"op": "put-manifest", "id": "t.root", "version": "1.2.0", "source": ROOT,
             "assets": [png("../x.png")]},
        ]});
        assert!(
            i.apply(&serde_json::to_vec(&bad).unwrap_or_default())
                .is_err()
        );
        assert_eq!(i, after);
        // A manifest put without assets has none.
        let bare = json!({"version": 1, "ops": [
            {"op": "put-manifest", "id": "t.root", "version": "1.2.0", "source": ROOT},
        ]});
        i.apply(&serde_json::to_vec(&bare).unwrap_or_default())
            .expect("applies");
        assert!(manifest(&i).assets.is_empty());
        assert_ne!(i, after);
    }
}
