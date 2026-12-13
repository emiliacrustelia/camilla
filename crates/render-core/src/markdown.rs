//! Layer 3, Markdown and math (spec §1.2 step 4, §1.7, §1.8; 01 §3.1 row
//! "Markdown"; DEC-16 and S13: pulldown-cmark 0.13.6 with render-core's own
//! `$`/`$$` tokenizer through a two-pass mask).
//!
//! [`parse`] turns a part's clean text into **content atoms** with byte
//! ranges in that text (spec §1.7), plus the derived blocks (picture,
//! display math, embed) and the images.
//!
//! **Profiles** (01 §3.1, phase 06 decisions 4 and 5):
//!
//! - [`Profile::Block`] (the body) and [`Profile::Fragment`]: CommonMark
//!   plus GFM tables, task lists and strikethrough. GFM footnotes, autolink
//!   literals, pulldown's math, wikilinks, smart punctuation, heading
//!   attributes and metadata blocks are off. A link reference definition
//!   whose label starts with `^` (a body line `[^a]: …`, which the canonical
//!   serializer never writes) is literal text, not a definition (spec §1.6).
//! - [`Profile::Inline`] (title, subtitle): one paragraph of inline content.
//!   Block syntax is literal text (`# x` stays text); leading and trailing
//!   blank lines are ignored, and an inner blank line is reported in
//!   [`Markdown::blank_lines`] (E-ENV, spec §1.3). pulldown-cmark has no
//!   inline mode, so each line is parsed behind a U+00A0 prefix: CommonMark
//!   treats NBSP as whitespace for emphasis flanking (like a line start), but
//!   it is not indentation and starts no block. The prefix atoms are then
//!   dropped and the ranges shifted back.
//! - [`Profile::Note`]: a note's inline content, parsed like `Inline`.
//!
//! **Atoms** (spec §1.7, S13 adapter rules, decisions 3 and 9): each literal
//! character; a backslash escape or an entity as one atom; a soft break
//! (one atom on its `\n`); a formula, delimiters included; a code span,
//! backticks included; a fenced code block from its opening fence to the end
//! of its closing fence line, without the line feed (an indented one from
//! its first to its last content character); an image, a `cite:` citation
//! or a `tx:`/`ex:` embed as one atom; a raw HTML tag; an autolink; a
//! thematic break; an HTML block as one atom. Task-list markers, emphasis
//! delimiters that pair, link syntax and the spaces and tabs at line edges
//! are syntax. Unpaired emphasis delimiters are text. A hard break `\`+LF is
//! a text atom `\` plus a soft break; a two-space hard break is a soft break
//! whose trailing spaces are syntax (decision 3, as the checker does).
//!
//! Atoms are sorted, non-overlapping and on character boundaries.

use std::collections::BTreeMap;
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};

use crate::Profile;
use crate::math::{self, Formula, Shape};
use crate::unicode::{is_py_blank, is_py_space, py_strip};

/// What a content atom is (spec §1.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AtomKind {
    /// One literal character.
    Char,
    /// A backslash escape such as `\*` (two bytes).
    Escape,
    /// An entity or numeric character reference such as `&amp;`.
    Entity,
    /// A soft line break (one atom on the `\n`; decision 3 for hard breaks).
    SoftBreak,
    /// `$…$`, delimiters included (spec §1.8).
    InlineMath,
    /// `$$…$$`, delimiters included (spec §1.8).
    DisplayMath,
    /// An inline code span, backticks included (AN16).
    CodeSpan,
    /// A code block (AN16).
    CodeBlock,
    /// An image `![alt](src)`.
    Image,
    /// A citation `![locator](cite:key)` (draft 3, §7.3): always inline.
    Cite,
    /// A transclusion `![](tx:…)` or excerpt `![](ex:…)` embed (§7.2, §7.5).
    Embed,
    /// A raw HTML tag.
    InlineHtml,
    /// An autolink `<https://…>` or `<me@example.org>`.
    Autolink,
    /// A thematic break.
    ThematicBreak,
    /// An HTML block (S13: one atom).
    HtmlBlock,
}

impl AtomKind {
    /// Whether a marker inside this atom is E-MATH (AN8).
    pub fn is_formula(self) -> bool {
        matches!(self, AtomKind::InlineMath | AtomKind::DisplayMath)
    }

