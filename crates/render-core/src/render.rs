//! Entry markup (spec §3.1–§3.4, §3.9, §7.1, §7.2; AN1–AN20, TR6) and the
//! page metadata (N-META, AN20).
//!
//! The structure follows the reference checker's `render()`, extended to the
//! Markdown it doesn't model (lists, block quotes, tables, rules, HTML blocks,
//! hard breaks, strikethrough, autolinks): every block element carries
//! `data-ann-in`, text runs become `span.ann-seg`, block atoms sit in
//! `div.ann-blk` with their numbers. An entry without annotations renders
//! plain HTML: no segment wrappers, no `data-ann-in`, no notes list (spec
//! §3.1). Citations follow spec §7.3 and stored excerpts §7.5.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::ops::Range;
use std::rc::Rc;

use model::{CitationStyle, Diagnostic};

use crate::annotate::segments::{self, Leaf, Segment};
use crate::annotate::{BlockRef, Covers, Doc, E_BUDGET, MAX_MAIN_BYTES, PartDoc, ex_dest, tx_dest};
use crate::cite::{self, Markup};
use crate::editor::HeadMeta;
use crate::envelope::PartName;
use crate::excerpt::Captures;
use crate::links::{Link, Links};
use crate::markdown::{self, Align, AtomKind, BlockKind, Markdown, NodeKind};
use crate::unicode::{is_py_space, py_strip};

/// HTML-escapes text and attribute values: `& < > " '`, as the checker's
/// `html.escape(t, quote=True)`.
pub fn esc(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    esc_into(&mut out, t);
    out
}

/// [`esc`], written at the end of `out`.
pub(crate) fn esc_into(out: &mut String, t: &str) {
    for c in t.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
}

/// A note number (spec §3.2). Its `aria-describedby` names the note's
/// body as `ann-note-ID_body`: `_` can't occur in an ID, so it never
/// equals another note's `ann-note-ID` (DEC-23, case v44).
fn marker_html(id: &str, n: usize) -> String {
    format!(
        "<sup class=\"ann-mark\"><a class=\"ann-ref\" id=\"ann-ref-{id}\" href=\"#ann-note-{id}\" \
         data-ann-ref=\"{id}\" role=\"doc-noteref\" aria-label=\"Note {n}\" \
         aria-describedby=\"ann-note-{id}_body\">{n}</a></sup>"
    )
}

/// A range anchor's start (spec §7.1).
fn anchor_span(id: &str) -> String {
    format!("<span class=\"anchor\" id=\"anchor-{id}\"></span>")
}

/// `class="ann-seg"` plus `data-ann` when covered (spec §3.2).
fn seg_attrs<'a>(mut cover: impl Iterator<Item = &'a str>) -> String {
    let mut s = " class=\"ann-seg\"".to_owned();
    if let Some(first) = cover.next() {
        s.push_str(" data-ann=\"");
        s.push_str(first);
        for id in cover {
            s.push(' ');
            s.push_str(id);
        }
        s.push('"');
    }
    s
}

/// Each cover set's segment attributes ([`seg_attrs`]), built once per
/// set of the part's [`Covers`], which it holds: a segment under many
/// annotations copies its attributes rather than joining its IDs again
/// (04 M9, DEC-24).
struct SegAttrs<'a> {
    cover: &'a Covers,
    of_set: RefCell<BTreeMap<u32, Rc<str>>>,
}

impl<'a> SegAttrs<'a> {
    fn new(cover: &'a Covers) -> Self {
        Self {
            cover,
            of_set: RefCell::default(),
        }
    }

    /// The attributes of the segment that starts at `atom`.
    fn of(&self, atom: usize) -> Rc<str> {
        let k = self.cover.set_of(atom);
        self.of_set
            .borrow_mut()
            .entry(k)
            .or_insert_with(|| seg_attrs(self.cover.set(k)).into())
            .clone()
    }
}

/// HTML lines written into one buffer with a line feed between them, as
/// joining a list of lines gave, without holding the lines and their
/// joined copy at once (04 M9, DEC-24).
struct Lines<'a> {
    buf: &'a mut String,
    first: bool,
}

impl<'a> Lines<'a> {
    fn new(buf: &'a mut String) -> Self {
        let first = buf.is_empty();
        Self { buf, first }
    }

    /// The buffer, at the start of a new line.
    fn line(&mut self) -> &mut String {
        if !self.first {
            self.buf.push('\n');
        }
        self.first = false;
        self.buf
    }

    /// The bytes written so far.
    fn len(&self) -> usize {
        self.buf.len()
    }
}

/// An article's byte budget, [`MAX_MAIN_BYTES`] (01 §4.3; 04 M9, DEC-24
/// follow-up). It counts what earlier buffers hold, so that a check sees
/// the whole article, and remembers being passed. The writer checks it per
/// segment, block, table row, table cell and note and stops once it is
/// passed, so a buffer grows past the cap by at most one such unit (a few
/// MiB: one segment's or block's text, escaped), and the call is then
/// `E-BUDGET`.
struct Budget {
    cap: usize,
    /// Bytes in the buffers already written.
    before: Cell<usize>,
    passed: Cell<bool>,
}

impl Budget {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            before: Cell::new(0),
            passed: Cell::new(false),
        }
    }

    /// No cap: `content.markdown` and notes, whose HTML is bounded by
    /// their source.
    fn unlimited() -> Self {
        Self::new(usize::MAX)
    }

    /// Whether the article is over the cap with `len` bytes in the
    /// buffer being written (and stays so once it is).
    fn passed(&self, len: usize) -> bool {
        if self.before.get().saturating_add(len) > self.cap {
            self.passed.set(true);
        }
        self.passed.get()
    }

    /// A buffer of `len` bytes is done.
    fn done(&self, len: usize) {
        self.before.set(self.before.get().saturating_add(len));
    }

    /// `E-BUDGET` if the article went over the cap.
    fn check(&self) -> Result<(), Vec<Diagnostic>> {
        if self.passed(0) {
            return Err(vec![crate::diag::rc_error(
                E_BUDGET,
                format!(
                    "the entry's HTML is over {} bytes, the most a page may hold",
                    self.cap
                ),
            )]);
        }
        Ok(())
    }
}

/// A body transclusion's children before the build completes it (spec
/// §7.2): without a loaded site there is no copy.
pub const TX_PLACEHOLDER: &str =
    "<!-- build adds data-tx-src, data-tx-hash and the fallback copy (TR5) -->";

