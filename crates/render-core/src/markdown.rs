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

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};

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

/// A column's alignment in a GFM table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Align {
    /// No alignment.
    None,
    /// `:--`.
    Left,
    /// `:-:`.
    Center,
    /// `--:`.
    Right,
}

/// A structural element: a block container or an inline element (spec §3.1,
/// §3.2). Atoms hang off the innermost node that contains them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    /// A paragraph (the title and subtitle are one each).
    Paragraph,
    /// An ATX or setext heading of this level (1–6).
    Heading(u8),
    /// A block quote.
    BlockQuote,
    /// A list: `Some(start)` when ordered.
    List(Option<u64>),
    /// A list item; `task` is its task-list state, if it has one.
    Item {
        /// `Some(checked)` for a task-list item.
        task: Option<bool>,
    },
    /// A GFM table: its columns' alignments, boxed so that a node stays
    /// small (04 M9).
    Table(Box<[Align]>),
    /// The table's header row.
    TableHead,
    /// A body row.
    TableRow,
    /// A cell.
    TableCell,
    /// `*…*`.
    Emphasis,
    /// `**…**`.
    Strong,
    /// `~~…~~`.
    Strikethrough,
    /// A link that isn't an autolink, boxed so that a node stays small
    /// (04 M9).
    Link(Box<LinkTarget>),
}

/// A link's destination and title ([`NodeKind::Link`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTarget {
    /// The destination as the parser decodes it.
    pub dest: String,
    /// The title, empty when none.
    pub title: String,
    /// Whether it is an inline link `[text](dest)` (notes allow no other
    /// kind, spec §1.5).
    pub inline: bool,
}

impl NodeKind {
    /// Whether this is an inline element (`strong`, `em`, `del`, `a`).
    pub fn is_inline(&self) -> bool {
        matches!(
            self,
            NodeKind::Emphasis | NodeKind::Strong | NodeKind::Strikethrough | NodeKind::Link(_)
        )
    }
}

/// One node: its kind, its byte range in the clean text and its parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// What it is.
    pub kind: NodeKind,
    /// The first byte (for a block: where its first line's content starts,
    /// after container prefixes and indentation, spec §7.1).
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
    /// The enclosing node, if any.
    pub parent: Option<usize>,
}

// A body near the source cap holds hundreds of thousands of nodes, so the
// wasm32 build fails if a node grows past 32 bytes, its size since link and
// table data were boxed (04 M9, DEC-24).
#[cfg(target_arch = "wasm32")]
const _: () = assert!(
    size_of::<Node>() <= 32,
    "a Markdown node grew past 32 bytes"
);

/// A code block's info string and content (spec §1.7, AN16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlockInfo {
    /// Index of the atom in [`Markdown::atoms`].
    pub atom: usize,
    /// The info string, trimmed; empty for an indented block.
    pub info: String,
    /// The content, each line ending in `\n`.
    pub text: String,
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
    /// The title, empty when none.
    pub title: String,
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
    /// Blocks and inline elements, in document (pre-)order; a parent comes
    /// before its children. The inline profiles have one root paragraph.
    pub nodes: Vec<Node>,
    /// For each atom, the innermost node that contains it.
    pub atom_node: Vec<Option<usize>>,
    /// Code blocks, in document order.
    pub code_blocks: Vec<CodeBlockInfo>,
    /// Start offsets of the atoms that spell a hard line break: the `\\` of
    /// a backslash break and the line ending of any hard break.
    pub hard_breaks: BTreeSet<usize>,
    /// Decoded text of entity atoms, by atom start.
    entities: BTreeMap<usize, String>,
}

/// A container whose prefix starts each continuation line inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prefix {
    /// A block quote: up to three spaces, `>` and an optional space.
    Quote,
    /// A list item: its content indent, in spaces, past the outer prefixes.
    Item(usize),
}