    /// Whether a marker inside this atom is E-CODE (AN16).
    pub fn is_code(self) -> bool {
        matches!(self, AtomKind::CodeSpan | AtomKind::CodeBlock)
    }
}

/// One content atom: a byte range in the part's clean text (spec §1.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Atom {
    /// The first byte.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
    /// What it is.
    pub kind: AtomKind,
}

/// A block derived from a paragraph whose only atom is special (spec §1.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlockKind {
    /// The paragraph's only atom is an image.
    Picture,
    /// The paragraph's only atom is a display formula.
    DisplayMath,
    /// The paragraph's only atom is a `tx:` or `ex:` embed.
    Embed,
}

/// A derived block: a paragraph and its one atom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DerivedBlock {
    /// What the paragraph becomes.
    pub kind: BlockKind,
    /// Index of the atom in [`Markdown::atoms`].
    pub atom: usize,
}

/// An image, citation or embed atom's destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef {
    /// Index of the atom in [`Markdown::atoms`].
    pub atom: usize,
    /// The destination as the Markdown parser decodes it (escapes and
    /// entities resolved; a reference image's definition).
    pub dest: String,
    /// For an inline image, the destination as written, up to the first `)`
    /// and stripped, as the checker reads it (phase 06 decision 7). The atom
    /// kind is decided on this text; `None` for a reference image, whose
    /// kind is decided on [`ImageRef::dest`].
    pub raw_dest: Option<String>,
    /// The alt text as written (between `![` and `]`), in clean offsets.
    pub alt: Range<usize>,
}

/// The result of [`parse`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Markdown {
    /// The content atoms, sorted and non-overlapping (spec §1.7).
    pub atoms: Vec<Atom>,
    /// Derived blocks (block profiles only), in document order.
    pub blocks: Vec<DerivedBlock>,
    /// Images, citations and embeds, in document order.
    pub images: Vec<ImageRef>,
    /// Inline profile: inner blank lines (E-ENV, spec §1.3), as clean
    /// ranges without the line feed.
    pub blank_lines: Vec<Range<usize>>,
    /// Decoded text of entity atoms, by atom start.
    entities: BTreeMap<usize, String>,
}

/// The gap a marker at clean offset `offset` maps to (spec §1.7): the
/// number of atoms that end at or before it. `Err(k)` when atom `k` has
/// `start < offset < end` (E-MATH, E-CODE or E-ATOM by its kind).
pub fn gap(atoms: &[Atom], offset: usize) -> Result<usize, usize> {
    let g = atoms.partition_point(|a| a.end <= offset);
    match atoms.get(g) {
        Some(a) if a.start < offset => Err(g),
        _ => Ok(g),
    }
}

impl Markdown {
    /// The formula atoms over the formula budget (DEC-17): the atom's index
    /// and why. `text` is the clean text this was parsed from.
    pub fn over_budget(&self, text: &str) -> Vec<(usize, math::OverBudget)> {
        self.atoms
            .iter()
            .enumerate()
            .filter_map(|(i, a)| {
                let d = match a.kind {
                    AtomKind::InlineMath => 1,
                    AtomKind::DisplayMath => 2,
                    _ => return None,
                };
                let tex = text.get(a.start + d..a.end.saturating_sub(d))?;
                math::check_budget(tex).map(|why| (i, why))
            })
            .collect()
    }

    /// The text an atom stands for: a character, an escape's character, an
    /// entity's decoded text; formulas as TeX without delimiters; a code
    /// span's content; an image's alt text as written; nothing for raw HTML,
    /// autolinks, citations, embeds, breaks between blocks and code blocks'
    /// fences.
    fn atom_text<'a>(&'a self, text: &'a str, index: usize, atom: &Atom) -> &'a str {
        let slice = text.get(atom.start..atom.end).unwrap_or_default();
        match atom.kind {
            AtomKind::Char => slice,
            AtomKind::Escape => slice.get(1..).unwrap_or_default(),
            AtomKind::Entity => self.entities.get(&atom.start).map_or(slice, String::as_str),
            AtomKind::SoftBreak => " ",
            AtomKind::InlineMath => slice
                .get(1..slice.len().saturating_sub(1))
                .unwrap_or_default(),
            AtomKind::DisplayMath => py_strip(
                slice
                    .get(2..slice.len().saturating_sub(2))
                    .unwrap_or_default(),
            ),
            AtomKind::CodeSpan => code_span_content(slice),
            AtomKind::Image => self
                .images
                .iter()
                .find(|i| i.atom == index)
                .and_then(|i| text.get(i.alt.clone()))
                .unwrap_or_default(),
            AtomKind::CodeBlock
            | AtomKind::Cite
            | AtomKind::Embed
            | AtomKind::InlineHtml
            | AtomKind::Autolink
            | AtomKind::ThematicBreak
            | AtomKind::HtmlBlock => "",
        }
    }