/// Completes a body transclusion (spec §7.2; TR2, TR5): the attributes
/// after `data-tx-anchor` and the children of `div.tx`, from the loaded
/// site ([`crate::transclude::Site`]).
pub(crate) trait Embeds {
    /// Readies the copies of `doc`'s body embeds before any is written.
    fn prepare(&self, doc: &Doc);
    /// `(attributes, children)` for `tx:entry#anchor`.
    fn complete(&self, entry: &str, anchor: &str) -> (String, String);
    /// A picture's `width` and `height` when `src` is a medium of the
    /// entry being rendered whose size the snapshot gives (R7, DEC-15;
    /// phase 13).
    fn image_size(&self, _src: &str) -> Option<(u32, u32)> {
        None
    }
    /// The page's links to the author's own entries (spec §7.9).
    fn links(&self) -> Option<&dyn Links> {
        None
    }
}

/// The opening tag of the article.
const ARTICLE_OPEN: &str = "<article class=\"ann-entry\" data-ann-entry data-requires-js>";

/// The rendered entry: the parts `content.annotated` returns.
/// `render-preview` takes the whole article from [`render_html`], which
/// writes the same lines in one buffer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Article {
    /// `<header>` with the title and subtitle.
    pub header: String,
    /// `<div class="entry-body">`.
    pub body: String,
    /// `<aside class="ann-notes">`, empty without annotations.
    pub notes: String,
    /// `<section class="cite-list">` (Chicago, with citations), else empty.
    pub citations: String,
    /// `<section class="bibliography">` (with references), then the
    /// citation pop-up (with citations), else empty.
    pub bibliography: String,
}

/// The citation markup of a valid entry in `style` (spec §7.3, §7.4).
fn cite_markup(doc: &Doc, style: CitationStyle) -> Result<Option<Markup>, Vec<Diagnostic>> {
    if doc.cites.is_empty() && doc.refs.is_empty() {
        return Ok(None);
    }
    let groups = doc
        .part(PartName::Body)
        .map(|p| &p.cite_groups)
        .cloned()
        .unwrap_or_default();
    cite::markup(style, &doc.refs, &doc.cites, &groups).map(Some)
}

/// Writes the citation list, the bibliography and the pop-up (spec §7.3:
/// after the notes, in this order).
fn write_cites(m: Option<&Markup>, budget: &Budget, list: &mut Lines<'_>, bib: &mut Lines<'_>) {
    let Some(m) = m else { return };
    for l in &m.list {
        if budget.passed(list.len()) {
            return;
        }
        list.line().push_str(l);
    }
    for l in &m.bibliography {
        if budget.passed(bib.len()) {
            return;
        }
        bib.line().push_str(l);
    }
    if m.popup {
        bib.line().push_str("  ");
        bib.buf.push_str(cite::POPUP);
    }
}

/// Renders a valid entry (spec §3.2, §7.3, §7.5): its parts, citations in
/// `style`, stored excerpts, `E-BUDGET` when they are over
/// [`MAX_MAIN_BYTES`] together.
pub fn render(doc: &Doc, style: CitationStyle) -> Result<Article, Vec<Diagnostic>> {
    render_capped(doc, style, MAX_MAIN_BYTES, None)
}

/// [`render`], with body transclusions completed from `site` (spec §7.2).
pub(crate) fn render_in(
    doc: &Doc,
    style: CitationStyle,
    site: Option<&dyn Embeds>,
) -> Result<Article, Vec<Diagnostic>> {
    render_capped(doc, style, MAX_MAIN_BYTES, site)
}

fn render_capped(
    doc: &Doc,
    style: CitationStyle,
    cap: usize,
    site: Option<&dyn Embeds>,
) -> Result<Article, Vec<Diagnostic>> {
    let budget = Budget::new(cap);
    let markup = cite_markup(doc, style)?;
    let views = views(doc, &budget, markup.as_ref(), site);
    let mut a = Article::default();
    write_header(&views, &mut Lines::new(&mut a.header));
    budget.done(a.header.len());
    write_body(&views, &mut Lines::new(&mut a.body));
    budget.done(a.body.len());
    let links = site.and_then(Embeds::links);
    write_notes(doc, &budget, links, &mut Lines::new(&mut a.notes));
    budget.done(a.notes.len());
    write_cites(
        markup.as_ref(),
        &budget,
        &mut Lines::new(&mut a.citations),
        &mut Lines::new(&mut a.bibliography),
    );
    budget.done(a.citations.len() + a.bibliography.len());
    budget.check()?;
    Ok(a)
}

/// Renders a valid entry (spec §3.2, §7.3, §7.5): the whole `<article>`,
/// its parts' lines in one buffer, citations in `style`, stored excerpts,
/// `E-BUDGET` when it is over [`MAX_MAIN_BYTES`].
pub fn render_html(doc: &Doc, style: CitationStyle) -> Result<String, Vec<Diagnostic>> {
    render_html_capped(doc, style, MAX_MAIN_BYTES, None)
}

/// [`render_html`], with body transclusions completed from `site` (spec
/// §7.2).
pub(crate) fn render_html_in(
    doc: &Doc,
    style: CitationStyle,
    site: Option<&dyn Embeds>,
) -> Result<String, Vec<Diagnostic>> {
    render_html_capped(doc, style, MAX_MAIN_BYTES, site)
}

fn render_html_capped(
    doc: &Doc,
    style: CitationStyle,
    cap: usize,
    site: Option<&dyn Embeds>,
) -> Result<String, Vec<Diagnostic>> {
    let budget = Budget::new(cap);
    let markup = cite_markup(doc, style)?;
    let views = views(doc, &budget, markup.as_ref(), site);
    let mut html = String::new();
    let mut out = Lines::new(&mut html);
    out.line().push_str(ARTICLE_OPEN);
    write_header(&views, &mut out);
    write_body(&views, &mut out);
    write_notes(doc, &budget, site.and_then(Embeds::links), &mut out);
    if let Some(m) = &markup {
        for l in m.list.iter().chain(&m.bibliography) {
            if budget.passed(out.len()) {
                break;
            }
            out.line().push_str(l);
        }
        if m.popup {
            out.line().push_str("  ");
            out.buf.push_str(cite::POPUP);
        }
    }
    out.line().push_str("</article>");
    budget.done(html.len());
    budget.check()?;
    Ok(html)
}