/// `line` without the prefixes of its containers, outermost first. A line
/// that lacks one (a lazy continuation line) keeps the rest as written.
fn strip_prefixes<'a>(line: &'a str, prefixes: &[Prefix]) -> &'a str {
    let mut rest = line;
    for p in prefixes {
        match *p {
            Prefix::Quote => {
                let lead = rest.bytes().take(3).take_while(|&b| b == b' ').count();
                match rest.get(lead..).and_then(|r| r.strip_prefix('>')) {
                    Some(r) => rest = r.strip_prefix(' ').unwrap_or(r),
                    None => break,
                }
            }
            Prefix::Item(n) => {
                let k = rest.bytes().take(n).take_while(|&b| b == b' ').count();
                rest = rest.get(k..).unwrap_or(rest);
                if k < n {
                    break;
                }
            }
        }
    }
    rest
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
    /// The decoded text of an entity atom starting at `start`.
    pub fn entity_text(&self, start: usize) -> Option<&str> {
        self.entities.get(&start).map(String::as_str)
    }

    /// The code block whose atom is `atom`.
    pub fn code_block(&self, atom: usize) -> Option<&CodeBlockInfo> {
        self.code_blocks
            .binary_search_by_key(&atom, |c| c.atom)
            .ok()
            .and_then(|i| self.code_blocks.get(i))
    }

    /// The image, citation or embed whose atom is `atom`.
    pub fn image(&self, atom: usize) -> Option<&ImageRef> {
        self.images
            .binary_search_by_key(&atom, |i| i.atom)
            .ok()
            .and_then(|i| self.images.get(i))
    }

    /// The formula atoms over the formula budget (DEC-17): the atom's index
    /// and why. `text` is the clean text this was parsed from.
    pub fn over_budget(&self, text: &str) -> Vec<(usize, math::OverBudget)> {
        self.atoms
            .iter()
            .enumerate()
            .filter_map(|(i, a)| {
                if !a.kind.is_formula() {
                    return None;
                }
                math::check_budget(&self.formula_tex(text, i)).map(|why| (i, why))
            })
            .collect()
    }

    /// A formula atom's TeX: its text without the `$` or `$$` delimiters
    /// and without the container prefix (a block quote's `>`, a list item's
    /// indent) that starts each of its continuation lines. Math is found in
    /// a paragraph's content after block parsing (Pandoc's
    /// `tex_math_dollars`, spec §1.8), so those prefixes are not part of it.
    /// Outside block quotes and list items this is the text as written, as
    /// in the checker.
    pub fn formula_tex<'a>(&self, text: &'a str, index: usize) -> Cow<'a, str> {
        let Some(a) = self.atoms.get(index) else {
            return Cow::Borrowed("");
        };
        let d = match a.kind {
            AtomKind::DisplayMath => 2,
            AtomKind::InlineMath => 1,
            _ => 0,
        };
        let interior = text
            .get(a.start + d..a.end.saturating_sub(d))
            .unwrap_or_default();
        self.unprefixed(text, index, interior)
    }

    /// `raw`, a slice of `text` inside atom `index` (a formula, a code
    /// span, an image's alt text, raw HTML), without the container prefix
    /// that starts each of its continuation lines inside block quotes and
    /// list items. CommonMark reads those prefixes as block structure, not
    /// as the atom's content.
    pub fn unprefixed<'a>(&self, text: &str, index: usize, raw: &'a str) -> Cow<'a, str> {
        if !raw.contains('\n') {
            return Cow::Borrowed(raw);
        }
        let prefixes = self.container_prefixes(text, index);
        if prefixes.is_empty() {
            return Cow::Borrowed(raw);
        }
        let mut out = String::with_capacity(raw.len());
        for (k, line) in raw.split('\n').enumerate() {
            if k == 0 {
                out.push_str(line);
            } else {
                out.push('\n');
                out.push_str(strip_prefixes(line, &prefixes));
            }
        }
        Cow::Owned(out)
    }

    /// Image atom `index`'s alt text as written, container prefixes
    /// removed ([`Markdown::unprefixed`]).
    pub fn image_alt<'a>(&self, text: &'a str, index: usize) -> Cow<'a, str> {
        let alt = self
            .image(index)
            .and_then(|i| text.get(i.alt.clone()))
            .unwrap_or_default();
        self.unprefixed(text, index, alt)
    }

    /// How many inline elements (emphasis, strong, strikethrough, links)
    /// enclose atom `index`.
    pub fn inline_depth(&self, index: usize) -> usize {
        let mut depth = 0;
        let mut at = self.atom_node.get(index).copied().flatten();
        while let Some(k) = at {
            let Some(node) = self.nodes.get(k) else { break };
            depth += usize::from(node.kind.is_inline());
            at = node.parent;
        }
        depth
    }

    /// Whether atom `index` is inside a heading.
    pub fn in_heading(&self, index: usize) -> bool {
        let mut at = self.atom_node.get(index).copied().flatten();
        while let Some(k) = at {
            let Some(node) = self.nodes.get(k) else { break };
            if matches!(node.kind, NodeKind::Heading(_)) {
                return true;
            }
            at = node.parent;
        }
        false
    }

    /// The prefixes of the block quotes and list items around atom
    /// `index`, outermost first.
    fn container_prefixes(&self, text: &str, index: usize) -> Vec<Prefix> {
        let mut chain = Vec::new();
        let mut at = self.atom_node.get(index).copied().flatten();
        while let Some(k) = at {
            let Some(node) = self.nodes.get(k) else { break };
            if matches!(node.kind, NodeKind::BlockQuote | NodeKind::Item { .. }) {
                chain.push(node);
            }
            at = node.parent;
        }
        chain.reverse();
        let mut out = Vec::with_capacity(chain.len());
        let mut outer_col = 0;
        for node in chain {
            let line_start = text
                .get(..node.start)
                .and_then(|t| t.rfind('\n'))
                .map_or(0, |p| p + 1);
            let col = node.start.saturating_sub(line_start);
            let rest = text.get(node.start..).unwrap_or_default();
            if node.kind == NodeKind::BlockQuote {
                out.push(Prefix::Quote);
                outer_col =
                    col + 1 + usize::from(rest.get(1..).is_some_and(|r| r.starts_with(' ')));
            } else {
                // CommonMark §5.2: the marker, then one to four spaces; one
                // when the content starts on a later line or after more.
                let marker = rest.find([' ', '\t', '\n']).unwrap_or(rest.len());
                let after = rest.get(marker..).unwrap_or_default();
                let spaces = after.bytes().take_while(|&b| b == b' ').count();
                let gap = if spaces == 0
                    || spaces > 4
                    || after.get(spaces..).is_none_or(|r| r.starts_with('\n'))
                {
                    1
                } else {
                    spaces
                };
                let content_col = col + marker + gap;
                out.push(Prefix::Item(content_col.saturating_sub(outer_col)));
                outer_col = content_col;
            }
        }
        out
    }

    /// The text an atom stands for: a character, an escape's character, an
    /// entity's decoded text; formulas as TeX without delimiters; a code
    /// span's content; an image's alt text as written; nothing for raw HTML,
    /// autolinks, citations, embeds, breaks between blocks and code blocks'
    /// fences.
    fn atom_text<'a>(&'a self, text: &'a str, index: usize, atom: &Atom) -> Cow<'a, str> {
        let slice = text.get(atom.start..atom.end).unwrap_or_default();
        Cow::Borrowed(match atom.kind {
            AtomKind::Char => slice,
            AtomKind::Escape => slice.get(1..).unwrap_or_default(),
            AtomKind::Entity => self.entities.get(&atom.start).map_or(slice, String::as_str),
            AtomKind::SoftBreak => " ",
            AtomKind::InlineMath => return self.formula_tex(text, index),
            AtomKind::DisplayMath => {
                return match self.formula_tex(text, index) {
                    Cow::Borrowed(t) => Cow::Borrowed(py_strip(t)),
                    Cow::Owned(t) => Cow::Owned(py_strip(&t).to_owned()),
                };
            }
            AtomKind::CodeSpan => {
                return match self.unprefixed(text, index, slice) {
                    Cow::Borrowed(s) => Cow::Borrowed(code_span_content(s)),
                    Cow::Owned(s) => Cow::Owned(code_span_content(&s).to_owned()),
                };
            }
            AtomKind::Image => return self.image_alt(text, index),
            AtomKind::CodeBlock
            | AtomKind::Cite
            | AtomKind::Embed
            | AtomKind::InlineHtml
            | AtomKind::Autolink
            | AtomKind::ThematicBreak
            | AtomKind::HtmlBlock => "",
        })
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
                out.push_str(&piece);
            }
            prev_end = Some(a.end);
        }
        out.split(is_py_space)
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A code span's content (`` `x` `` → `x`), as CommonMark reads it; line
/// endings are not changed.
pub fn code_span_text(slice: &str) -> &str {
    code_span_content(slice)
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

/// An upper bound on the cells of the tables pulldown-cmark finds in a
/// block-profile text, counted in one pass before it is parsed (04 M9,
/// DEC-24 follow-up). Every row of a table has as many cells as its
/// delimiter row has columns: pulldown-cmark pads a short row (up to 2^18
/// empty cells per table) and drops extra cells, and it takes a line
/// without pipes as a row, so a table's cells are its columns times its
/// rows, whatever its size in bytes. A table ends at the first blank line
/// (spaces and tabs only) and never takes a lazy line, and its delimiter
/// row holds only `|`, `-`, `:` and spaces after its container prefixes
/// (spaces, tabs, `>`), with at least one `|` and one `-`; each column is a
/// `|`-separated segment holding a `-`, or a `:` for a last column without
/// a closing `|` (`a|b` over `-|:` has two). So the tables in a run of lines
/// between blank lines hold at most its widest such line's columns times
/// its lines. Line ends are `\n`, `\r\n` and `\r`, as for the parser. The
/// formula mask (S13) writes only `x` and keeps every blank line, so the
/// bound also holds for the masked second pass.
pub fn table_cells(text: &str) -> usize {
    let mut total = 0usize;
    let mut run_lines = 0usize;
    let mut widest = 0usize;
    let mut line = |l: &[u8], total: &mut usize| {
        if l.iter().all(|b| matches!(b, b' ' | b'\t')) {
            *total = total.saturating_add(widest.saturating_mul(run_lines));
            run_lines = 0;
            widest = 0;
        } else {
            run_lines += 1;
            widest = widest.max(delimiter_columns(l));
        }
    };
    let b = text.as_bytes();
    let (mut start, mut k) = (0, 0);
    while let Some(&c) = b.get(k) {
        match c {
            b'\n' | b'\r' => {
                line(b.get(start..k).unwrap_or_default(), &mut total);
                k += if c == b'\r' && b.get(k + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = k;
            }
            _ => k += 1,
        }
    }
    line(b.get(start..).unwrap_or_default(), &mut total);
    line(b"", &mut total);
    total
}

/// The columns of a line that pulldown-cmark could take as a table's
/// delimiter row, or 0 (see [`table_cells`]).
fn delimiter_columns(line: &[u8]) -> usize {
    let first = line
        .iter()
        .position(|b| !matches!(b, b' ' | b'\t' | b'>'))
        .unwrap_or(line.len());
    let rest = line.get(first..).unwrap_or_default();
    let allowed = rest
        .iter()
        .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'));
    if !allowed || !rest.contains(&b'|') || !rest.contains(&b'-') {
        return 0;
    }
    rest.split(|b| *b == b'|')
        .filter(|seg| seg.iter().any(|b| matches!(b, b'-' | b':')))
        .count()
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

#[cfg(test)]
thread_local! {
    /// How many texts this thread has parsed in the note profile: the site
    /// index parses a notes part again only if it holds `![` (04 M9,
    /// DEC-24). Test builds only.
    pub(crate) static NOTE_PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many pulldown-cmark parsers this thread has built: a part
    /// without caret definitions is parsed once, not once to look for them
    /// and again to walk it (04 M9, DEC-24). Test builds only.
    pub(crate) static PARSER_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A pulldown-cmark parser over `input` with [`options`]. Building it runs
/// the parser's first pass, which holds the whole block tree.
fn new_parser(input: &str) -> Parser<'_> {
    #[cfg(test)]
    PARSER_BUILDS.with(|n| n.set(n.get() + 1));
    Parser::new_ext(input, options())
}

/// Parses a part's clean text with a profile (spec §1.2 step 4).
pub fn parse(text: &str, profile: Profile) -> Markdown {
    #[cfg(test)]
    if profile == Profile::Note {
        NOTE_PARSES.with(|n| n.set(n.get() + 1));
    }
    match profile {
        Profile::Block | Profile::Fragment => parse_block(text),
        Profile::Inline => parse_inline(text, true),
        Profile::Note => parse_inline(text, false),
    }
}

fn parse_block(text: &str) -> Markdown {
    // The parse that looks for caret definitions is also the walk's first
    // parse when it finds none, as in nearly every part. A near-cap body's
    // parser tree is the largest thing in memory while it is parsed, so it
    // is built once, not twice (04 M9, DEC-24).
    let parser = new_parser(text);
    let starts = caret_definition_starts(text, &parser);
    let walked = if starts.is_empty() {
        run_parsed(text, parser)
    } else {
        drop(parser);
        run(&suppress_caret_definitions(text, starts))
    };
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
                title: img.title,
            });
        }
    }
    for c in walked.code_blocks {
        if let Ok(atom) = md.atoms.binary_search_by_key(&c.start, |a| a.start) {
            md.code_blocks.push(CodeBlockInfo {
                atom,
                info: c.info,
                text: c.text,
            });
        }
    }
    md.nodes = walked.nodes;
    md.atom_node = assign_nodes(&md.atoms, &md.nodes);
    md.hard_breaks = walked.hard_breaks.into_iter().collect();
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
/// replaced byte is still one character atom of the clean text. `first`
/// holds the definitions the first parse of `text` found.
fn suppress_caret_definitions(text: &str, first: Vec<usize>) -> String {
    let mut input = text.to_owned();
    let mut starts = first;
    for round in 1..=MAX_DEFINITION_ROUNDS {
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
        starts = if round < MAX_DEFINITION_ROUNDS {
            caret_definition_starts(&input, &new_parser(&input))
        } else {
            Vec::new()
        };
    }
    input
}

