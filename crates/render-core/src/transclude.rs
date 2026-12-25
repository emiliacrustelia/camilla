//! Same-site transclusion (TR1–TR6; spec §7.1, §7.2; 01 §3.3, §5.1).
//!
//! - [`hash`]: the fallback copy's `data-tx-hash` and `fragments.json`'s
//!   `hash` (TR5).
//! - [`relative_url`]: `data-tx-src`, the source page relative to the
//!   embedding page (05 B9; 04 M7 prep).
//! - [`Site`]: resolves `tx:ENTRY#ANCHOR` against the loaded SiteIndex
//!   (spec §7.2; phase 11 decisions B, C, G): the source anchor's fragment
//!   ([`crate::render::fragment_html`]) with its hash, or the TR2 message
//!   and `W-TX-MISSING`.
//!
//! Sources are entry IDs only, so a copy always comes from this site
//! (TR4). A source is missing when no entry has its ID, when the entry has
//! no such anchor, when it is a draft (its page won't be published; phase
//! 11 decision C), or when it has errors (its page can't be built). In the
//! publish profile neither the message nor `W-TX-MISSING` says that a
//! source is a draft (DEC-14 D9, T4.7).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::rc::Rc;

use model::{CitationStyle, Diagnostic, Origin};
use sha2::{Digest, Sha256};

use crate::annotate::{self, Doc};
use crate::envelope::PartName;
use crate::index::{IndexedEntry, SiteIndex};
use crate::links::{Links, PageLinks};
use crate::render::{self, Embeds, esc};
use crate::sanitize;
use crate::snapshot::IndexProfile;

/// A transclusion's source entry or anchor is missing (spec §7.2, TR2).
pub const W_TX_MISSING: &str = "W-TX-MISSING";

/// The TR2 message's words (phase 11 decision H: placeholder wording
/// until the design gives the copy). A missing entry, and in the publish
/// profile any source without a copy.
pub const MISSING_TEXT: &str = "This passage is no longer available.";
/// A missing anchor in an entry whose page still exists; the link to that
/// page follows.
pub const MISSING_ANCHOR_TEXT: &str = "This passage is no longer on";
/// The link's text after [`MISSING_ANCHOR_TEXT`].
pub const MISSING_ANCHOR_LINK: &str = "its page";
/// A draft source, in the editor.
pub const DRAFT_TEXT: &str = "This passage is from a draft, which won't be published.";
/// A source with errors, in the editor.
pub const ERRORS_TEXT: &str = "This passage can't be shown: its page has errors.";
/// An anchor whose copy can't be made, in the editor (its citations or its
/// raw HTML are over a limit).
pub const COPY_TEXT: &str = "This passage can't be shown.";

/// The most bytes of fragment HTML kept during one top-level call (04 M9;
/// phase 11 decision G); past it, fragments are rendered again.
pub const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;