/// Each part ready to render.
fn views<'a>(
    doc: &'a Doc,
    budget: &'a Budget,
    cites: Option<&'a Markup>,
    site: Option<&'a dyn Embeds>,
) -> Vec<View<'a>> {
    if let Some(site) = site {
        site.prepare(doc);
    }
    let annotated = !doc.ann.is_empty();
    doc.parts
        .iter()
        .map(|p| {
            let mut v = View::new(p, doc, annotated, budget);
            v.media = site;
            v.links = site.and_then(Embeds::links);
            // Citations and excerpts are only in the body (E-EMBED-PART).
            if p.name == PartName::Body {
                v.cites = cites;
                v.captures = Some(&doc.captures);
                v.site = site;
            }
            v
        })
        .collect()
}

fn view<'v, 'a>(views: &'v [View<'a>], name: PartName) -> Option<&'v View<'a>> {
    views.iter().find(|v| v.part.name == name)
}

/// `<header>` with the title and subtitle.
fn write_header(views: &[View<'_>], out: &mut Lines<'_>) {
    out.line().push_str("  <header>");
    if let Some(v) = view(views, PartName::Title) {
        v.heading(out.line(), "h1", "entry-title");
    }
    if let Some(v) = view(views, PartName::Subtitle).filter(|v| !v.part.md.atoms.is_empty()) {
        v.heading(out.line(), "p", "entry-subtitle");
    }
    out.line().push_str("  </header>");
}

/// `<div class="entry-body">`.
fn write_body(views: &[View<'_>], out: &mut Lines<'_>) {
    out.line().push_str("  <div class=\"entry-body\">");
    if let Some(v) = view(views, PartName::Body) {
        v.children(out, None, 4);
    }
    out.line().push_str("  </div>");
}

/// `<aside class="ann-notes">`; nothing without annotations.
fn write_notes(doc: &Doc, budget: &Budget, links: Option<&dyn Links>, out: &mut Lines<'_>) {
    if doc.ann.is_empty() {
        return;
    }
    out.line()
        .push_str("  <aside class=\"ann-notes\" aria-label=\"Notes\">");
    out.line().push_str("    <ol>");
    for id in doc.ann_order() {
        if budget.passed(out.len()) {
            return;
        }
        let n = doc.numbers.get(&id).copied().unwrap_or_default();
        let note = doc
            .note(&id)
            .map(|x| note_html(&x.md, &x.content, None, &BTreeMap::new(), links))
            .unwrap_or_default();
        let _ = write!(
            out.line(),
            "      <li class=\"ann-note\" id=\"ann-note-{id}\" data-ann-note=\"{id}\">"
        );
        let _ = write!(
            out.line(),
            "        <button type=\"button\" class=\"ann-note-toggle\" aria-pressed=\"false\" \
             aria-label=\"Note {n}: highlight annotated text\">{n}</button>"
        );
        let _ = write!(
            out.line(),
            "        <span class=\"ann-note-body\" id=\"ann-note-{id}_body\">{note}</span>"
        );
        let _ = write!(
            out.line(),
            "        <span class=\"ann-sr-only\">Annotates: \u{201c}{}\u{201d}</span>",
            esc(&excerpt(doc, &id))
        );
        let _ = write!(
            out.line(),
            "        <a class=\"ann-backref\" href=\"#ann-ref-{id}\" \
             aria-label=\"Back to note {n} in the text\">\u{21a9}</a>"
        );
        out.line().push_str("      </li>");
    }
    out.line().push_str("    </ol>");
    out.line().push_str("  </aside>");
}

/// A note's rich text (spec §1.5, §3.2): inline elements, no segments.
/// `content.markdown` passes its citations' markup and groups.
pub(crate) fn note_html(
    md: &Markdown,
    text: &str,
    cites: Option<&Markup>,
    groups: &BTreeMap<usize, usize>,
    links: Option<&dyn Links>,
) -> String {
    let mut segs: Vec<Segment> = Vec::new();
    let mut i = 0;
    while i < md.atoms.len() {
        let end = groups.get(&i).map_or(i + 1, |&last| last + 1);
        segs.push(Segment {
            atoms: i..end,
            leaf: segments::leaf_of(md, i),
            path: segments::path_of(md, i),
            solo: true,
        });
        i = end;
    }
    let empty = BTreeMap::new();
    let no_cover = Covers::default();
    let no_attrs = SegAttrs::new(&no_cover);
    let unlimited = Budget::unlimited();
    let r = Inline {
        md,
        clean: text,
        segs: &segs,
        attrs: &no_attrs,
        budget: &unlimited,
        anchor_starts: &empty,
        ends_after: &empty,
        numbers: &BTreeMap::new(),
        annotated: false,
        cites,
        media: None,
        links,
    };
    let mut out = String::new();
    r.run(&mut out, 0..segs.len());
    out
}

/// Plain HTML of one Markdown profile, without annotations (WIT
/// `content.markdown`), with its citations' markup. In the fragment profile
/// (`tx_ref`) a transclusion is `p.tx-ref`, as in an anchor's fragment
/// (spec §7.1).
pub(crate) fn plain_html(
    part: &PartDoc,
    inline: bool,
    cites: Option<&Markup>,
    tx_ref: bool,
    links: Option<&dyn Links>,
) -> String {
    let doc_numbers = BTreeMap::new();
    let unlimited = Budget::unlimited();
    let mut v = View::bare(part, &doc_numbers, &unlimited);
    v.cites = cites;
    v.tx_ref = tx_ref;
    v.links = links;
    let mut out = String::new();
    if inline {
        v.inline_all(&mut out);
    } else {
        v.children(&mut Lines::new(&mut out), None, 0);
    }
    out
}

/// A child of a block container, in document order.
#[derive(Debug, Clone)]
enum Child {
    /// A block node.
    Node(usize),
    /// A block atom.
    Atom(usize),
    /// A run of inline segments (indices in [`View::segs`]).
    Inline(Range<usize>),
}

/// One part, ready to render.
struct View<'a> {
    part: &'a PartDoc,
    segs: Vec<Segment>,
    seg_of: Vec<usize>,
    numbers: &'a BTreeMap<String, usize>,
    annotated: bool,
    block_ids: BTreeMap<BlockRef, &'a str>,
    derived: BTreeMap<usize, BlockKind>,
    kids: BTreeMap<Option<usize>, Vec<(usize, Child)>>,
    /// Segment attributes, one per cover set.
    attrs: SegAttrs<'a>,
    /// The article's byte budget.
    budget: &'a Budget,
    /// The citations' markup (body only).
    cites: Option<&'a Markup>,
    /// The entry's stored excerpts (body only; spec §7.5).
    captures: Option<&'a Captures>,
    /// Whether a transclusion is `p.tx-ref` (the fragment profile, spec
    /// §7.1) rather than `div.tx`.
    tx_ref: bool,
    /// The loaded site, which completes a body transclusion (body only;
    /// spec §7.2).
    site: Option<&'a dyn Embeds>,
    /// The loaded site, which sizes pictures (every part; R7).
    media: Option<&'a dyn Embeds>,
    /// The page's links to the author's own entries (every part; spec §7.9).
    links: Option<&'a dyn Links>,
}

impl<'a> View<'a> {
    fn new(part: &'a PartDoc, doc: &'a Doc, annotated: bool, budget: &'a Budget) -> Self {
        let mut v = Self::bare(part, &doc.numbers, budget);
        v.annotated = annotated;
        for (id, x) in &doc.anchors {
            if x.part == part.name
                && let Some(b) = x.block
            {
                v.block_ids.insert(b, id.as_str());
            }
        }
        v
    }

    fn bare(part: &'a PartDoc, numbers: &'a BTreeMap<String, usize>, budget: &'a Budget) -> Self {
        let md = &part.md;
        let segs = segments::build(part);
        let mut seg_of = vec![0; md.atoms.len()];
        for (s, sg) in segs.iter().enumerate() {
            for a in sg.atoms.clone() {
                if let Some(x) = seg_of.get_mut(a) {
                    *x = s;
                }
            }
        }
        let derived = md.blocks.iter().map(|b| (b.atom, b.kind)).collect();
        let mut kids: BTreeMap<Option<usize>, Vec<(usize, Child)>> = BTreeMap::new();
        for (n, node) in md.nodes.iter().enumerate() {
            if !node.kind.is_inline() {
                kids.entry(node.parent)
                    .or_default()
                    .push((node.start, Child::Node(n)));
            }
        }
        for (i, a) in md.atoms.iter().enumerate() {
            if crate::annotate::is_block_atom(a.kind) {
                kids.entry(container(md, i))
                    .or_default()
                    .push((a.start, Child::Atom(i)));
            }
        }
        for (s, sg) in segs.iter().enumerate() {
            let Leaf::Node(c) = sg.leaf else { continue };
            let start = md.atoms.get(sg.atoms.start).map_or(0, |a| a.start);
            let list = kids.entry(Some(c)).or_default();
            match list.last_mut() {
                Some((_, Child::Inline(r))) if r.end == s => r.end = s + 1,
                _ => list.push((start, Child::Inline(s..s + 1))),
            }
        }
        for list in kids.values_mut() {
            list.sort_by_key(|(start, _)| *start);
        }
        Self {
            part,
            segs,
            seg_of,
            numbers,
            annotated: false,
            block_ids: BTreeMap::new(),
            derived,
            kids,
            attrs: SegAttrs::new(&part.cover),
            budget,
            cites: None,
            captures: None,
            tx_ref: false,
            site: None,
            media: None,
            links: None,
        }
    }

    fn md(&self) -> &Markdown {
        &self.part.md
    }

    fn inline(&self) -> Inline<'_> {
        Inline {
            md: &self.part.md,
            clean: self.part.clean(),
            segs: &self.segs,
            attrs: &self.attrs,
            budget: self.budget,
            anchor_starts: &self.part.anchor_starts,
            ends_after: &self.part.ends_after,
            numbers: self.numbers,
            annotated: self.annotated,
            cites: self.cites,
            media: self.media,
            links: self.links,
        }
    }

    fn inline_all(&self, out: &mut String) {
        self.inline().run(out, 0..self.segs.len());
    }

    fn id_attr(&self, b: BlockRef) -> String {
        self.block_ids
            .get(&b)
            .map(|id| format!(" id=\"anchor-{id}\""))
            .unwrap_or_default()
    }

    /// `data-ann-in`: the union of the cover sets inside, in first-seen
    /// order (the checker's `union`); nothing in plain mode.
    fn ann_in(&self, atoms: Range<usize>) -> String {
        if !self.annotated {
            return String::new();
        }
        // Atoms share cover sets (`Covers`): look at each run's set once.
        let cover = &self.part.cover;
        let mut seen: Vec<&str> = Vec::new();
        let mut known: BTreeSet<&str> = BTreeSet::new();
        let mut last = None;
        for a in atoms {
            let k = cover.set_of(a);
            if last == Some(k) {
                continue;
            }
            last = Some(k);
            for x in cover.set(k) {
                if known.insert(x) {
                    seen.push(x);
                }
            }
        }
        format!(" data-ann-in=\"{}\"", seen.join(" "))
    }

    fn node_atoms(&self, n: usize) -> Range<usize> {
        self.part.block_atoms(BlockRef::Node(n))
    }

    /// The title (`h1.entry-title`) or subtitle (`p.entry-subtitle`), on
    /// the line `out` is at.
    fn heading(&self, out: &mut String, tag: &str, class: &str) {
        let id = self.id_attr(BlockRef::Node(0));
        let ann_in = self.ann_in(0..self.md().atoms.len());
        let _ = write!(out, "    <{tag} class=\"{class}\"{id}{ann_in}>");
        self.inline_all(out);
        let _ = write!(out, "</{tag}>");
    }

    fn children(&self, out: &mut Lines<'_>, of: Option<usize>, indent: usize) {
        let pad = " ".repeat(indent);
        for (_, kid) in self.kids.get(&of).into_iter().flatten() {
            if self.budget.passed(out.len()) {
                return;
            }
            match kid {
                Child::Node(n) => self.node(out, *n, indent),
                Child::Atom(a) => self.atom_block(out, *a, Some(BlockRef::Atom(*a)), indent),
                Child::Inline(r) => {
                    let line = out.line();
                    line.push_str(&pad);
                    self.inline().run(line, r.clone());
                }
            }
        }
    }

    /// Whether a container holds only inline content (one line).
    fn all_inline(&self, n: usize) -> bool {
        self.kids
            .get(&Some(n))
            .is_none_or(|k| k.iter().all(|(_, c)| matches!(c, Child::Inline(_))))
    }

    fn node(&self, out: &mut Lines<'_>, n: usize, indent: usize) {
        if self.budget.passed(out.len()) {
            return;
        }
        let Some(node) = self.md().nodes.get(n) else {
            return;
        };
        let attrs = format!(
            "{}{}",
            self.id_attr(BlockRef::Node(n)),
            self.ann_in(self.node_atoms(n))
        );
        match &node.kind {
            NodeKind::Paragraph => {
                let atoms = self.node_atoms(n);
                if atoms.len() == 1 && self.derived.contains_key(&atoms.start) {
                    self.atom_block(out, atoms.start, Some(BlockRef::Node(n)), indent);
                } else {
                    self.container(out, "p", &attrs, n, indent, "");
                }
            }
            NodeKind::Heading(level) => {
                let tag = format!("h{}", (level + 1).min(6));
                self.container(out, &tag, &attrs, n, indent, "");
            }
            NodeKind::BlockQuote => self.container(out, "blockquote", &attrs, n, indent, ""),
            NodeKind::List(None) => self.container(out, "ul", &attrs, n, indent, ""),
            NodeKind::List(Some(start)) => {
                let attrs = if *start == 1 {
                    attrs
                } else {
                    format!(" start=\"{start}\"{attrs}")
                };
                self.container(out, "ol", &attrs, n, indent, "");
            }
            NodeKind::Item { task } => {
                let prefix = match task {
                    Some(true) => "<input type=\"checkbox\" disabled checked>",
                    Some(false) => "<input type=\"checkbox\" disabled>",
                    None => "",
                };
                self.container(out, "li", &attrs, n, indent, prefix);
            }
            NodeKind::Table(align) => self.table(out, n, align, &attrs, indent),
            _ => {}
        }
    }

    fn container(
        &self,
        out: &mut Lines<'_>,
        tag: &str,
        attrs: &str,
        n: usize,
        indent: usize,
        prefix: &str,
    ) {
        if self.budget.passed(out.len()) {
            return;
        }
        let pad = " ".repeat(indent);
        if self.all_inline(n) {
            let line = out.line();
            let _ = write!(line, "{pad}<{tag}{attrs}>{prefix}");
            for (_, c) in self.kids.get(&Some(n)).into_iter().flatten() {
                if let Child::Inline(r) = c {
                    self.inline().run(line, r.clone());
                }
            }
            let _ = write!(line, "</{tag}>");
            return;
        }
        let _ = write!(out.line(), "{pad}<{tag}{attrs}>{prefix}");
        self.children(out, Some(n), indent + 2);
        let _ = write!(out.line(), "{pad}</{tag}>");
    }

    fn table(&self, out: &mut Lines<'_>, n: usize, align: &[Align], attrs: &str, indent: usize) {
        let pad = " ".repeat(indent);
        let _ = write!(out.line(), "{pad}<table{attrs}>");
        let rows: Vec<usize> = self
            .kids
            .get(&Some(n))
            .into_iter()
            .flatten()
            .filter_map(|(_, c)| match c {
                Child::Node(r) => Some(*r),
                _ => None,
            })
            .collect();
        let mut body_open = false;
        for r in rows {
            if self.budget.passed(out.len()) {
                return;
            }
            let Some(row) = self.md().nodes.get(r) else {
                continue;
            };
            let head = row.kind == NodeKind::TableHead;
            if head {
                let _ = write!(out.line(), "{pad}  <thead>");
            } else if !body_open {
                let _ = write!(out.line(), "{pad}  <tbody>");
                body_open = true;
            }
            let tr_attrs = self.ann_in(self.node_atoms(r));
            let _ = write!(out.line(), "{pad}    <tr{tr_attrs}>");
            let cells = self.kids.get(&Some(r)).into_iter().flatten();
            for (col, (_, c)) in cells.enumerate() {
                // A row may hold a quarter of a million cells (pulldown-cmark
                // pads short rows), each naming every annotation over it.
                if self.budget.passed(out.len()) {
                    break;
                }
                let Child::Node(cell) = c else { continue };
                let style = match align.get(col) {
                    Some(Align::Left) => " style=\"text-align: left\"",
                    Some(Align::Center) => " style=\"text-align: center\"",
                    Some(Align::Right) => " style=\"text-align: right\"",
                    _ => "",
                };
                let cell_attrs = format!(
                    "{style}{}{}",
                    self.id_attr(BlockRef::Node(*cell)),
                    self.ann_in(self.node_atoms(*cell))
                );
                let tag = if head { "th" } else { "td" };
                self.container(out, tag, &cell_attrs, *cell, indent + 6, "");
            }
            let _ = write!(out.line(), "{pad}    </tr>");
            if head {
                let _ = write!(out.line(), "{pad}  </thead>");
            }
        }
        if body_open {
            let _ = write!(out.line(), "{pad}  </tbody>");
        }
        let _ = write!(out.line(), "{pad}</table>");
    }

    /// A block atom, or a paragraph that is only a picture, a display
    /// formula or an embed (spec §3.4, §7.2): `div.ann-blk` holding one
    /// segment and the numbers that end there.
    fn atom_block(&self, out: &mut Lines<'_>, a: usize, b: Option<BlockRef>, indent: usize) {
        if self.budget.passed(out.len()) {
            return;
        }
        let pad = " ".repeat(indent);
        let md = self.md();
        let Some(atom) = md.atoms.get(a) else {
            return;
        };
        let clean = self.part.clean();
        let slice = clean.get(atom.start..atom.end).unwrap_or_default();
        let cover: Vec<&str> = self.part.cover.of(a).collect();
        let id = b.map(|b| self.id_attr(b)).unwrap_or_default();
        // The segment's own attributes: annotated, `class="ann-seg"` and
        // `data-ann`; plain, the block anchor's `id`.
        let head = if self.annotated {
            seg_attrs(cover.iter().copied())
        } else {
            id.clone()
        };
        let inner = match atom.kind {
            AtomKind::Image => {
                let img = md.image(a);
                let (src, title) =
                    img.map_or((String::new(), ""), |i| (i.dest.clone(), i.title.as_str()));
                let alt = md.image_alt(clean, a);
                let size = self.media.and_then(|m| m.image_size(&src));
                format!(
                    "<figure{head}>{}</figure>",
                    img_html(&src, &alt, title, size)
                )
            }
            AtomKind::DisplayMath => {
                let tex = &*math_tex(md, clean, a);
                if self.annotated {
                    format!(
                        "<div{head}><div class=\"math math-display\">{}</div></div>",
                        esc(tex)
                    )
                } else {
                    format!("<div class=\"math math-display\"{head}>{}</div>", esc(tex))
                }
            }
            AtomKind::Embed => {
                let src = md
                    .image(a)
                    .map(|i| i.raw_dest.clone().unwrap_or_else(|| i.dest.clone()))
                    .unwrap_or_default();
                // The segment's attributes: annotated, `ann-seg` and
                // `data-ann`; plain, the block anchor's `id` (spec §7.2,
                // §7.5).
                let (cls, rest) = if self.annotated {
                    let dann = if cover.is_empty() {
                        String::new()
                    } else {
                        format!(" data-ann=\"{}\"", cover.join(" "))
                    };
                    ("ann-seg ", dann)
                } else {
                    ("", head.clone())
                };
                match ex_dest(&src) {
                    // A stored excerpt (spec §7.5): the figure's contents
                    // were built and checked with the capture.
                    Some(id) => format!(
                        "<figure class=\"{cls}ex\"{rest} data-ex=\"{}\">{}</figure>",
                        esc(id),
                        self.captures
                            .and_then(|c| c.get(id))
                            .map_or("", |c| c.contents())
                    ),
                    None if self.tx_ref => fragment::tx_ref(&src),
                    None => {
                        let (entry, anchor) = tx_dest(&src).unwrap_or_default();
                        // The build completes the placeholder from the
                        // loaded site (spec §7.2; TR2, TR5).
                        let (attrs, children) = match self.site {
                            Some(site) => site.complete(entry, anchor),
                            None => (String::new(), TX_PLACEHOLDER.to_owned()),
                        };
                        format!(
                            "<div class=\"{cls}tx\"{rest} data-tx-entry=\"{}\" \
                             data-tx-anchor=\"{}\"{attrs}>{children}</div>",
                            esc(entry),
                            esc(anchor)
                        )
                    }
                }
            }
            AtomKind::CodeBlock => {
                let text = md.code_block(a).map_or("", |c| c.text.as_str());
                format!("<pre{head}><code>{}</code></pre>", esc(text))
            }
            AtomKind::ThematicBreak => format!("<hr{head}>"),
            // Raw HTML passes through; the host's sanitizer and the final
            // policy pass check it (01 §3.2 steps 1 and 7).
            _ => {
                if self.annotated || !head.is_empty() {
                    format!("<div{head}>{slice}</div>")
                } else {
                    slice.to_owned()
                }
            }
        };
        let spans: String = self
            .part
            .anchor_starts
            .get(&a)
            .into_iter()
            .flatten()
            .map(|x| anchor_span(x))
            .collect();
        if !self.annotated {
            let _ = write!(out.line(), "{pad}{spans}{inner}");
            return;
        }
        let marks: String = self
            .part
            .ends_after
            .get(&a)
            .into_iter()
            .flatten()
            .map(|x| marker_html(x, self.numbers.get(x).copied().unwrap_or_default()))
            .collect();
        let ann_in = self.ann_in(self.seg_atoms(a));
        let _ = write!(
            out.line(),
            "{pad}<div class=\"ann-blk\"{id}{ann_in}>{spans}{inner}{marks}</div>"
        );
    }

    fn seg_atoms(&self, a: usize) -> Range<usize> {
        self.seg_of
            .get(a)
            .and_then(|&s| self.segs.get(s))
            .map_or(a..a + 1, |s| s.atoms.clone())
    }
}