/// Where the `^` reference definitions `parser` found in `input` start,
/// sorted (spec §1.6, decision 5).
fn caret_definition_starts(input: &str, parser: &Parser<'_>) -> Vec<usize> {
    let mut v: Vec<usize> = parser
        .reference_definitions()
        .iter()
        .filter(|(label, _)| label.starts_with('^'))
        .map(|(_, def)| def.span.start)
        .filter(|&s| input.as_bytes().get(s) == Some(&b'['))
        .collect();
    v.sort_unstable();
    v
}

/// Both passes of the mask (S13): parse with math off, tokenize, parse the
/// masked copy, merge.
fn run(input: &str) -> Walk {
    run_parsed(input, new_parser(input))
}

/// [`run`], with the first pass's parser of `input` already built.
fn run_parsed<'a>(input: &'a str, parser: Parser<'a>) -> Walk {
    let pass1 = walk(input, parser);
    let formulas = math::tokenize(input, &pass1.shape);
    if formulas.is_empty() {
        return pass1;
    }
    let masked = math::mask(input, &formulas);
    let mut pass2 = walk(&masked, new_parser(&masked));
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

/// The inline profiles' parser input (decision 4): each row as the checker
/// sees it, trimmed and behind an NBSP, so no line can open a block. No
/// table can form, which is why these profiles need no table-cell check
/// (04 M9, DEC-24 follow-up). Returns the input, its lines, and the blank
/// rows between the first and the last row that isn't blank; all empty if
/// every row is blank.
fn inline_input(text: &str) -> (String, Vec<VLine>, Vec<Range<usize>>) {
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
    let (Some(first), Some(last)) = (first, last) else {
        return (String::new(), Vec::new(), Vec::new());
    };
    let rows = rows.get(first..=last).unwrap_or_default();

    let mut input = String::new();
    let mut lines: Vec<VLine> = Vec::new();
    let mut blank_lines = Vec::new();
    for &(row_start, row) in rows {
        if is_py_blank(row) {
            blank_lines.push(row_start..row_start + row.len());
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
    (input, lines, blank_lines)
}

fn parse_inline(text: &str, report_blank_lines: bool) -> Markdown {
    let mut md = Markdown::default();
    let (input, lines, blank_lines) = inline_input(text);
    if lines.is_empty() {
        return md;
    }
    if report_blank_lines {
        md.blank_lines = blank_lines;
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
                title: img.title,
            });
        }
    }
    // One root paragraph (spec §1.3); the parser's paragraphs are dropped and
    // the inline elements mapped back to clean offsets.
    let root_start = lines.first().map_or(0, |l| l.content_start);
    md.nodes.push(Node {
        kind: NodeKind::Paragraph,
        start: root_start,
        end: text.len(),
        parent: None,
    });
    let mut remap: Vec<Option<usize>> = Vec::with_capacity(walked.nodes.len());
    for n in walked.nodes {
        let parent = n.parent.and_then(|p| remap.get(p).copied().flatten());
        if !n.kind.is_inline() {
            remap.push(Some(0));
            continue;
        }
        match (map(n.start, true), map(n.end, false)) {
            (Some(start), Some(end)) if start <= end => {
                md.nodes.push(Node {
                    kind: n.kind,
                    start,
                    end,
                    parent: Some(parent.unwrap_or(0)),
                });
                remap.push(Some(md.nodes.len() - 1));
            }
            _ => remap.push(parent.or(Some(0))),
        }
    }
    md.atom_node = assign_nodes(&md.atoms, &md.nodes);
    md.hard_breaks = walked
        .hard_breaks
        .iter()
        .filter_map(|&p| map(p, true))
        .collect();
    md
}