    /// The atoms as plain text, whitespace collapsed (as the checker's
    /// `plain_text`): formulas as their TeX source without delimiters,
    /// images as their alt text, raw HTML, citations and embeds dropped.
    pub fn plain_text(&self, text: &str) -> String {
        let mut out = String::new();
        let mut prev_end: Option<usize> = None;
        for (i, a) in self.atoms.iter().enumerate() {
            if let Some(p) = prev_end
                && text.get(p..a.start).is_some_and(|gap| gap.contains('\n'))
            {
                out.push(' '); // a block boundary
            }
            let piece = self.atom_text(text, i, a);
            if a.kind == AtomKind::CodeSpan {
                out.push_str(&piece.replace('\n', " "));
            } else {
                out.push_str(piece);
            }
            prev_end = Some(a.end);
        }
        out.split(is_py_space)
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A code span's content: the backtick runs removed and, as CommonMark
/// does, one space stripped from each side when both sides have one and the
/// content isn't all spaces.
fn code_span_content(slice: &str) -> &str {
    let n = slice.bytes().take_while(|&b| b == b'`').count();
    let inner = slice
        .get(n..slice.len().saturating_sub(n))
        .unwrap_or_default();
    if inner.len() >= 2
        && inner.starts_with(' ')
        && inner.ends_with(' ')
        && !inner.bytes().all(|b| b == b' ')
    {
        inner.get(1..inner.len() - 1).unwrap_or(inner)
    } else {
        inner
    }
}

/// The parser options for every profile (01 §3.1, S13): GFM tables, task
/// lists and strikethrough; everything else off.
fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// How often a `^` reference definition is neutralised and the text parsed
/// again. pulldown-cmark keeps only the first definition of a label, so each
/// round removes at least one; the cap keeps adversarial input linear.
const MAX_DEFINITION_ROUNDS: usize = 8;

/// Parses a part's clean text with a profile (spec §1.2 step 4).
pub fn parse(text: &str, profile: Profile) -> Markdown {
    match profile {
        Profile::Block | Profile::Fragment => parse_block(text),
        Profile::Inline => parse_inline(text, true),
        Profile::Note => parse_inline(text, false),
    }
}

fn parse_block(text: &str) -> Markdown {
    let input = suppress_caret_definitions(text);
    let walked = run(&input);
    let mut md = Markdown {
        entities: walked.entities.into_iter().collect(),
        ..Markdown::default()
    };
    md.atoms = walked.atoms;
    for img in walked.images {
        if let Ok(atom) = md.atoms.binary_search_by_key(&img.start, |a| a.start) {
            md.images.push(ImageRef {
                atom,
                dest: img.dest,
                raw_dest: img.raw_dest,
                alt: img.alt,
            });
        }
    }
    for p in &walked.paragraphs {
        let first = md.atoms.partition_point(|a| a.start < p.start);
        let Some(a) = md.atoms.get(first) else {
            continue;
        };
        let alone = a.start < p.end && md.atoms.get(first + 1).is_none_or(|b| b.start >= p.end);
        let kind = match a.kind {
            AtomKind::Image => Some(BlockKind::Picture),
            AtomKind::DisplayMath => Some(BlockKind::DisplayMath),
            AtomKind::Embed => Some(BlockKind::Embed),
            _ => None,
        };
        if let (true, Some(kind)) = (alone, kind) {
            md.blocks.push(DerivedBlock { kind, atom: first });
        }
    }
    md
}

/// Spec §1.6, decision 5: a link reference definition whose label starts
/// with `^` is literal text in title, subtitle and body. Its `[` is replaced
/// by `x` in the parser's input (same length, so offsets are unchanged); the
/// replaced byte is still one character atom of the clean text.
fn suppress_caret_definitions(text: &str) -> String {
    let mut input = text.to_owned();
    for _ in 0..MAX_DEFINITION_ROUNDS {
        let starts: Vec<usize> = {
            let parser = Parser::new_ext(&input, options());
            let mut v: Vec<usize> = parser
                .reference_definitions()
                .iter()
                .filter(|(label, _)| label.starts_with('^'))
                .map(|(_, def)| def.span.start)
                .filter(|&s| input.as_bytes().get(s) == Some(&b'['))
                .collect();
            v.sort_unstable();
            v
        };
        if starts.is_empty() {
            break;
        }
        let mut bytes = input.into_bytes();
        for s in starts {
            if let Some(b) = bytes.get_mut(s) {
                *b = b'x';
            }
        }
        // An ASCII byte replaced another ASCII byte, so this is still UTF-8.
        match String::from_utf8(bytes) {
            Ok(s) => input = s,
            Err(e) => {
                input = String::from_utf8_lossy(e.as_bytes()).into_owned();
                break;
            }
        }
    }
    input
}

/// Both passes of the mask (S13): parse with math off, tokenize, parse the
/// masked copy, merge.
fn run(input: &str) -> Walk {
    let pass1 = walk(input);
    let formulas = math::tokenize(input, &pass1.shape);
    if formulas.is_empty() {
        return pass1;
    }
    let masked = math::mask(input, &formulas);
    let mut pass2 = walk(&masked);
    pass2.atoms = merge(pass2.atoms, &formulas);
    pass2
        .images
        .retain(|img| !overlaps_formula(&formulas, img.start, img.end));
    pass2
        .entities
        .retain(|(start, _)| !overlaps_formula(&formulas, *start, start.saturating_add(1)));
    pass2
}

/// Whether `[start, end)` overlaps a formula. `formulas` are sorted and
/// disjoint, so a binary search finds the only candidate: O(log m) per
/// query instead of a scan of every formula (security review finding 3,
/// 04 M9).
fn overlaps_formula(formulas: &[Formula], start: usize, end: usize) -> bool {
    let i = formulas.partition_point(|f| f.end <= start);
    formulas.get(i).is_some_and(|f| f.start < end)
}

/// Pass-2 atoms that touch a formula are dropped and the formula atoms
/// added (one sweep: both lists are sorted).
fn merge(atoms: Vec<Atom>, formulas: &[Formula]) -> Vec<Atom> {
    let mut out = Vec::with_capacity(atoms.len() + formulas.len());
    let mut f = 0;
    for a in atoms {
        while formulas.get(f).is_some_and(|x| x.end <= a.start) {
            f += 1;
        }
        let hit = formulas
            .get(f)
            .is_some_and(|x| x.start < a.end && a.start < x.end);
        if !hit {
            out.push(a);
        }
    }
    out.extend(formulas.iter().map(|x| Atom {
        start: x.start,
        end: x.end,
        kind: if x.display {
            AtomKind::DisplayMath
        } else {
            AtomKind::InlineMath
        },
    }));
    out.sort();
    out
}

// --------------------------------------------------------------------------
// Inline profile: each line behind an NBSP (decision 4)
// --------------------------------------------------------------------------

const NBSP: &str = "\u{a0}";

/// One line of the inline profile's parser input.
#[derive(Debug, Clone, Copy)]
struct VLine {
    /// Offset of the NBSP prefix in the parser input.
    v_start: usize,
    /// Clean offset of the line's first byte (before its leading blanks).
    line_start: usize,
    /// Clean offset of the trimmed content.
    content_start: usize,
    /// Length of the trimmed content.
    content_len: usize,
    /// Clean offset of the line's terminator (`\n` or `\r`), if any.
    terminator: Option<usize>,
}

fn parse_inline(text: &str, report_blank_lines: bool) -> Markdown {
    // Rows as the checker sees them: split on '\n', a final '\n' makes no
    // row; leading and trailing blank rows are ignored.
    let mut rows: Vec<(usize, &str)> = Vec::new();
    let mut off = 0;
    for piece in text.split('\n') {
        rows.push((off, piece));
        off += piece.len() + 1;
    }
    if text.ends_with('\n') || text.is_empty() {
        rows.pop();
    }
    let first = rows.iter().position(|(_, r)| !is_py_blank(r));
    let last = rows.iter().rposition(|(_, r)| !is_py_blank(r));
    let mut md = Markdown::default();
    let (Some(first), Some(last)) = (first, last) else {
        return md;
    };
    let rows = rows.get(first..=last).unwrap_or_default();

    let mut input = String::new();
    let mut lines: Vec<VLine> = Vec::new();
    for &(row_start, row) in rows {
        if report_blank_lines && is_py_blank(row) {
            md.blank_lines.push(row_start..row_start + row.len());
        }
        let row_end = row_start + row.len();
        let mut sub_start = row_start;
        for (k, sub) in row.split('\r').enumerate() {
            if k > 0 {
                sub_start += 1;
            }
            let lead = sub.len() - sub.trim_start_matches([' ', '\t']).len();
            let content = sub.trim_matches([' ', '\t']);
            let sub_end = sub_start + sub.len();
            let terminator = if sub_end < row_end {
                Some(sub_end) // a '\r' inside the row
            } else if text.as_bytes().get(row_end) == Some(&b'\n') {
                Some(row_end)
            } else {
                None
            };
            lines.push(VLine {
                v_start: input.len(),
                line_start: sub_start,
                content_start: sub_start + lead,
                content_len: content.len(),
                terminator,
            });
            input.push_str(NBSP);
            input.push_str(content);
            if let Some(t) = terminator
                && let Some(c) = text.get(t..t + 1)
            {
                input.push_str(c);
            }
            sub_start = sub_end;
        }
    }

    let walked = run(&input);
    let map = |p: usize, is_start: bool| -> Option<usize> {
        let i = lines.partition_point(|l| l.v_start <= p);
        let l = lines.get(i.checked_sub(1)?)?;
        let prefix_end = l.v_start + NBSP.len();
        if p < prefix_end {
            return if is_start { None } else { Some(l.line_start) };
        }
        let rel = p - prefix_end;
        if rel < l.content_len || (rel == l.content_len && !is_start) {
            Some(l.content_start + rel)
        } else if rel == l.content_len {
            l.terminator
        } else {
            l.terminator.map(|t| t + 1)
        }
    };
    for a in &walked.atoms {
        if let (Some(start), Some(end)) = (map(a.start, true), map(a.end, false))
            && start < end
        {
            md.atoms.push(Atom {
                start,
                end,
                kind: a.kind,
            });
        }
    }
    md.atoms.sort();
    for (start, decoded) in walked.entities {
        if let Some(s) = map(start, true) {
            md.entities.insert(s, decoded);
        }
    }
    for img in walked.images {
        let Some(start) = map(img.start, true) else {
            continue;
        };
        let alt = match (map(img.alt.start, true), map(img.alt.end, false)) {
            (Some(s), Some(e)) if s <= e => s..e,
            _ => start..start,
        };
        if let Ok(atom) = md.atoms.binary_search_by_key(&start, |a| a.start) {
            md.images.push(ImageRef {
                atom,
                dest: img.dest,
                raw_dest: img.raw_dest,
                alt,
            });
        }
    }
    md
}

// --------------------------------------------------------------------------
// The event walker: pulldown-cmark events -> atoms and the pass-1 shape
// --------------------------------------------------------------------------

#[derive(Debug, Default)]
struct RawImage {
    start: usize,
    end: usize,
    dest: String,
    raw_dest: Option<String>,
    alt: Range<usize>,
}

#[derive(Debug, Default)]
struct Walk {
    atoms: Vec<Atom>,
    entities: Vec<(usize, String)>,
    shape: Shape,
    paragraphs: Vec<Range<usize>>,
    images: Vec<RawImage>,
}

/// An open block, for the tight-list-item containers of the tokenizer.
#[derive(Debug)]
struct Block {
    item: bool,
    /// The item's start: its first run of text starts there, so an escape
    /// at the start of the text is seen whole.
    item_start: usize,
    /// The current run of inline content directly in the item.
    run: Option<Range<usize>>,
    /// No run has started and no nested block has been seen yet.
    fresh: bool,
}

fn is_block_tag(tag: &Tag<'_>) -> bool {
    !matches!(
        tag,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

fn is_block_end(tag: &TagEnd) -> bool {
    !matches!(
        tag,
        TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Superscript
            | TagEnd::Subscript
            | TagEnd::Link
            | TagEnd::Image
    )
}

fn close_run(block: &mut Block, leaves: &mut Vec<Range<usize>>) {
    block.fresh = false;
    if let Some(run) = block.run.take()
        && run.start < run.end
    {
        leaves.push(run);
    }
}

fn trim_end_len(s: &str, chars: &[char]) -> usize {
    s.trim_end_matches(chars).len()
}

fn image_kind(dest: &str) -> AtomKind {
    if dest.starts_with("cite:") {
        AtomKind::Cite
    } else if dest.starts_with("tx:") || dest.starts_with("ex:") {
        AtomKind::Embed
    } else {
        AtomKind::Image
    }
}

fn walk(input: &str) -> Walk {
    let mut w = Walk::default();
    let mut opaque = 0usize;
    let mut blocks: Vec<Block> = Vec::new();
    let bytes = input.as_bytes();
    for (ev, r) in Parser::new_ext(input, options()).into_offset_iter() {
        if opaque > 0 {
            match ev {
                Event::Start(_) => opaque += 1,
                Event::End(_) => opaque -= 1,
                _ => {}
            }
            continue;
        }
        let boundary = match &ev {
            Event::Start(t) => is_block_tag(t),
            Event::End(t) => is_block_end(t),
            Event::Rule => true,
            _ => false,
        };
        if let Some(top) = blocks.last_mut().filter(|b| b.item) {
            if boundary {
                close_run(top, &mut w.shape.leaves);
            } else if r.start < r.end {
                let start = if top.fresh {
                    top.item_start
                } else if r.start > 0 && bytes.get(r.start - 1) == Some(&b'\\') {
                    r.start - 1 // an escape's backslash, outside the event range
                } else {
                    r.start
                };
                let run = top.run.get_or_insert(start..r.end);
                run.end = run.end.max(r.end);
            }
        }
        let last_end = w.atoms.last().map_or(0, |a| a.end);
        match ev {
            Event::Start(Tag::Item) => blocks.push(Block {
                item: true,
                item_start: r.start,
                run: None,
                fresh: true,
            }),
            Event::Start(Tag::Paragraph) => {
                w.shape.leaves.push(r.clone());
                w.paragraphs.push(r);
                blocks.push(plain_block());
            }
            Event::Start(Tag::Heading { .. } | Tag::TableCell) => {
                w.shape.leaves.push(r);
                blocks.push(plain_block());
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let slice = input.get(r.clone()).unwrap_or_default();
                let (start, end) = match kind {
                    CodeBlockKind::Fenced(_) => {
                        (r.start, r.start + trim_end_len(slice, &['\n', '\r']))
                    }
                    CodeBlockKind::Indented => {
                        let lead = slice.len() - slice.trim_start_matches([' ', '\t']).len();
                        (
                            r.start + lead,
                            r.start + trim_end_len(slice, &[' ', '\t', '\n', '\r']),
                        )
                    }
                };
                push(&mut w.atoms, start, end, AtomKind::CodeBlock);
                opaque = 1;
            }
            Event::Start(Tag::HtmlBlock) => {
                let slice = input.get(r.clone()).unwrap_or_default();
                let end = r.start + trim_end_len(slice, &[' ', '\t', '\n', '\r']);
                push(&mut w.atoms, r.start, end, AtomKind::HtmlBlock);
                opaque = 1;
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                ..
            }) => {
                let scanned = scan_link(bytes, r.start + 1, r.end);
                let raw_dest = match link_type {
                    LinkType::Inline => scanned
                        .as_ref()
                        .and_then(|s| s.dest.clone())
                        .and_then(|d| input.get(d).map(|t| py_strip(t).to_owned())),
                    _ => None,
                };
                let kind = image_kind(raw_dest.as_deref().unwrap_or(&dest_url));
                let alt = scanned.map_or(r.start..r.start, |s| s.text);
                push(&mut w.atoms, r.start, r.end, kind);
                w.shape.skips.push(r.clone());
                w.images.push(RawImage {
                    start: r.start,
                    end: r.end,
                    dest: dest_url.to_string(),
                    raw_dest,
                    alt,
                });
                opaque = 1;
            }
            Event::Start(Tag::Link {
                link_type: LinkType::Autolink | LinkType::Email,
                ..
            }) => {
                push(&mut w.atoms, r.start, r.end, AtomKind::Autolink);
                w.shape.skips.push(r);
                opaque = 1;
            }
            Event::Start(Tag::Link { .. }) => match scan_link(bytes, r.start, r.end) {
                Some(s) => w.shape.links.push((r, s.text)),
                None => w.shape.skips.push(r),
            },
            Event::Start(t) if is_block_tag(&t) => blocks.push(plain_block()),
            Event::Start(_) => {}
            Event::End(t) => {
                if is_block_end(&t)
                    && let Some(mut b) = blocks.pop()
                {
                    close_run(&mut b, &mut w.shape.leaves);
                }
            }
            Event::Text(t) => text_atoms(input, r, &t, last_end, &mut w),
            Event::Code(_) => {
                push(&mut w.atoms, r.start, r.end, AtomKind::CodeSpan);
                w.shape.skips.push(r);
            }
            Event::InlineHtml(_) | Event::Html(_) => {
                let slice = input.get(r.clone()).unwrap_or_default();
                let end = r.start + trim_end_len(slice, &[' ', '\t', '\n', '\r']);
                push(&mut w.atoms, r.start, end, AtomKind::InlineHtml);
                w.shape.skips.push(r);
            }
            Event::InlineMath(_) => push(&mut w.atoms, r.start, r.end, AtomKind::InlineMath),
            Event::DisplayMath(_) => push(&mut w.atoms, r.start, r.end, AtomKind::DisplayMath),
            Event::SoftBreak => {
                let nl = newline_in(input, &r);
                push(&mut w.atoms, nl, nl + 1, AtomKind::SoftBreak);
            }
            Event::HardBreak => {
                // Decision 3: `\`+LF is a text atom `\` plus a soft break;
                // trailing spaces are syntax.
                if bytes.get(r.start) == Some(&b'\\') {
                    push(&mut w.atoms, r.start, r.start + 1, AtomKind::Char);
                }
                let nl = newline_in(input, &r);
                push(&mut w.atoms, nl, nl + 1, AtomKind::SoftBreak);
            }
            Event::Rule => {
                let slice = input.get(r.clone()).unwrap_or_default();
                let end = r.start + trim_end_len(slice, &[' ', '\t', '\n', '\r']);
                push(&mut w.atoms, r.start, end, AtomKind::ThematicBreak);
            }
            Event::TaskListMarker(_) | Event::FootnoteReference(_) => {}
        }
    }
    w
}

fn plain_block() -> Block {
    Block {
        item: false,
        item_start: 0,
        run: None,
        fresh: false,
    }
}

/// Appends an atom if it is non-empty and after the previous one.
fn push(atoms: &mut Vec<Atom>, start: usize, end: usize, kind: AtomKind) {
    let after = atoms.last().is_none_or(|a| a.end <= start);
    if start < end && after {
        atoms.push(Atom { start, end, kind });
    }
}

/// The line ending inside a break event's range.
fn newline_in(input: &str, r: &Range<usize>) -> usize {
    input
        .get(r.clone())
        .and_then(|s| s.find(['\n', '\r']))
        .map_or(r.start, |k| r.start + k)
}

/// Character atoms for a text event (S13 adapter rules). pulldown-cmark
/// leaves an escape's backslash out of the range, so a backslash just before
/// the range that no atom covers makes the first character an escape. An
/// entity arrives as its own event whose decoded text differs.
fn text_atoms(input: &str, r: Range<usize>, decoded: &str, last_end: usize, w: &mut Walk) {
    let Some(slice) = input.get(r.clone()) else {
        return;
    };
    if slice.is_empty() {
        return;
    }
    let bytes = input.as_bytes();
    let mut i = r.start.max(last_end);
    let escaped = r.start > 0
        && last_end < r.start
        && bytes.get(r.start - 1) == Some(&b'\\')
        && bytes.get(r.start).is_some_and(u8::is_ascii_punctuation);
    if escaped {
        push(&mut w.atoms, r.start - 1, r.start + 1, AtomKind::Escape);
        i = r.start + 1;
    } else if slice.len() > 2
        && slice.starts_with('&')
        && slice.ends_with(';')
        && !slice.get(1..).unwrap_or_default().contains('&')
        && slice != decoded
    {
        push(&mut w.atoms, r.start, r.end, AtomKind::Entity);
        w.entities.push((r.start, decoded.to_owned()));
        return;
    }
    while i < r.end {
        let Some(ch) = input.get(i..).and_then(|s| s.chars().next()) else {
            break;
        };
        push(&mut w.atoms, i, i + ch.len_utf8(), AtomKind::Char);
        i += ch.len_utf8();
    }
}

/// A bracketed construct found by [`scan_link`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct Scanned {
    /// The text between the brackets.
    text: Range<usize>,
    /// For `[…](…)`: what is between the parentheses, up to the first `)`
    /// (the checker's reading, phase 06 decision 7).
    dest: Option<Range<usize>>,
}

/// The checker's `scan_link`: from the `[` at `i`, the matching `]` (escapes
/// and code spans skipped), then, if `(` follows, the destination up to the
/// first `)` on the same line.
fn scan_link(s: &[u8], i: usize, hi: usize) -> Option<Scanned> {
    if s.get(i) != Some(&b'[') {
        return None;
    }
    let hi = hi.min(s.len());
    let mut depth = 0usize;
    let mut j = i;
    while j < hi {
        match s.get(j) {
            Some(b'\\') => {
                j += 2;
                continue;
            }
            Some(b'`') => {
                let k = j + s.get(j..hi)?.iter().take_while(|&&b| b == b'`').count();
                j = match find_backticks(s, k, hi, k - j) {
                    Some(close) => close + (k - j),
                    None => k,
                };
                continue;
            }
            Some(b'[') => depth += 1,
            Some(b']') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let text = (i + 1)..j;
                    let mut dest = None;
                    if s.get(j + 1) == Some(&b'(') {
                        let from = j + 2;
                        let rel = s.get(from..hi)?.iter().position(|&b| b == b')');
                        if let Some(e) = rel.map(|k| from + k)
                            && !s.get(from..e)?.contains(&b'\n')
                        {
                            dest = Some(from..e);
                        }
                    }
                    return Some(Scanned { text, dest });
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// The checker's `find_backticks`: the next run of exactly `n` backticks.
fn find_backticks(s: &[u8], from: usize, hi: usize, n: usize) -> Option<usize> {
    let mut j = from;
    while j < hi {
        if s.get(j) == Some(&b'`') {
            let k = j + s.get(j..hi)?.iter().take_while(|&&b| b == b'`').count();
            if k - j == n {
                return Some(j);
            }
            j = k;
        } else {
            j += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    proptest::proptest! {
        /// Security review finding 3: the binary search agrees with a scan
        /// of every formula.
        #[test]
        fn m9_overlaps_formula_matches_a_scan(
            gaps in proptest::collection::vec((0usize..5, 1usize..5), 0..20),
            start in 0usize..80, len in 0usize..6,
        ) {
            let mut formulas = Vec::new();
            let mut at = 0;
            for (gap, width) in gaps {
                at += gap;
                formulas.push(Formula { start: at, end: at + width, display: false });
                at += width;
            }
            let end = start + len;
            let scan = formulas.iter().any(|f| f.start < end && start < f.end);
            proptest::prop_assert_eq!(overlaps_formula(&formulas, start, end), scan);
        }
    }

    fn kinds(text: &str, profile: Profile) -> Vec<(String, AtomKind)> {
        parse(text, profile)
            .atoms
            .iter()
            .map(|a| (text.get(a.start..a.end).unwrap_or("?").to_owned(), a.kind))
            .collect()
    }

    #[test]
    fn spec_1_7_escape_and_entity_atoms() {
        let got = kinds("a\\*b &amp; &foo;\n", Profile::Block);
        let want: Vec<(String, AtomKind)> = [
            ("a", AtomKind::Char),
            ("\\*", AtomKind::Escape),
            ("b", AtomKind::Char),
            (" ", AtomKind::Char),
            ("&amp;", AtomKind::Entity),
            (" ", AtomKind::Char),
            ("&", AtomKind::Char),
            ("f", AtomKind::Char),
            ("o", AtomKind::Char),
            ("o", AtomKind::Char),
            (";", AtomKind::Char),
        ]
        .into_iter()
        .map(|(s, k)| (s.to_owned(), k))
        .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn spec_1_7_gap() {
        let atoms = [
            Atom {
                start: 0,
                end: 1,
                kind: AtomKind::Char,
            },
            Atom {
                start: 1,
                end: 4,
                kind: AtomKind::InlineMath,
            },
        ];
        assert_eq!(gap(&atoms, 0), Ok(0));
        assert_eq!(gap(&atoms, 1), Ok(1));
        assert_eq!(gap(&atoms, 2), Err(1));
        assert_eq!(gap(&atoms, 4), Ok(2));
        assert_eq!(gap(&atoms, 9), Ok(2));
    }

    #[test]
    fn scan_link_matches_the_checker() {
        let s = b"[a [b] `]` c](u v) x";
        let got = scan_link(s, 0, s.len());
        assert_eq!(
            got,
            Some(Scanned {
                text: 1..12,
                dest: Some(14..17)
            })
        );
    }
}