/// The nearest block node containing an atom.
fn container(md: &Markdown, atom: usize) -> Option<usize> {
    let mut cur = md.atom_node.get(atom).copied().flatten();
    while let Some(n) = cur {
        let node = md.nodes.get(n)?;
        if !node.kind.is_inline() {
            return Some(n);
        }
        cur = node.parent;
    }
    None
}

/// A picture, with `width` and `height` when its size is known (R7,
/// DEC-15: they keep the layout from shifting as it loads).
fn img_html(src: &str, alt: &str, title: &str, size: Option<(u32, u32)>) -> String {
    let title = if title.is_empty() {
        String::new()
    } else {
        format!(" title=\"{}\"", esc(title))
    };
    let size = size
        .map(|(w, h)| format!(" width=\"{w}\" height=\"{h}\""))
        .unwrap_or_default();
    format!(
        "<img src=\"{}\" alt=\"{}\"{title}{size}>",
        esc(src),
        esc(alt)
    )
}

/// Formula atom `i`'s TeX: inline without its `$`, display without its
/// `$$` and stripped (the checker's `tex`), container prefixes removed
/// ([`Markdown::formula_tex`]).
fn math_tex<'a>(md: &Markdown, clean: &'a str, i: usize) -> std::borrow::Cow<'a, str> {
    let tex = md.formula_tex(clean, i);
    if md
        .atoms
        .get(i)
        .is_some_and(|a| a.kind == AtomKind::DisplayMath)
    {
        match tex {
            std::borrow::Cow::Borrowed(t) => std::borrow::Cow::Borrowed(py_strip(t)),
            std::borrow::Cow::Owned(t) => std::borrow::Cow::Owned(py_strip(&t).to_owned()),
        }
    } else {
        tex
    }
}