/// The hash of a fragment (spec §7.2, TR5; phase 11 decision A, approved
/// 2026-12-16): `sha256-` and the lowercase hex SHA-256 of its HTML's UTF-8
/// bytes. `tx-refresh.js` swaps a copy only when the hashes differ.
pub fn hash(html: &str) -> String {
    let digest = Sha256::digest(html.as_bytes());
    let mut out = String::with_capacity(7 + 2 * digest.len());
    out.push_str("sha256-");
    for b in digest.iter() {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// The URL of page `to` relative to page `from` (05 B9, 04 M7 prep), both
/// logical entry paths (`blog/on-margins`, `""` for the root): an entry's
/// page is the folder `<path>/`, so `blog/a` to `blog/on-margins` is
/// `../on-margins/`, the root to `blog/a` is `blog/a/`, `blog/a` to the
/// root is `../../`, and a page to itself is `./`. Entry path segments hold
/// only letters, digits, `-` and `_` (D3), so the result never has a scheme
/// or an authority and always stays on this site.
pub fn relative_url(from: &str, to: &str) -> String {
    let from: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<&str> = to.split('/').filter(|s| !s.is_empty()).collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = String::new();
    for _ in common..from.len() {
        out.push_str("../");
    }
    for seg in to.get(common..).unwrap_or_default() {
        out.push_str(seg);
        out.push('/');
    }
    if out.is_empty() {
        out.push_str("./");
    }
    out
}

#[cfg(test)]
thread_local! {
    /// How many source entries this thread has analysed for copies: a
    /// render analyses each source once (04 M9). Test builds only.
    static ANALYSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Why a source has no copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// No entry has the ID.
    Entry,
    /// The entry has no such anchor.
    Anchor,
    /// The entry is a draft.
    Draft,
    /// The entry has errors.
    Errors,
    /// The anchor's copy couldn't be made.
    Copy,
}

/// A copy: the source page and the fragment.
#[derive(Debug, Clone)]
struct Found {
    /// The source entry's logical path.
    path: String,
    /// The source entry's file, whose media size the copy's pictures.
    file: Rc<str>,
    html: Rc<str>,
    hash: Rc<str>,
}

/// Fragments rendered during one top-level call (phase 11 decision G;
/// [`crate::RenderCore`] empties it when a call starts and ends): the last
/// source entry analysed, the copies found, up to [`MAX_CACHE_BYTES`] of
/// HTML, and the sources whose analysis has errors. Missing entries and
/// anchors aren't kept, so a module can't grow it with names that don't
/// exist; the sources with errors are entries of the snapshot (04 M9).
#[derive(Debug, Default)]
pub(crate) struct Cache {
    doc: Option<(String, Rc<Doc>)>,
    copies: BTreeMap<(String, String), Found>,
    bytes: usize,
    /// A copy didn't fit.
    full: bool,
    /// Paths of sources with no copy because of errors found only when
    /// analysed, so each is analysed once.
    broken: BTreeSet<String>,
    /// `(source path, anchor)` of copies that couldn't be made: their TR2
    /// message is short, so the page's output budget wouldn't stop a page
    /// that repeats them. Only anchors that exist get here.
    failed: BTreeSet<(String, String)>,
}

impl Cache {
    /// Forgets everything (a new call, a new snapshot).
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What one transclusion gives.
#[derive(Debug, Clone)]
pub(crate) struct Resolved {
    /// The attributes after `data-tx-anchor`: `data-tx-src` when the
    /// source page will exist, `data-tx-hash` with a copy.
    pub attrs: String,
    /// The children of `div.tx`: the copy, or the TR2 message.
    pub children: String,
    /// `W-TX-MISSING` when there is no copy.
    pub missing: Option<Diagnostic>,
}

/// The site as transclusions see it during one call: the index, the
/// citation style, the embedding page, the call's cache, and the
/// `W-TX-MISSING` diagnostics of body embeds; and the page's links (spec
/// §7.9).
#[derive(Debug)]
pub(crate) struct Site<'a> {
    index: &'a SiteIndex,
    style: CitationStyle,
    /// The embedding page's logical path (`""` for the root).
    page: String,
    /// The embedding entry's file, whose media size its pictures (R7).
    file: Option<String>,
    cache: &'a RefCell<Cache>,
    notes: RefCell<Vec<Diagnostic>>,
    links: PageLinks<'a>,
}

impl<'a> Site<'a> {
    /// The site for a call that renders the page of the entry with ID
    /// `page` (the root when unknown).
    pub(crate) fn new(
        index: &'a SiteIndex,
        style: CitationStyle,
        page: Option<&str>,
        cache: &'a RefCell<Cache>,
    ) -> Self {
        let entry = page.and_then(|id| index.by_id_any(id));
        Self {
            index,
            style,
            page: entry
                .map(|e| e.path.as_str().to_owned())
                .unwrap_or_default(),
            file: entry.map(|e| e.file.clone()),
            cache,
            notes: RefCell::new(Vec::new()),
            links: PageLinks::new(index, entry),
        }
    }

    /// The `W-TX-MISSING` diagnostics of the body embeds written so far,
    /// then the `W-LINK-MISSING` ones of the page's links.
    pub(crate) fn take_notes(&self) -> Vec<Diagnostic> {
        let mut notes = self.notes.take();
        notes.extend(self.links.take_notes());
        notes
    }

    /// Resolves `tx:entry#anchor` (spec §7.2). The copy's pictures point
    /// at the source page's files, and its links to other pages lead where
    /// they do there ([`sanitize::rebase_copy`]; phase 13 decision E, spec
    /// §7.9); `data-tx-hash` stays the hash of the copy as
    /// `fragments.json` holds it, before that rewrite (TR5).
    pub(crate) fn resolve(&self, entry: &str, anchor: &str) -> Resolved {
        let found = self.copy(entry, anchor).and_then(|c| {
            let src = relative_url(&self.page, &c.path);
            let source = self.index.by_id_any(entry);
            let children = if c.html.contains("<img") || c.html.contains("<a ") {
                let size = |s: &str| crate::assets::media_size(self.index, &c.file, s);
                let links = source.map(|e| self.links.copy_of(e));
                let page = |href: &str| links.as_ref().is_some_and(|l| l.leads_to_page(href));
                sanitize::rebase_copy(&c.html, &src, &size, &page)
                    .map_err(|_| (Why::Copy, source))?
            } else {
                c.html.to_string()
            };
            Ok((src, children, c.hash))
        });
        match found {
            Ok((src, children, hash)) => Resolved {
                attrs: format!(" data-tx-src=\"{}\" data-tx-hash=\"{hash}\"", esc(&src)),
                children,
                missing: None,
            },
            Err((why, source)) => self.missing(entry, anchor, why, source),
        }
    }

    fn missing(
        &self,
        entry: &str,
        anchor: &str,
        why: Why,
        source: Option<&IndexedEntry>,
    ) -> Resolved {
        let publish = self.index.profile == IndexProfile::Publish;
        // The source page will exist: the message links to it.
        let link = (why == Why::Anchor)
            .then_some(source)
            .flatten()
            .map(|e| relative_url(&self.page, e.path.as_str()));
        let text = match (why, &link) {
            (Why::Anchor, Some(url)) => format!(
                "{MISSING_ANCHOR_TEXT} <a href=\"{}\">{MISSING_ANCHOR_LINK}</a>.",
                esc(url)
            ),
            (Why::Draft, _) if !publish => DRAFT_TEXT.to_owned(),
            (Why::Errors, _) if !publish => ERRORS_TEXT.to_owned(),
            (Why::Copy, _) if !publish => COPY_TEXT.to_owned(),
            _ => MISSING_TEXT.to_owned(),
        };
        // Plain text; `entry` and `anchor` passed `tx_dest`'s ID checks.
        let message = match why {
            Why::Anchor => format!("entry '{entry}' has no anchor '{anchor}'"),
            // A build's diagnostics may reach a public report: one message
            // for every other case, so none tells a draft from a missing
            // entry (T4.7).
            _ if publish => format!("tx:{entry}#{anchor} has no copy on the published site"),
            Why::Entry => format!("no entry has the ID in tx:{entry}#{anchor}"),
            Why::Copy => format!(
                "the copy of tx:{entry}#{anchor} can't be made: its citations or raw HTML are \
                 over a limit"
            ),
            Why::Draft => format!(
                "entry '{entry}' is a draft, so tx:{entry}#{anchor} has no copy on the \
                 published site"
            ),
            Why::Errors => {
                format!("entry '{entry}' has errors, so tx:{entry}#{anchor} has no copy")
            }
        };
        Resolved {
            attrs: link
                .map(|url| format!(" data-tx-src=\"{}\"", esc(&url)))
                .unwrap_or_default(),
            children: format!("<p class=\"tx-missing\" role=\"note\">{text}</p>"),
            missing: Some(
                Diagnostic::warning(W_TX_MISSING, message).with_origin(Origin::RenderCore),
            ),
        }
    }

    /// The copy of `entry`'s `anchor`, or why there is none and the source
    /// entry, if any.
    fn copy(&self, entry: &str, anchor: &str) -> Result<Found, (Why, Option<&'a IndexedEntry>)> {
        let key = (entry.to_owned(), anchor.to_owned());
        if let Some(c) = self.cache.borrow().copies.get(&key) {
            return Ok(c.clone());
        }
        let index = self.index;
        let Some(e) = index.by_id_any(entry) else {
            return Err((Why::Entry, None));
        };
        if e.is_draft() {
            return Err((Why::Draft, Some(e)));
        }
        if !index.visible(e) || e.blocking_errors().next().is_some() {
            return Err((Why::Errors, Some(e)));
        }
        if !e.anchors.contains_key(anchor) {
            return Err((Why::Anchor, Some(e)));
        }
        if self.cache.borrow().broken.contains(e.path.as_str()) {
            return Err((Why::Errors, Some(e)));
        }
        let failed = (e.path.as_str().to_owned(), anchor.to_owned());
        if self.cache.borrow().failed.contains(&failed) {
            return Err((Why::Copy, Some(e)));
        }
        let doc = self.doc(e);
        if doc.has_errors() {
            self.cache
                .borrow_mut()
                .broken
                .insert(e.path.as_str().to_owned());
            return Err((Why::Errors, Some(e)));
        }
        // A per-anchor failure (a citation or sanitizer limit) leaves the
        // source's other anchors alone.
        let links = self.links.copy_of(e);
        let html = match render::fragment_html(&doc, anchor, self.style, Some(&links)) {
            Ok(Some(html)) => html,
            Ok(None) => return Err((Why::Anchor, Some(e))),
            Err(_) => {
                self.cache.borrow_mut().failed.insert(failed);
                return Err((Why::Copy, Some(e)));
            }
        };
        let c = Found {
            path: e.path.as_str().to_owned(),
            file: e.file.as_str().into(),
            hash: hash(&html).into(),
            html: html.into(),
        };
        let mut cache = self.cache.borrow_mut();
        let bytes = cache.bytes.saturating_add(c.html.len());
        if bytes <= MAX_CACHE_BYTES {
            cache.bytes = bytes;
            cache.copies.insert(key, c.clone());
        } else {
            cache.full = true;
        }
        Ok(c)
    }

    /// Finds the copies of `refs` source by source, so that each source
    /// entry is analysed once however a page's embeds alternate between
    /// sources (04 M9; phase 11 decision G: 200 embeds alternating between
    /// two sources of 1 MiB took 9 s in wasm without it, 1,000 passed the
    /// deadline). Stops once the cache is full; the rest are found as they
    /// are written.
    fn prefetch(&self, refs: &crate::index::TxRefs) {
        let mut by_entry: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (entry, anchor) in refs.iter() {
            by_entry.entry(entry).or_default().push(anchor);
        }
        for (entry, anchors) in by_entry {
            for anchor in anchors {
                if self.cache.borrow().full {
                    return;
                }
                let _ = self.copy(entry, anchor);
            }
        }
    }

    /// The source entry's analysis, kept for the next embed of the same
    /// entry.
    fn doc(&self, e: &IndexedEntry) -> Rc<Doc> {
        let path = e.path.as_str();
        if let Some((p, doc)) = &self.cache.borrow().doc
            && p == path
        {
            return Rc::clone(doc);
        }
        #[cfg(test)]
        ANALYSES.with(|n| n.set(n.get() + 1));
        let doc = Rc::new(annotate::analyse(&e.source));
        self.cache.borrow_mut().doc = Some((path.to_owned(), Rc::clone(&doc)));
        doc
    }

    /// `transclusion.embed` (01 §4.1; TR5): `div.tx` with the copy, or with
    /// the TR2 message and `W-TX-MISSING`.
    pub(crate) fn embed(&self, entry: &str, anchor: &str) -> (String, Option<Diagnostic>) {
        let r = self.resolve(entry, anchor);
        (
            format!(
                "<div class=\"tx\" data-tx-entry=\"{}\" data-tx-anchor=\"{}\"{}>{}</div>",
                esc(entry),
                esc(anchor),
                r.attrs,
                r.children
            ),
            r.missing,
        )
    }
}

impl Embeds for Site<'_> {
    fn prepare(&self, doc: &Doc) {
        if let Some(body) = doc.part(PartName::Body) {
            self.prefetch(&crate::index::TxRefs::of(body));
        }
    }

    fn complete(&self, entry: &str, anchor: &str) -> (String, String) {
        let r = self.resolve(entry, anchor);
        if let Some(d) = r.missing {
            self.notes
                .borrow_mut()
                .push(d.with_part(PartName::Body.as_str()));
        }
        (r.attrs, r.children)
    }

    fn image_size(&self, src: &str) -> Option<(u32, u32)> {
        crate::assets::media_size(self.index, self.file.as_deref()?, src)
    }

    fn links(&self) -> Option<&dyn Links> {
        Some(&self.links)
    }
}

/// `fragments.json` for an analysed entry (spec §7.2; TR5): each anchor's
/// `{hash, html}`, keys in order, or `None` for an entry without anchors.
/// `doc` must have no errors; `links` are its page's (spec §7.9). Anchors
/// may overlap, so the file is capped
/// like `main` and each aux file (01 §4.3; 04 M9): past
/// [`annotate::MAX_MAIN_BYTES`], counted as the fragments are made, it is
/// `E-BUDGET`.
pub(crate) fn fragments_json(
    doc: &Doc,
    style: CitationStyle,
    links: &PageLinks<'_>,
) -> Result<Option<String>, Vec<Diagnostic>> {
    if doc.anchors.is_empty() {
        return Ok(None);
    }
    let over = || {
        vec![crate::diag::rc_error(
            annotate::E_BUDGET,
            format!(
                "fragments.json would be over {} MiB; anchors over the same text count each time",
                annotate::MAX_MAIN_BYTES / (1024 * 1024)
            ),
        )]
    };
    let mut bytes = 0usize;
    let mut map = serde_json::Map::new();
    for id in doc.anchors.keys() {
        let at = |mut d: Diagnostic| {
            d.message = format!("anchor '{id}': {}", d.message);
            d
        };
        let html = render::fragment_html(doc, id, style, Some(links))
            .map_err(|ds| ds.into_iter().map(at).collect::<Vec<_>>())?
            .unwrap_or_default();
        bytes = bytes.saturating_add(html.len());
        if bytes > annotate::MAX_MAIN_BYTES {
            return Err(over());
        }
        check_copy(&html).map_err(|d| vec![at(*d)])?;
        map.insert(
            id.clone(),
            serde_json::json!({ "hash": hash(&html), "html": html }),
        );
    }
    // Escapes can make the JSON longer than its HTML: the writer stops at
    // the cap, so the file is never built past it.
    let mut out = Capped(Vec::new());
    serde_json::to_writer(&mut out, &serde_json::Value::Object(map)).map_err(|_| over())?;
    String::from_utf8(out.0).map(Some).map_err(|_| over())
}

/// `tx-refresh.js` swaps a copy into a page as it is, outside assembly's
/// step 7, so each copy is checked against the `module` profile's policy
/// before it goes into `fragments.json` (04 M6, M7; phase 11 review). An
/// `E-POLICY` here is a render-core bug.
fn check_copy(html: &str) -> Result<(), Box<Diagnostic>> {
    sanitize::assert_policy(
        html,
        &sanitize::Profile::Module {
            custom_elements: &[],
        },
    )
}

/// An in-memory buffer that refuses bytes past [`annotate::MAX_MAIN_BYTES`].
pub(crate) struct Capped(pub Vec<u8>);

impl std::io::Write for Capped {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) > annotate::MAX_MAIN_BYTES {
            return Err(std::io::Error::other("over the cap"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 04 M6, M7 (phase 12 security review): the check every copy passes
    /// before `fragments.json` refuses markup the policy doesn't allow, so
    /// a sanitizer or fragment-profile bug can't reach `tx-refresh.js`.
    #[test]
    fn m7_copy_check_refuses_policy_breaks() {
        assert!(check_copy("<p>Fine <em>copy</em>.</p>").is_ok());
        for bad in [
            "<p onclick=\"x()\">copy</p>",
            "<script>x()</script>",
            "<p id=\"a\">1</p><p id=\"a\">2</p>",
        ] {
            let e = check_copy(bad).expect_err(bad);
            assert_eq!(e.code, sanitize::E_POLICY, "{bad}");
        }
    }

    #[test]
    fn tr5_hash_is_sha256_hex() {
        // FIPS 180-4 test vector "abc".
        assert_eq!(
            hash("abc"),
            "sha256-ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash(""),
            "sha256-e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_ne!(hash("<p>a</p>"), hash("<p>b</p>"));
    }

    /// 04 M9, phase 11 decision G: embeds that alternate between two
    /// sources analyse each source once per call, not once per embed; the
    /// copies last one top-level call (a second render in the same call
    /// analyses nothing, one after it analyses again); and a source whose
    /// errors show only when analysed (E-EX-UNSAFE, which the index doesn't
    /// check) is analysed once, not once per embed (security review).
    #[test]
    fn m9_a_call_analyses_each_source_once() {
        let entry = |id: &str, body: &str, rest: &str| {
            serde_json::json!({
                "path": format!("_source/blog/{id}.md"),
                "source": format!(
                    "+++\nid = \"{id}\"\nmodule = \"core.blog@1\"\n+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n{rest}"
                ),
            })
        };
        let anchors: String = (0..20)
            .map(|i| format!("[]{{anchor-block=a{i}}}P{i}.\n\n"))
            .collect();
        let unsafe_excerpt = "::: references\n[src]\ntype = \"webpage\"\ntitle = \"E\"\n\
            URL = \"https://example.org/\"\n:::\n::: excerpts\n[q0]\nref = \"src\"\n\
            source = \"https://example.org/\"\ncaptured = 2026-12-10T14:03:00Z\n\
            html = '''<p onclick=\"x\">a</p>'''\n\n[q0.selector.quote]\nexact = \"a\"\n:::\n";
        let embeds = |a: &str, b: &str| -> String {
            (0..20)
                .map(|i| format!("![](tx:{}#a{})\n\n", if i % 2 == 0 { a } else { b }, i / 2))
                .collect()
        };
        let bad_body = format!("{anchors}![](ex:q0)");
        let deep_body = format!(
            "[]{{anchor-start=a0}}Start.\n\n<div>{}x{}</div>\n\nEnd[]{{anchor-end=a0}}.",
            "<span>".repeat(200),
            "</span>".repeat(200)
        );
        let alternating: String = (0..20)
            .map(|i| format!("![](tx:d{}#a0)\n\n", i % 2))
            .collect();
        let snapshot = serde_json::json!({
            "version": 1, "profile": "editor", "config": null, "lock": null,
            "manifests": [], "files": [],
            "entries": [
                entry("s0", &anchors, ""),
                entry("s1", &anchors, ""),
                entry("b0", &bad_body, unsafe_excerpt),
                entry("b1", &bad_body, unsafe_excerpt),
                entry("page", &embeds("s0", "s1"), ""),
                entry("bad", &embeds("b0", "b1"), ""),
                entry("d0", &deep_body, ""),
                entry("d1", &deep_body, ""),
                entry("deep", &alternating, ""),
            ],
        });
        let mut rc = crate::RenderCore::new();
        let loaded = rc.load(&serde_json::to_vec(&snapshot).unwrap_or_default());
        assert!(loaded.is_ok(), "{loaded:?}");
        let count = || ANALYSES.with(std::cell::Cell::get);
        let main = |rc: &mut crate::RenderCore, id: &str| {
            rc.render_preview(id)
                .map(|o| o.page.map(|p| p.main).unwrap_or_default())
                .unwrap_or_default()
        };
        let before = count();
        let out = main(&mut rc, "page");
        assert_eq!(out.matches("data-tx-hash=").count(), 20, "{out}");
        assert_eq!(count() - before, 2);
        rc.enter_call(crate::Caller {
            module_id: "core.blog".to_owned(),
            instance: Some("page".to_owned()),
        });
        main(&mut rc, "page");
        main(&mut rc, "page");
        assert_eq!(count() - before, 4, "one call: the second render reuses");
        assert_eq!(rc.exit_call().len(), 0);
        main(&mut rc, "page");
        assert_eq!(count() - before, 6, "a new top-level call starts afresh");
        let out = main(&mut rc, "bad");
        assert_eq!(out.matches(ERRORS_TEXT).count(), 20, "{out}");
        assert_eq!(count() - before, 8, "each broken source once");
        // An anchor whose copy fails (deeper than the sanitizer takes),
        // embedded alternately from two sources: each analysed once.
        let out = main(&mut rc, "deep");
        assert_eq!(out.matches(COPY_TEXT).count(), 20, "{out}");
        assert_eq!(count() - before, 10, "each failed copy once");
    }

    #[test]
    fn m9_capped_refuses_writes_past_the_cap() {
        use std::io::Write as _;
        let mut c = Capped(Vec::new());
        assert!(
            c.write_all(&vec![b'a'; annotate::MAX_MAIN_BYTES - 1])
                .is_ok()
        );
        assert!(c.write_all(b"bc").is_err());
        assert_eq!(c.0.len(), annotate::MAX_MAIN_BYTES - 1, "nothing appended");
        assert!(c.write_all(b"b").is_ok());
        assert_eq!(c.0.len(), annotate::MAX_MAIN_BYTES);
    }

    proptest::proptest! {
        /// 04 M7 prep (phase 11 security review): for any two valid entry
        /// paths, non-ASCII letters included, the URL is page-relative,
        /// has no scheme or authority, and leads from `from`'s page folder
        /// to `to`'s.
        #[test]
        fn m7_relative_url_resolves_on_the_site(
            from in "([a-z0-9\u{e9}_-]{1,4}(/[a-z\u{df}0-9-]{1,4}){0,3})?",
            to in "([a-z0-9\u{e9}_-]{1,4}(/[a-z\u{df}0-9-]{1,4}){0,3})?",
        ) {
            proptest::prop_assume!(model::EntryPath::parse(&from).is_ok());
            proptest::prop_assume!(model::EntryPath::parse(&to).is_ok());
            let url = relative_url(&from, &to);
            proptest::prop_assert!(!url.starts_with('/'), "{}", url);
            proptest::prop_assert!(!url.contains(':') && !url.contains("//"), "{}", url);
            proptest::prop_assert!(url.ends_with('/'), "{}", url);
            let mut dir: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
            for seg in url.split('/').filter(|s| !s.is_empty() && *s != ".") {
                if seg == ".." {
                    proptest::prop_assert!(dir.pop().is_some(), "{}", url);
                } else {
                    dir.push(seg);
                }
            }
            let want: Vec<&str> = to.split('/').filter(|s| !s.is_empty()).collect();
            proptest::prop_assert_eq!(dir, want);
        }
    }

    #[test]
    fn m7_relative_url_stays_on_the_site() {
        let cases = [
            ("blog/a", "blog/on-margins", "../on-margins/"),
            ("", "blog/a", "blog/a/"),
            ("blog/a", "", "../../"),
            ("blog/a", "blog/a", "./"),
            ("", "", "./"),
            ("blog/2026/a", "notes/b", "../../../notes/b/"),
            ("blog", "blog/a", "a/"),
            ("blog/a", "blog", "../"),
            ("blog/a", "blogs/a", "../../blogs/a/"),
        ];
        for (from, to, want) in cases {
            let got = relative_url(from, to);
            assert_eq!(got, want, "{from:?} -> {to:?}");
            assert!(!got.starts_with('/') && !got.contains(':') && !got.contains("//"));
        }
    }
}