/// The innermost node containing each atom (one sweep: atoms are sorted and
/// nodes are in pre-order with nested ranges).
fn assign_nodes(atoms: &[Atom], nodes: &[Node]) -> Vec<Option<usize>> {
    let mut out = Vec::with_capacity(atoms.len());
    let mut stack: Vec<usize> = Vec::new();
    let mut next = 0;
    let ends_before = |n: usize, at: usize| nodes.get(n).is_none_or(|x| x.end <= at);
    for a in atoms {
        while let Some(n) = nodes.get(next).filter(|n| n.start <= a.start) {
            while stack.last().is_some_and(|&t| ends_before(t, n.start)) {
                stack.pop();
            }
            stack.push(next);
            next += 1;
        }
        while stack.last().is_some_and(|&t| ends_before(t, a.start)) {
            stack.pop();
        }
        // The innermost open node that also contains the atom's end.
        let inner = stack
            .iter()
            .rev()
            .copied()
            .find(|&t| nodes.get(t).is_some_and(|x| x.end >= a.end));
        out.push(inner);
    }
    out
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
    title: String,
}

#[derive(Debug, Default)]
struct RawCode {
    start: usize,
    info: String,
    text: String,
}

/// How many nodes a full [`NodeChunks`] chunk holds: 1 MiB on wasm32.
const NODE_CHUNK: usize = 1 << 15;