/// Inline rendering (the checker's `inline_html`): elements opened and
/// closed around segments, anchor spans before a segment, numbers after it.
struct Inline<'a> {
    md: &'a Markdown,
    clean: &'a str,
    segs: &'a [Segment],
    /// Segment attributes, from the part's cover sets.
    attrs: &'a SegAttrs<'a>,
    /// The article's byte budget.
    budget: &'a Budget,
    anchor_starts: &'a BTreeMap<usize, Vec<String>>,
    ends_after: &'a BTreeMap<usize, Vec<String>>,
    numbers: &'a BTreeMap<String, usize>,
    annotated: bool,
    /// The citations' markup: markers, and APA groups by first atom.
    cites: Option<&'a Markup>,
    /// The loaded site, which sizes pictures (R7).
    media: Option<&'a dyn Embeds>,
    /// The page's links to the author's own entries (spec §7.9).
    links: Option<&'a dyn Links>,
}

impl Inline<'_> {
    /// Writes segments `segs` at the end of `out`.
    fn run(&self, out: &mut String, segs: Range<usize>) {
        let mut cur: &[usize] = &[];
        for sg in self.segs.get(segs).into_iter().flatten() {
            if self.budget.passed(out.len()) {
                return;
            }
            let path = sg.path.as_slice();
            let common = cur.iter().zip(path).take_while(|(a, b)| a == b).count();
            for &el in cur.get(common..).unwrap_or_default().iter().rev() {
                out.push_str(&self.close_tag(el));
            }
            for &el in path.get(common..).unwrap_or_default() {
                out.push_str(&self.open_tag(el));
            }
            cur = path;
            for x in self
                .anchor_starts
                .get(&sg.atoms.start)
                .into_iter()
                .flatten()
            {
                out.push_str(&anchor_span(x));
            }
            if self.annotated {
                out.push_str("<span");
                out.push_str(&self.attrs.of(sg.atoms.start));
                out.push('>');
            }
            // An APA group is one parenthetical (N-CITE-GROUP, DEC-15);
            // a Chicago group keeps its markers and the whitespace.
            match self.cites.and_then(|c| c.groups.get(&sg.atoms.start)) {
                Some(group) if sg.atoms.len() > 1 => out.push_str(group),
                _ => {
                    for a in sg.atoms.clone() {
                        self.atom(out, a);
                    }
                }
            }
            if self.annotated {
                out.push_str("</span>");
            }
            let last = sg.atoms.end.saturating_sub(1);
            for x in self.ends_after.get(&last).into_iter().flatten() {
                out.push_str(&marker_html(
                    x,
                    self.numbers.get(x).copied().unwrap_or_default(),
                ));
            }
        }
        for &el in cur.iter().rev() {
            out.push_str(&self.close_tag(el));
        }
    }

    /// The `href` of a link to `dest`, or `None` when it leads to no page
    /// on the site (spec §7.9); as written without a loaded site.
    fn href<'d>(&self, dest: &'d str) -> Option<std::borrow::Cow<'d, str>> {
        match self.links.map(|l| l.resolve(dest)) {
            None | Some(Link::AsWritten) => Some(dest.into()),
            Some(Link::To(url)) => Some(url.into()),
            Some(Link::Gone) => None,
        }
    }

    fn open_tag(&self, n: usize) -> String {
        match self.md.nodes.get(n).map(|x| &x.kind) {
            Some(NodeKind::Strong) => "<strong>".to_owned(),
            Some(NodeKind::Emphasis) => "<em>".to_owned(),
            Some(NodeKind::Strikethrough) => "<del>".to_owned(),
            Some(NodeKind::Link(link)) => {
                let Some(href) = self.href(&link.dest) else {
                    // The words stay without a link, and the element keeps
                    // its place (spec §7.9). Its title told of the target.
                    return "<a>".to_owned();
                };
                let title = if link.title.is_empty() {
                    String::new()
                } else {
                    format!(" title=\"{}\"", esc(&link.title))
                };
                format!("<a href=\"{}\"{title}>", esc(&href))
            }
            _ => String::new(),
        }
    }

    fn close_tag(&self, n: usize) -> String {
        match self.md.nodes.get(n).map(|x| &x.kind) {
            Some(NodeKind::Strong) => "</strong>".to_owned(),
            Some(NodeKind::Emphasis) => "</em>".to_owned(),
            Some(NodeKind::Strikethrough) => "</del>".to_owned(),
            Some(NodeKind::Link(_)) => "</a>".to_owned(),
            _ => String::new(),
        }
    }

    /// Writes atom `i` at the end of `out`: text straight in, the rest
    /// through [`Inline::atom_html`].
    fn atom(&self, out: &mut String, i: usize) {
        let Some(a) = self.md.atoms.get(i) else {
            return;
        };
        let slice = self.clean.get(a.start..a.end).unwrap_or_default();
        match a.kind {
            AtomKind::Char if self.md.hard_breaks.contains(&a.start) => {}
            AtomKind::Char => esc_into(out, slice),
            AtomKind::Escape => esc_into(out, slice.get(1..).unwrap_or_default()),
            AtomKind::Entity => esc_into(out, self.md.entity_text(a.start).unwrap_or(slice)),
            _ => out.push_str(&self.atom_html(i)),
        }
    }

    fn atom_html(&self, i: usize) -> String {
        let Some(a) = self.md.atoms.get(i) else {
            return String::new();
        };
        let slice = self.clean.get(a.start..a.end).unwrap_or_default();
        match a.kind {
            AtomKind::Char if self.md.hard_breaks.contains(&a.start) => String::new(),
            AtomKind::Char => esc(slice),
            AtomKind::Escape => esc(slice.get(1..).unwrap_or_default()),
            AtomKind::Entity => esc(self.md.entity_text(a.start).unwrap_or(slice)),
            // `<br>` alone: the line feed is the break (the runner reads
            // `<br>` as the checker's `\` and line feed).
            AtomKind::SoftBreak if self.md.hard_breaks.contains(&a.start) => "<br>".to_owned(),
            // A heading's soft break is a space, as in the model, so a
            // setext heading over two lines renders as its ATX form.
            AtomKind::SoftBreak if self.md.in_heading(i) => " ".to_owned(),
            AtomKind::SoftBreak => "\n".to_owned(),
            AtomKind::InlineMath => format!(
                "<span class=\"math math-inline\">{}</span>",
                esc(&math_tex(self.md, self.clean, i))
            ),
            AtomKind::DisplayMath => format!(
                "<span class=\"math math-display\">{}</span>",
                esc(&math_tex(self.md, self.clean, i))
            ),
            AtomKind::CodeSpan => format!(
                "<code>{}</code>",
                esc(
                    &markdown::code_span_text(&self.md.unprefixed(self.clean, i, slice))
                        .replace('\n', " ")
                )
            ),
            AtomKind::Image => {
                let img = self.md.image(i);
                let (src, title) = img.map_or(("", ""), |x| (x.dest.as_str(), x.title.as_str()));
                let size = self.media.and_then(|m| m.image_size(src));
                img_html(src, &self.md.image_alt(self.clean, i), title, size)
            }
            // A marker (spec §7.3); a citation in an APA group is written
            // with its group.
            AtomKind::Cite => self
                .cites
                .and_then(|c| c.markers.get(&i))
                .cloned()
                .unwrap_or_default(),
            AtomKind::Autolink => {
                let url = slice
                    .get(1..slice.len().saturating_sub(1))
                    .unwrap_or_default();
                let href = if url.contains(':') {
                    url.to_owned()
                } else {
                    format!("mailto:{url}")
                };
                match self.href(&href) {
                    Some(href) => format!("<a href=\"{}\">{}</a>", esc(&href), esc(url)),
                    None => format!("<a>{}</a>", esc(url)),
                }
            }
            // Raw HTML passes through (01 §3.2 steps 1 and 7 check it).
            AtomKind::InlineHtml => self.md.unprefixed(self.clean, i, slice).into_owned(),
            _ => String::new(),
        }
    }
}

