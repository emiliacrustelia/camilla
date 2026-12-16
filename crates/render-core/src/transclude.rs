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
//! publish profile the message never says which: a draft looks like a
//! missing entry (DEC-14 D9, T4.7).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::rc::Rc;

use model::{CitationStyle, Diagnostic, Origin};
use sha2::{Digest, Sha256};

use crate::annotate::{self, Doc};
use crate::envelope::PartName;
use crate::index::{IndexedEntry, SiteIndex};
use crate::render::{self, Embeds, esc};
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

/// The most bytes of fragment HTML kept until the snapshot changes (04 M9;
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
    /// The entry has errors, or its fragment couldn't be rendered.
    Errors,
}

/// A copy: the source page and the fragment.
#[derive(Debug, Clone)]
struct Found {
    /// The source entry's logical path.
    path: String,
    html: Rc<str>,
    hash: Rc<str>,
}

/// Fragments rendered since the snapshot was loaded or last changed (phase
/// 11 decision G): the last source entry analysed, and the copies found, up
/// to [`MAX_CACHE_BYTES`] of HTML. Missing sources aren't kept, so a module
/// can't grow it with names that don't exist (04 M9).
#[derive(Debug, Default)]
pub(crate) struct Cache {
    doc: Option<(String, Rc<Doc>)>,
    copies: BTreeMap<(String, String), Found>,
    bytes: usize,
    /// A copy didn't fit.
    full: bool,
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
/// `W-TX-MISSING` diagnostics of body embeds.
#[derive(Debug)]
pub(crate) struct Site<'a> {
    index: &'a SiteIndex,
    style: CitationStyle,
    /// The embedding page's logical path (`""` for the root).
    page: String,
    cache: &'a RefCell<Cache>,
    notes: RefCell<Vec<Diagnostic>>,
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
        let page = page
            .and_then(|id| index.by_id_any(id))
            .map(|e| e.path.as_str().to_owned())
            .unwrap_or_default();
        Self {
            index,
            style,
            page,
            cache,
            notes: RefCell::new(Vec::new()),
        }
    }

    /// The `W-TX-MISSING` diagnostics of the body embeds written so far.
    pub(crate) fn take_notes(&self) -> Vec<Diagnostic> {
        self.notes.take()
    }

    /// Resolves `tx:entry#anchor` (spec §7.2).
    pub(crate) fn resolve(&self, entry: &str, anchor: &str) -> Resolved {
        match self.copy(entry, anchor) {
            Ok(c) => Resolved {
                attrs: format!(
                    " data-tx-src=\"{}\" data-tx-hash=\"{}\"",
                    esc(&relative_url(&self.page, &c.path)),
                    c.hash
                ),
                children: c.html.to_string(),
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
            _ => MISSING_TEXT.to_owned(),
        };
        // Plain text; `entry` and `anchor` passed `tx_dest`'s ID checks.
        let message = match why {
            Why::Entry => format!("no entry has the ID in tx:{entry}#{anchor}"),
            Why::Anchor => format!("entry '{entry}' has no anchor '{anchor}'"),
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
        let doc = self.doc(e);
        if doc.has_errors() {
            return Err((Why::Errors, Some(e)));
        }
        let html = match render::fragment_html(&doc, anchor, self.style) {
            Ok(Some(html)) => html,
            Ok(None) => return Err((Why::Anchor, Some(e))),
            Err(_) => return Err((Why::Errors, Some(e))),
        };
        let c = Found {
            path: e.path.as_str().to_owned(),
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
    fn prefetch(&self, refs: &[(String, String)]) {
        let mut by_entry: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (entry, anchor) in refs {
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
            self.prefetch(&crate::index::tx_refs(body));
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
}

/// `fragments.json` for an analysed entry (spec §7.2; TR5): each anchor's
/// `{hash, html}`, keys in order, or `None` for an entry without anchors.
/// `doc` must have no errors.
pub(crate) fn fragments_json(
    doc: &Doc,
    style: CitationStyle,
) -> Result<Option<String>, Vec<Diagnostic>> {
    if doc.anchors.is_empty() {
        return Ok(None);
    }
    let mut map = serde_json::Map::new();
    for id in doc.anchors.keys() {
        let html = render::fragment_html(doc, id, style)?.unwrap_or_default();
        map.insert(
            id.clone(),
            serde_json::json!({ "hash": hash(&html), "html": html }),
        );
    }
    Ok(Some(serde_json::Value::Object(map).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    /// sources analyse each source once per render, not once per embed, and
    /// a second render finds every copy in the cache.
    #[test]
    fn m9_a_render_analyses_each_source_once() {
        let entry = |id: &str, body: &str| {
            serde_json::json!({
                "path": format!("_source/blog/{id}.md"),
                "source": format!(
                    "+++\nid = \"{id}\"\nmodule = \"core.blog@1\"\n+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n"
                ),
            })
        };
        let anchors: String = (0..20)
            .map(|i| format!("[]{{anchor-block=a{i}}}P{i}.\n\n"))
            .collect();
        let page: String = (0..20)
            .map(|i| format!("![](tx:s{}#a{})\n\n", i % 2, i / 2))
            .collect();
        let snapshot = serde_json::json!({
            "version": 1, "profile": "editor", "config": null, "lock": null,
            "manifests": [], "files": [],
            "entries": [entry("s0", &anchors), entry("s1", &anchors), entry("page", &page)],
        });
        let mut rc = crate::RenderCore::new();
        assert!(
            rc.load(&serde_json::to_vec(&snapshot).unwrap_or_default())
                .is_ok()
        );
        let count = || ANALYSES.with(std::cell::Cell::get);
        let before = count();
        let out = rc
            .render_preview("page")
            .map(|o| o.page.map(|p| p.main).unwrap_or_default())
            .unwrap_or_default();
        assert_eq!(out.matches("data-tx-hash=").count(), 20, "{out}");
        assert_eq!(count() - before, 2);
        assert!(rc.render_preview("page").is_ok());
        assert_eq!(count() - before, 2);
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