/// The nodes a walk collects while pulldown-cmark's tree is alive. A body
/// near the cap has hundreds of thousands of nodes, and one vector doubling
/// beside the tree needs a free gap twice its size: where the tree's own
/// growth had left one decided the module's peak memory (04 M9, DEC-24).
/// Past the first chunk, nodes go into chunks of one size, which fit any
/// gap the tree left, and [`NodeChunks::into_vec`] copies them into one
/// vector once the tree is freed.
#[derive(Debug, Default)]
struct NodeChunks {
    /// Full chunks of [`NODE_CHUNK`] nodes each.
    full: Vec<Vec<Node>>,
    /// The chunk being filled: the only one for a part with fewer nodes.
    last: Vec<Node>,
}

impl NodeChunks {
    fn push(&mut self, node: Node) {
        if self.last.len() == NODE_CHUNK {
            let full = std::mem::replace(&mut self.last, Vec::with_capacity(NODE_CHUNK));
            self.full.push(full);
        }
        self.last.push(node);
    }

    fn len(&self) -> usize {
        self.full.len() * NODE_CHUNK + self.last.len()
    }

    fn get_mut(&mut self, i: usize) -> Option<&mut Node> {
        let (chunk, k) = (i / NODE_CHUNK, i % NODE_CHUNK);
        match chunk.cmp(&self.full.len()) {
            std::cmp::Ordering::Less => self.full.get_mut(chunk)?.get_mut(k),
            std::cmp::Ordering::Equal => self.last.get_mut(k),
            std::cmp::Ordering::Greater => None,
        }
    }

    /// The nodes in one vector. A part with one chunk keeps it uncopied; a
    /// chunked part's vector has no spare capacity.
    fn into_vec(self) -> Vec<Node> {
        if self.full.is_empty() {
            return self.last;
        }
        let mut nodes = Vec::with_capacity(self.len());
        for chunk in self.full {
            nodes.extend(chunk);
        }
        nodes.extend(self.last);
        nodes
    }
}

#[derive(Debug, Default)]
struct Walk {
    atoms: Vec<Atom>,
    entities: Vec<(usize, String)>,
    shape: Shape,
    paragraphs: Vec<Range<usize>>,
    images: Vec<RawImage>,
    nodes: Vec<Node>,
    code_blocks: Vec<RawCode>,
    hard_breaks: Vec<usize>,
}

/// The node a start tag opens, if it opens one (images, code blocks, HTML
/// blocks and autolinks are atoms instead).
fn node_kind(tag: &Tag<'_>) -> Option<NodeKind> {
    Some(match tag {
        Tag::Paragraph => NodeKind::Paragraph,
        Tag::Heading { level, .. } => NodeKind::Heading(*level as u8),
        Tag::BlockQuote(_) => NodeKind::BlockQuote,
        Tag::List(start) => NodeKind::List(*start),
        Tag::Item => NodeKind::Item { task: None },
        Tag::Table(align) => NodeKind::Table(
            align
                .iter()
                .map(|a| match a {
                    Alignment::None => Align::None,
                    Alignment::Left => Align::Left,
                    Alignment::Center => Align::Center,
                    Alignment::Right => Align::Right,
                })
                .collect(),
        ),
        Tag::TableHead => NodeKind::TableHead,
        Tag::TableRow => NodeKind::TableRow,
        Tag::TableCell => NodeKind::TableCell,
        Tag::Emphasis => NodeKind::Emphasis,
        Tag::Strong => NodeKind::Strong,
        Tag::Strikethrough => NodeKind::Strikethrough,
        Tag::Link {
            link_type: LinkType::Autolink | LinkType::Email,
            ..
        } => return None,
        Tag::Link {
            link_type,
            dest_url,
            title,
            ..
        } => NodeKind::Link(Box::new(LinkTarget {
            dest: dest_url.to_string(),
            title: title.to_string(),
            inline: *link_type == LinkType::Inline,
        })),
        _ => return None,
    })
}

/// Whether an end tag closes a node [`node_kind`] opened.
fn closes_node(tag: &TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::Table
            | TagEnd::TableHead
            | TagEnd::TableRow
            | TagEnd::TableCell
            | TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Link
    )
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