/// The plain text of atoms `range` of a part (the checker's `plain_text`):
/// formulas as TeX, code as its text, pictures as their alt text; raw HTML,
/// autolinks, citations and embeds dropped; a space between blocks;
/// whitespace collapsed.
pub fn plain_text(md: &Markdown, clean: &str, range: Range<usize>) -> String {
    let mut s = String::new();
    let mut prev: Option<Leaf> = None;
    for i in range {
        let Some(a) = md.atoms.get(i) else { break };
        let leaf = segments::leaf_of(md, i);
        if prev.is_some_and(|p| p != leaf) {
            s.push(' ');
        }
        prev = Some(leaf);
        let slice = clean.get(a.start..a.end).unwrap_or_default();
        match a.kind {
            AtomKind::Char if md.hard_breaks.contains(&a.start) => {}
            AtomKind::Char => s.push_str(slice),
            AtomKind::Escape => s.push_str(slice.get(1..).unwrap_or_default()),
            AtomKind::Entity => s.push_str(md.entity_text(a.start).unwrap_or(slice)),
            AtomKind::SoftBreak => s.push('\n'),
            AtomKind::InlineMath | AtomKind::DisplayMath => s.push_str(&math_tex(md, clean, i)),
            AtomKind::CodeSpan => {
                let code = md.unprefixed(clean, i, slice);
                s.push_str(&markdown::code_span_text(&code).replace('\n', " "));
            }
            AtomKind::CodeBlock => s.push_str(md.code_block(i).map_or("", |c| c.text.as_str())),
            AtomKind::Image => s.push_str(&md.image_alt(clean, i)),
            _ => {}
        }
    }
    s.split(is_py_space)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A part's whole plain text.
pub fn part_text(p: &PartDoc) -> String {
    plain_text(&p.md, p.clean(), 0..p.md.atoms.len())
}

/// The screen-reader excerpt of an annotation (spec §3.2): its plain text,
/// cut to the first and last five words when longer than twelve.
pub fn excerpt(doc: &Doc, id: &str) -> String {
    let Some(span) = doc.ann.get(id) else {
        return String::new();
    };
    let Some(p) = doc.part(span.part) else {
        return String::new();
    };
    let words_of = |r: Range<usize>| -> Vec<String> {
        plain_text(&p.md, p.clean(), r)
            .split(' ')
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (gs, ge) = (span.gs, span.ge);
    // Read windows at both ends, doubling, rather than the whole span for
    // every note (04 M9). A window's word at the cut may be partial, so a
    // window counts only when it holds a whole word beyond those it gives.
    let mut w = 256;
    while w < ge - gs {
        let head = words_of(gs..gs + w);
        let tail = words_of(ge - w..ge);
        if head.len() >= 14 && tail.len() >= 6 {
            let first = head.get(..5).unwrap_or_default().join(" ");
            let last = tail.get(tail.len() - 5..).unwrap_or_default().join(" ");
            return format!("{first} \u{2026} {last}");
        }
        w *= 2;
    }
    let words = words_of(gs..ge);
    if words.len() <= 12 {
        return words.join(" ");
    }
    let head = words.get(..5).unwrap_or_default().join(" ");
    let tail = words.get(words.len() - 5..).unwrap_or_default().join(" ");
    format!("{head} \u{2026} {tail}")
}

/// Cuts plain text to at most `limit` characters at a word boundary, ending
/// in "…" (N-META description).
pub fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let cut: String = text.chars().take(limit.saturating_sub(1)).collect();
    let kept = match cut.rfind(' ') {
        Some(k) => cut.get(..k).unwrap_or_default(),
        None => cut.as_str(),
    };
    format!("{kept}\u{2026}")
}

/// The description length for link previews (N-META).
pub const DESCRIPTION_CHARS: usize = 160;

/// The summary that stands in for a missing front-matter description: the
/// subtitle's plain text, else the body's, clipped (N-META).
pub fn summary(doc: &Doc) -> String {
    let sub = doc
        .part(PartName::Subtitle)
        .map(part_text)
        .unwrap_or_default();
    if !sub.is_empty() {
        return sub;
    }
    clip(
        &doc.part(PartName::Body).map(part_text).unwrap_or_default(),
        DESCRIPTION_CHARS,
    )
}

/// Head metadata derived from the entry (N-META, AN20; the checker's
/// `page_meta`). Site-level values come from site configuration.
pub fn page_meta(doc: &Doc) -> HeadMeta {
    let header = doc.header.as_ref();
    let title = doc.part(PartName::Title).map(part_text).unwrap_or_default();
    let description = header
        .and_then(|h| h.description.as_deref())
        .map(py_strip)
        .filter(|d| !d.is_empty())
        .map_or_else(|| summary(doc), str::to_owned);
    let mut meta = HeadMeta {
        title,
        description: Some(description),
        image: None,
        image_alt: None,
        published: header
            .and_then(|h| h.date)
            .map(|d| d.to_datetime().to_string()),
        modified: header
            .and_then(|h| h.updated)
            .map(|d| d.to_datetime().to_string()),
    };
    if let Some(img) = header
        .and_then(|h| h.image.clone())
        .filter(|i| !i.is_empty())
    {
        meta.image = Some(img);
        meta.image_alt = Some(header.and_then(|h| h.image_alt.clone()).unwrap_or_default());
    } else if let Some(body) = doc.part(PartName::Body) {
        let pic = body
            .md
            .blocks
            .iter()
            .find(|b| b.kind == BlockKind::Picture)
            .and_then(|b| body.md.image(b.atom));
        if let Some(pic) = pic {
            meta.image = Some(pic.dest.clone());
            meta.image_alt = Some(body.md.image_alt(body.clean(), pic.atom).into_owned());
        }
    }
    meta
}

mod fragment;
pub(crate) use fragment::fragment_html;

#[cfg(test)]
mod tests;