fn walk<'a>(input: &'a str, parser: Parser<'a>) -> Walk {
    let mut w = Walk::default();
    let mut nodes = NodeChunks::default();
    let mut opaque = 0usize;
    let mut collecting = false;
    let mut blocks: Vec<Block> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let bytes = input.as_bytes();
    for (ev, r) in parser.into_offset_iter() {
        if opaque > 0 {
            match ev {
                Event::Start(_) => opaque += 1,
                Event::End(_) => opaque -= 1,
                Event::Text(t) if collecting => {
                    if let Some(c) = w.code_blocks.last_mut() {
                        c.text.push_str(&t);
                    }
                }
                _ => {}
            }
            if opaque == 0 {
                collecting = false;
            }
            continue;
        }
        match &ev {
            Event::Start(tag) => {
                if let Some(kind) = node_kind(tag) {
                    let start = if kind.is_inline() {
                        r.start
                    } else {
                        r.start
                            + input
                                .get(r.start..r.end)
                                .map_or(0, |s| s.len() - s.trim_start_matches([' ', '\t']).len())
                    };
                    nodes.push(Node {
                        kind,
                        start,
                        end: r.end,
                        parent: open.last().copied(),
                    });
                    open.push(nodes.len() - 1);
                }
            }
            Event::End(tag) if closes_node(tag) => {
                open.pop();
            }
            Event::TaskListMarker(checked) => {
                if let Some(item) = open.iter().rev().find_map(|&i| {
                    nodes
                        .get_mut(i)
                        .filter(|n| matches!(n.kind, NodeKind::Item { .. }))
                        .map(|_| i)
                }) && let Some(n) = nodes.get_mut(item)
                {
                    n.kind = NodeKind::Item {
                        task: Some(*checked),
                    };
                }
            }
            _ => {}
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
                let info = match &kind {
                    CodeBlockKind::Fenced(info) => py_strip(info).to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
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
                let before = w.atoms.len();
                push(&mut w.atoms, start, end, AtomKind::CodeBlock);
                if w.atoms.len() > before {
                    w.code_blocks.push(RawCode {
                        start,
                        info,
                        text: String::new(),
                    });
                    collecting = true;
                }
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
                title,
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
                    title: title.to_string(),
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
                    w.hard_breaks.push(r.start);
                }
                let nl = newline_in(input, &r);
                push(&mut w.atoms, nl, nl + 1, AtomKind::SoftBreak);
                w.hard_breaks.push(nl);
            }
            Event::Rule => {
                let slice = input.get(r.clone()).unwrap_or_default();
                let end = r.start + trim_end_len(slice, &[' ', '\t', '\n', '\r']);
                push(&mut w.atoms, r.start, end, AtomKind::ThematicBreak);
            }
            Event::TaskListMarker(_) | Event::FootnoteReference(_) => {}
        }
    }
    // The loop consumed the parser, so its tree is freed (04 M9, DEC-24).
    w.nodes = nodes.into_vec();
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
        // A line ending inside text, which pulldown-cmark leaves there when
        // link text ends in a line break after a delimiter (`[*\\` then a
        // line feed, then `](u)`), is a line break like any other: a hard
        // one after an unescaped `\\`, as CommonMark reads it.
        let kind = if ch == '\n' {
            let backslashes = input
                .get(..i)
                .unwrap_or_default()
                .bytes()
                .rev()
                .take_while(|&b| b == b'\\')
                .count();
            if backslashes % 2 == 1 && i > r.start {
                w.hard_breaks.push(i - 1);
                w.hard_breaks.push(i);
            }
            AtomKind::SoftBreak
        } else {
            AtomKind::Char
        };
        push(&mut w.atoms, i, i + ch.len_utf8(), kind);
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

    /// Pieces of Markdown around images, links, code, math, HTML and line
    /// ends, for [`m9_no_image_without_its_opening`].
    const PIECES: [&str; 26] = [
        "![", "!", "[", "]", "](", ")", "x.png", " ", "\t", "\n", "\r", "\r\n", "\n\n", "`", "$",
        "\\", "<", ">", "&#33;", "^", ": ", "*", "|", "-", "\u{a0}", "a",
    ];

    proptest::proptest! {
        /// 04 M9 (DEC-24): the note profile finds no image, citation or
        /// embed in a text without `![`. The site index relies on it to skip
        /// parsing a notes part again whole.
        #[test]
        fn m9_no_image_without_its_opening(
            pieces in proptest::collection::vec(proptest::sample::select(&PIECES[..]), 0..48),
        ) {
            let text = pieces.concat().replace("![", "!x[");
            proptest::prop_assert!(!text.contains("!["));
            let md = parse(&text, Profile::Note);
            proptest::prop_assert!(md.images.is_empty(), "{text:?}");
            proptest::prop_assert!(
                md.atoms
                    .iter()
                    .all(|a| !matches!(a.kind, AtomKind::Image | AtomKind::Cite | AtomKind::Embed)),
                "{text:?}"
            );
        }
    }

    /// 04 M9 (DEC-24): a part without caret definitions is parsed once,
    /// though it is searched for them; math adds the masked copy's parse,
    /// and caret definitions a parse per round plus the walk's, for at most
    /// eight rounds.
    #[test]
    fn m9_part_without_caret_definitions_is_parsed_once() {
        let builds = |text: &str| {
            let before = PARSER_BUILDS.with(std::cell::Cell::get);
            let md = parse(text, Profile::Block);
            (PARSER_BUILDS.with(std::cell::Cell::get) - before, md)
        };
        assert_eq!(builds(&"- a\n".repeat(100)).0, 1);
        assert_eq!(builds("x^2 and [b]\n\n[b]: /c\n").0, 1);
        let (n, md) = builds("a $x^2$ b\n");
        assert!(
            md.atoms.iter().any(|a| a.kind == AtomKind::InlineMath),
            "{md:?}"
        );
        assert_eq!(n, 2);
        let (n, md) = builds("[^a]: b\n\nc\n");
        assert_eq!(n, 3);
        assert_eq!(md.atoms.first().map(|a| a.start), Some(0), "{md:?}");
        // pulldown-cmark keeps a label's first definition, so each round
        // neutralises one of these: 8 rounds' parses and the walk's.
        assert_eq!(builds(&"[^a]: b\n\n".repeat(20)).0, 9);
    }

    /// 04 M9 (DEC-24): nodes collected in chunks read back, by index and
    /// as one vector, as they were pushed, across chunk boundaries.
    #[test]
    fn m9_node_chunks_keep_their_order() {
        let node = |i: usize| Node {
            kind: NodeKind::Paragraph,
            start: i,
            end: i + 1,
            parent: i.checked_sub(1),
        };
        for n in [0, 1, NODE_CHUNK, NODE_CHUNK + 1, 2 * NODE_CHUNK + 3] {
            let mut chunks = NodeChunks::default();
            for i in 0..n {
                chunks.push(node(i));
            }
            assert_eq!(chunks.len(), n);
            for i in [0, NODE_CHUNK - 1, NODE_CHUNK, n.saturating_sub(1)] {
                assert_eq!(chunks.get_mut(i).map(|x| x.start), (i < n).then_some(i));
            }
            assert!(chunks.get_mut(n).is_none());
            let v = chunks.into_vec();
            assert!(v.iter().enumerate().all(|(i, x)| *x == node(i)), "{n}");
            assert_eq!(v.len(), n);
            if n > NODE_CHUNK {
                assert_eq!(v.capacity(), n);
            }
        }
    }

    /// 04 M9 (DEC-24): a body with more nodes than a chunk keeps every
    /// node, with its parent and its task marker, past the first chunk.
    #[test]
    fn m9_chunked_body_keeps_its_nodes() {
        let items = NODE_CHUNK + 100;
        let md = parse(&"- [x] a\n".repeat(items), Profile::Block);
        assert_eq!(md.nodes.len(), items + 1, "one list and its items");
        assert_eq!(
            md.nodes.first().map(|n| &n.kind),
            Some(&NodeKind::List(None))
        );
        let done = md
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Item { task: Some(true) } && n.parent == Some(0))
            .count();
        assert_eq!(done, items);
        assert_eq!(md.nodes.last().map(|n| n.start), Some(8 * (items - 1)));
    }

    /// 04 M9 (DEC-24): a node is at most seven words on a 64-bit host
    /// (56 bytes; 88 before link and table data were boxed). A body near the
    /// source cap holds hundreds of thousands of nodes. The wasm32 build
    /// checks its own bound, 32 bytes, when it compiles.
    #[test]
    fn m9_node_stays_small() {
        let size = size_of::<Node>();
        assert!(size <= 7 * size_of::<usize>(), "a node is {size} bytes");
    }

    /// The table cells pulldown-cmark builds for `text`, and the table
    /// cell nodes render-core keeps after both passes.
    fn real_cells(text: &str) -> (usize, usize) {
        let parser = Parser::new_ext(text, options())
            .filter(|e| matches!(e, Event::Start(Tag::TableCell)))
            .count();
        let nodes = parse(text, Profile::Block)
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::TableCell)
            .count();
        (parser, nodes)
    }

    /// The table cells pulldown-cmark builds for the inline profiles'
    /// parser input (both profiles share it), and the cell nodes both
    /// passes build there, before `parse_inline` keeps only inline nodes.
    fn inline_cells(text: &str) -> (usize, usize) {
        let (input, _, _) = inline_input(text);
        let parser = Parser::new_ext(&input, options())
            .filter(|e| matches!(e, Event::Start(Tag::TableCell)))
            .count();
        let nodes = run(&input)
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::TableCell)
            .count();
        (parser, nodes)
    }

    /// 04 M9, DEC-24 follow-up: a table that the block profile builds is
    /// plain text behind the inline profiles' NBSP prefixes, in both passes.
    #[test]
    fn m9_inline_input_holds_no_table() {
        for text in ["|a|b|\n|-|-|\nx\n", "a|b\r\n-|:\r\n$x$|y\n"] {
            assert!(real_cells(text).0 > 0, "{text:?} is a table as a block");
            assert_eq!(inline_cells(text), (0, 0), "{text:?}");
        }
    }

    /// Texts built line by line from table rows, delimiter rows (valid or
    /// near misses), plain and blank lines, headings, fences and formulas,
    /// under container prefixes, with every kind of line end.
    fn table_texts() -> impl proptest::strategy::Strategy<Value = String> {
        use proptest::sample::select;
        use proptest::strategy::Strategy;
        let prefix = select(vec![
            "", " ", "   ", "    ", "\t", "> ", ">", "> > ", "- ", "  ", "1. ", "* ",
        ]);
        let body = select(vec![
            "|a|b|",
            "a|b",
            "|a|",
            "| a | b | c |",
            "|x|y|",
            "x|y|z|w",
            "|-|-|",
            "-|-",
            "|:-|-:|",
            "| - | - | - |",
            "|-|",
            "|-",
            "---",
            "|-\t|",
            "|:|",
            "||-|",
            "-|:",
            "|-|:",
            "| - | :",
            "x",
            "",
            " ",
            "# h",
            "```",
            "~~~",
            "$$",
            "$|-|$",
            "[x]: u",
        ]);
        let end = select(vec!["\n", "\r\n", "\r"]);
        proptest::collection::vec((prefix, body, end), 0..40).prop_map(|lines| {
            lines
                .into_iter()
                .map(|(p, b, e)| format!("{p}{b}{e}"))
                .collect()
        })
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(4096))]
        /// 04 M9, DEC-24 follow-up: the pre-scan never counts fewer table
        /// cells than the parser builds, in either pass, whatever the
        /// containers, line ends, code blocks and formulas. The inline
        /// profiles' parser input, which isn't checked, never holds a
        /// table cell in either pass.
        #[test]
        fn m9_table_cells_bounds_the_parser(text in table_texts()) {
            let bound = table_cells(&text);
            let (parser, nodes) = real_cells(&text);
            proptest::prop_assert!(parser <= bound, "{text:?}: {parser} > {bound}");
            proptest::prop_assert!(nodes <= bound, "{text:?}: {nodes} > {bound}");
            let inline = inline_cells(&text);
            proptest::prop_assert_eq!(inline, (0, 0), "{:?}", text);
        }
    }

    /// 04 M9, DEC-24 follow-up: each run of lines between blank lines
    /// counts its widest delimiter row's columns times its lines, an upper
    /// bound on the cells pulldown-cmark builds (padding included).
    #[test]
    fn m9_table_cells_counts_columns_times_lines() {
        let cases: [(&str, usize); 16] = [
            ("|a|b|\n|-|-|\n|1|2|\n", 6),
            // Lines without pipes are rows, padded to the columns.
            ("|a|b|c|\n|-|-|-|\nx\nx\n", 12),
            ("|a|b|\r\n|-|-|\r\n|1|2|\r\n", 6),
            ("|a|b|\r|-|-|\r|1|2|\r", 6),
            // A blank line ends a table, and the run.
            ("|a|\n|-|\nx\n\nx\nx\n", 3),
            ("|a|\n|-|\nx\n \t\nx\n", 3),
            ("> |a|\n> |-|\n> x\nlazy\n", 4),
            ("- |a|b|\n  |-|-|\n  x\n", 6),
            ("| a | b |\n|:-|-:|\n", 4),
            // A last column without a closing pipe may hold only a colon.
            ("a|b\n-|:\nx\n", 6),
            ("| a | b\n| --- | :\n", 4),
            // Two tables in one run: the widest columns times every line.
            ("|a|\n|-|\nx\n# h\n|a|b|c|\n|-|-|-|\ny\n", 21),
            // Over-counted, never under: a code block, a delimiter in it.
            ("```\n|a|\n|-|\nx\n```\n", 5),
            // No pipe or no hyphen: no table.
            ("a\n---\n", 0),
            ("|a|\n|:|\n", 0),
            ("", 0),
        ];
        for (text, bound) in cases {
            assert_eq!(table_cells(text), bound, "{text:?}");
            let (parser, nodes) = real_cells(text);
            assert!(
                parser <= bound && nodes <= bound,
                "{text:?}: {parser}, {nodes}"
            );
        }
        // The real counts of the plain cases: the bound adds the delimiter
        // row's columns.
        assert_eq!(real_cells("|a|b|\n|-|-|\n|1|2|\n"), (4, 4));
        assert_eq!(real_cells("|a|b|c|\n|-|-|-|\nx\nx\n"), (9, 9));
        assert_eq!(real_cells("|a|b|\r|-|-|\r|1|2|\r"), (4, 4));
        assert_eq!(real_cells("a|b\n-|:\nx\n"), (4, 4));
        // A padded table: 64 columns, 4,094 rows of `x`.
        let padded = format!(
            "|{}\n|{}\n{}",
            "a|".repeat(64),
            "-|".repeat(64),
            "x\n".repeat(4094)
        );
        assert_eq!(table_cells(&padded), 64 * 4096);
        assert_eq!(real_cells(&padded).0, 64 * 4095);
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

    fn node_kinds(text: &str, profile: Profile) -> Vec<NodeKind> {
        parse(text, profile)
            .nodes
            .into_iter()
            .map(|n| n.kind)
            .collect()
    }

    #[test]
    fn spec_3_1_node_tree_for_blocks_and_inline_elements() {
        let text = "## H *a*\n\n- [x] one\n- two **b**\n\n> q\n";
        let kinds = node_kinds(text, Profile::Block);
        assert_eq!(
            kinds,
            [
                NodeKind::Heading(2),
                NodeKind::Emphasis,
                NodeKind::List(None),
                NodeKind::Item { task: Some(true) },
                NodeKind::Item { task: None },
                NodeKind::Strong,
                NodeKind::BlockQuote,
                NodeKind::Paragraph,
            ]
        );
        let md = parse(text, Profile::Block);
        // Every atom hangs off a node; the 'b' inside ** is under Strong.
        assert!(md.atom_node.iter().all(Option::is_some));
        let b = md
            .atoms
            .iter()
            .position(|a| &text[a.start..a.end] == "b")
            .unwrap();
        assert_eq!(md.nodes[md.atom_node[b].unwrap()].kind, NodeKind::Strong);
    }

    #[test]
    fn spec_7_1_block_start_skips_container_prefixes() {
        let text = "> para\n";
        let md = parse(text, Profile::Block);
        let para = md
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Paragraph)
            .unwrap();
        assert_eq!(para.start, 2);
    }

    #[test]
    fn spec_1_3_inline_profile_has_one_root_paragraph() {
        let text = "On *margins* and `x`\n";
        let md = parse(text, Profile::Inline);
        assert_eq!(md.nodes[0].kind, NodeKind::Paragraph);
        assert_eq!(md.nodes[1].kind, NodeKind::Emphasis);
        assert_eq!(md.nodes[1].parent, Some(0));
        let m = md
            .atoms
            .iter()
            .position(|a| &text[a.start..a.end] == "m")
            .unwrap();
        assert_eq!(md.atom_node[m], Some(1));
        assert!(md.atom_node.iter().all(Option::is_some));
    }

    #[test]
    fn an16_code_block_info_and_text() {
        let md = parse("```sh\ncargo build\n```\n", Profile::Block);
        let c = &md.code_blocks[0];
        assert_eq!((c.info.as_str(), c.text.as_str()), ("sh", "cargo build\n"));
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
