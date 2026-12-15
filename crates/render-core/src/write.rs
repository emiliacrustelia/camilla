//! The canonical writer (spec §1.9, §4.6, §4.7; AN5, RT2, RT3; phase 08
//! decision B): an entry model to its one canonical source.
//!
//! 1. Each block and inline item is written in its canonical spelling, text
//!    unescaped, as a list of pieces that know which atom they are.
//! 2. Each top-level block (and the title, subtitle and each note) is parsed
//!    back. Where its atoms differ from the expected ones, the text character
//!    at fault is escaped (a backslash for ASCII punctuation, else a numeric
//!    character reference) and the block is tried again. So a backslash or an
//!    entity appears only where the text would otherwise be syntax, and the
//!    result is a function of the model alone.
//! 3. Markers go at the atoms' offsets in the §1.9 order, then the §1.6
//!    escapes, then the envelope.
//! 4. The file is analysed again and must give the same model, or the write
//!    is refused.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use model::Diagnostic;

use crate::Profile;
use crate::annotate::{
    self, E_CROSS_PART, E_DISCONTIGUOUS, E_DUP_ID, E_NOTE_MISSING, E_NOTE_ORPHAN, lex,
};
use crate::diag::rc_error;
use crate::entry::{
    self, Atom, Block, BlockKindJson, ColumnAlign, Common, E_MODEL, Inline, Link, Mark, Model,
};
use crate::envelope::PartName;
use crate::markdown::{self, AtomKind};

/// The most repair rounds per block before every punctuation character of
/// the block is escaped (bounds the work, 04 M9).
const MAX_REPAIRS: usize = 64;

/// How many times a unit's code span fences may grow (see
/// [`PartW::lengthen_code_spans`]).
const MAX_FENCE_GROWTH: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Esc {
    None,
    Backslash,
    Entity,
}

/// One written piece. Syntax and atom text live in [`PartW::strings`]; a
/// text character's text follows from the character and its escape, so a
/// long text costs a few bytes per character and no allocation (04 M9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    /// Delimiters, prefixes, fences: no atom. Text `strings[s]`.
    Syntax { s: usize },
    /// One text character.
    Char { atom: usize, c: char, esc: Esc },
    /// Any other atom, written whole. Text `strings[s]`.
    Atom {
        atom: usize,
        kind: AtomKind,
        s: usize,
    },
    /// Where block anchor `n` goes (empty).
    BlockStart(usize),
}

type Piece = What;

/// Appends a text character as written.
fn push_char(out: &mut String, c: char, esc: Esc) {
    match esc {
        Esc::None => out.push(c),
        Esc::Backslash => {
            out.push('\\');
            out.push(c);
        }
        Esc::Entity => {
            out.push_str("&#");
            out.push_str(&u32::from(c).to_string());
            out.push(';');
        }
    }
}

/// An italic element's delimiter pieces, for the `_` spelling next to `*`.
#[derive(Debug, Clone, Copy)]
struct Pair {
    open: usize,
    close: usize,
}

/// What covers one written atom.
#[derive(Debug, Clone, Default)]
struct Covered {
    ann: Vec<String>,
    anchors: Vec<String>,
}

/// One part being written.
#[derive(Debug, Default)]
struct PartW {
    pieces: Vec<Piece>,
    /// Syntax and atom text.
    strings: Vec<String>,
    /// Syntax text already in `strings` (each spelling is stored once).
    interned: BTreeMap<String, usize>,
    /// Each atom's entry in `covers`.
    atoms: Vec<u32>,
    /// How many inline elements enclose each atom, as written.
    atom_depth: Vec<u8>,
    /// How many inline elements are open where the next atom goes.
    depth_now: u8,
    /// Whether the writer is in a table cell, where `|` is always escaped.
    in_cell: bool,
    /// Distinct consecutive cover lists (one per inline item at most).
    covers: Vec<Covered>,
    block_anchors: Vec<String>,
    italics: Vec<Pair>,
    /// Piece ranges checked on their own (top-level blocks, or the whole
    /// part), each with its profile.
    units: Vec<Range<usize>>,
    /// Multi-line atoms of a paragraph inside a container, by piece: their
    /// text with lazy continuation lines (no container prefix), tried when
    /// the prefixed text doesn't read back.
    lazy: BTreeMap<usize, usize>,
}

fn model_error(msg: impl Into<String>) -> Diagnostic {
    rc_error(E_MODEL, msg)
}

fn err(code: &str, msg: String) -> Diagnostic {
    rc_error(code, msg)
}

impl PartW {
    fn string(&mut self, s: String) -> usize {
        self.strings.push(s);
        self.strings.len() - 1
    }

    fn intern(&mut self, s: &str) -> usize {
        if let Some(&i) = self.interned.get(s) {
            return i;
        }
        let i = self.string(s.to_owned());
        self.interned.insert(s.to_owned(), i);
        i
    }

    fn syn(&mut self, s: &str) {
        if !s.is_empty() {
            let s = self.intern(s);
            self.pieces.push(What::Syntax { s });
        }
    }

    /// The cover entry for an item: the last one again when it is equal.
    fn cover(&mut self, ann: &[String], anchors: &[String]) -> u32 {
        let same = self
            .covers
            .last()
            .is_some_and(|c| c.ann == ann && c.anchors == anchors);
        if !same {
            self.covers.push(Covered {
                ann: ann.to_vec(),
                anchors: anchors.to_vec(),
            });
        }
        u32::try_from(self.covers.len().saturating_sub(1)).unwrap_or(u32::MAX)
    }

    fn new_atom(&mut self, cover: u32) -> usize {
        self.atoms.push(cover);
        self.atom_depth.push(self.depth_now);
        self.atoms.len() - 1
    }

    fn atom(&mut self, kind: AtomKind, s: String, ann: &[String], anchors: &[String]) {
        let cover = self.cover(ann, anchors);
        self.atom_in(kind, s, cover);
    }

    /// A paragraph's atom whose text `s` went through [`prefixed`] with
    /// `rest`. Its lines may also be written lazily, without the prefix,
    /// as CommonMark allows for paragraph continuation lines: the only way
    /// to keep a line such as `===` inside a formula in a block quote, where
    /// `> ===` would end the paragraph as a setext underline.
    fn paragraph_atom(
        &mut self,
        kind: AtomKind,
        s: String,
        rest: &str,
        ann: &[String],
        anchors: &[String],
    ) {
        let lazy =
            (!rest.is_empty() && s.contains('\n')).then(|| s.replace(&format!("\n{rest}"), "\n"));
        self.atom(kind, s, ann, anchors);
        if let Some(lazy) = lazy {
            let i = self.string(lazy);
            self.lazy.insert(self.pieces.len().saturating_sub(1), i);
        }
    }

    fn atom_in(&mut self, kind: AtomKind, s: String, cover: u32) {
        let atom = self.new_atom(cover);
        // Short atom texts (`\n`, the `\` of a hard break, `$x$`) repeat:
        // store each once.
        let s = if s.len() <= 16 {
            self.intern(&s)
        } else {
            self.string(s)
        };
        self.pieces.push(What::Atom { atom, kind, s });
    }

    fn text_char(&mut self, c: char, cover: u32) {
        let atom = self.new_atom(cover);
        let esc = if self.in_cell && c == '|' {
            Esc::Backslash
        } else {
            Esc::None
        };
        self.pieces.push(What::Char { atom, c, esc });
    }

    fn block_start(&mut self, anchor: Option<&String>) {
        if let Some(id) = anchor {
            self.block_anchors.push(id.clone());
            self.pieces
                .push(What::BlockStart(self.block_anchors.len() - 1));
        }
    }

    /// Appends a piece's text.
    fn push_piece(&self, out: &mut String, p: &Piece) {
        match *p {
            What::Syntax { s } | What::Atom { s, .. } => {
                out.push_str(self.strings.get(s).map_or("", String::as_str));
            }
            What::Char { c, esc, .. } => push_char(out, c, esc),
            What::BlockStart(_) => {}
        }
    }

    /// A piece's length in bytes.
    fn piece_len(&self, p: &Piece) -> usize {
        match *p {
            What::Syntax { s } | What::Atom { s, .. } => self.strings.get(s).map_or(0, String::len),
            What::Char { c, esc, .. } => match esc {
                Esc::None => c.len_utf8(),
                Esc::Backslash => 1 + c.len_utf8(),
                Esc::Entity => 3 + u32::from(c).to_string().len(),
            },
            What::BlockStart(_) => 0,
        }
    }

    /// A piece's first or last character.
    fn edge_char(&self, p: &Piece, last: bool) -> Option<char> {
        match *p {
            What::Syntax { s } | What::Atom { s, .. } => {
                let t = self.strings.get(s)?;
                if last {
                    t.chars().next_back()
                } else {
                    t.chars().next()
                }
            }
            What::Char { c, esc, .. } => Some(match (esc, last) {
                (Esc::None, _) | (Esc::Backslash, true) => c,
                (Esc::Backslash, false) => '\\',
                (Esc::Entity, false) => '&',
                (Esc::Entity, true) => ';',
            }),
            What::BlockStart(_) => None,
        }
    }

    /// Inline items (spec §1.7 atoms in model order). `rest` prefixes each
    /// line after a break.
    fn inlines(&mut self, items: &[Inline], rest: &str) {
        let mut open: Vec<(Mark, Option<Link>)> = Vec::new();
        let mut italic_open: Vec<usize> = Vec::new();
        for item in items {
            let c = item.common();
            let want = marks_of(c);
            let keep = open.iter().zip(&want).take_while(|(a, b)| a == b).count();
            while open.len() > keep {
                if let Some(m) = open.pop() {
                    self.close_mark(&m, &mut italic_open);
                }
            }
            for m in want.get(keep..).unwrap_or_default() {
                self.open_mark(m, &mut italic_open);
                open.push(m.clone());
            }
            self.depth_now = u8::try_from(open.len()).unwrap_or(u8::MAX);
            self.item(item, rest);
        }
        self.depth_now = 0;
        while let Some(m) = open.pop() {
            self.close_mark(&m, &mut italic_open);
        }
    }

    fn open_mark(&mut self, m: &(Mark, Option<Link>), italic_open: &mut Vec<usize>) {
        match m.0 {
            Mark::Bold => self.syn("**"),
            Mark::Italic => {
                italic_open.push(self.pieces.len());
                self.syn("*");
            }
            Mark::Strike => self.syn("~~"),
            Mark::Link => self.syn("["),
        }
    }

    fn close_mark(&mut self, m: &(Mark, Option<Link>), italic_open: &mut Vec<usize>) {
        match m.0 {
            Mark::Bold => self.syn("**"),
            Mark::Italic => {
                if let Some(open) = italic_open.pop() {
                    self.italics.push(Pair {
                        open,
                        close: self.pieces.len(),
                    });
                }
                self.syn("*");
            }
            Mark::Strike => self.syn("~~"),
            Mark::Link => {
                let (href, title) =
                    m.1.as_ref()
                        .map_or(("", ""), |l| (l.href.as_str(), l.title.as_str()));
                let s = format!("]({})", destination(href, title));
                self.syn(&s);
            }
        }
    }

    fn item(&mut self, item: &Inline, rest: &str) {
        match item {
            Inline::Text(t) => {
                let cover = self.cover(&t.common.ann, &t.common.anchors);
                for ch in t.text.chars() {
                    if ch == '\n' {
                        self.atom_in(AtomKind::SoftBreak, "\n".to_owned(), cover);
                        self.syn(rest);
                    } else {
                        self.text_char(ch, cover);
                    }
                }
            }
            Inline::Atom(a) => {
                let c = item.common();
                let (kind, s) = match a.as_ref() {
                    Atom::Math { tex, display, .. } => {
                        let d = if *display { "$$" } else { "$" };
                        let kind = if *display {
                            AtomKind::DisplayMath
                        } else {
                            AtomKind::InlineMath
                        };
                        let mut body = prefixed(tex, rest);
                        // A closing `$` at a line start closes only after a
                        // character that isn't a space: the `>` of a block
                        // quote's `>` with no space after it (spec §1.8).
                        if !*display && tex.ends_with('\n') && !rest.is_empty() {
                            body.truncate(body.len().saturating_sub(rest.len()));
                            body.push_str(rest.trim_end());
                        }
                        (kind, format!("{d}{body}{d}"))
                    }
                    Atom::Code { text, .. } => (AtomKind::CodeSpan, code_span(text)),
                    Atom::Image {
                        src, alt, title, ..
                    } => (image_kind(src), image(src, alt, title, rest)),
                    Atom::Citation { key, locator, .. } => (
                        AtomKind::Cite,
                        format!("![{}](cite:{key})", prefixed(locator, rest)),
                    ),
                    Atom::HardBreak { .. } => {
                        self.atom(AtomKind::Char, "\\".to_owned(), &c.ann, &c.anchors);
                        self.atom(AtomKind::SoftBreak, "\n".to_owned(), &c.ann, &c.anchors);
                        self.syn(rest);
                        return;
                    }
                    Atom::Html { raw, .. } => (AtomKind::InlineHtml, prefixed(raw, rest)),
                    Atom::Autolink { raw, .. } => (AtomKind::Autolink, format!("<{raw}>")),
                };
                self.paragraph_atom(kind, s, rest, &c.ann, &c.anchors);
            }
        }
    }

    /// Blocks in a container whose first-line prefix is already written.
    /// Between blocks: a line break, a blank line if `loose`, then `rest`.
    fn blocks(&mut self, blocks: &[Block], rest: &str, loose: bool, top: bool) {
        let mut prev: Option<&Block> = None;
        // Lists of one kind in a row alternate their bullet or delimiter,
        // or they would read as one list.
        let mut alternate = false;
        // A run of bullet lists right after a `- ` marker starts with `*`:
        // `- - -` would be a thematic break.
        let mut flip = false;
        for b in blocks {
            let run = matches!(
                (prev.map(|p| &p.kind), &b.kind),
                (
                    Some(BlockKindJson::BulletList { .. }),
                    BlockKindJson::BulletList { .. }
                ) | (
                    Some(BlockKindJson::OrderedList { .. }),
                    BlockKindJson::OrderedList { .. }
                )
            );
            alternate = run && !alternate;
            if !run {
                flip = matches!(b.kind, BlockKindJson::BulletList { .. })
                    && self.bullet_before() == Some('-');
            }
            if let Some(p) = prev {
                self.syn("\n");
                if loose || runs_on(&p.kind, &b.kind) {
                    self.syn(rest.trim_end());
                    self.syn("\n");
                }
                self.syn(rest);
            }
            let start = self.pieces.len();
            // In a tight item, a rule's `---` right under a paragraph line
            // would make that line a setext heading.
            let under_paragraph =
                !loose && matches!(prev.map(|p| &p.kind), Some(BlockKindJson::Paragraph { .. }));
            self.block(b, rest, alternate != flip, under_paragraph);
            if top {
                self.units.push(start..self.pieces.len());
            }
            prev = Some(b);
        }
    }

    fn block(&mut self, b: &Block, rest: &str, alternate: bool, under_paragraph: bool) {
        self.block_start(b.anchor_block.as_ref());
        match &b.kind {
            BlockKindJson::Paragraph { content } => self.inlines(content, rest),
            BlockKindJson::Heading { level, content }
                if *level <= 2 && keeps_line_feed(content) =>
            {
                // A formula over several lines, or a hard break, needs a
                // line feed, which only a setext heading can hold.
                self.inlines(content, rest);
                self.syn(&format!(
                    "\n{rest}{}",
                    if *level == 1 { "===" } else { "---" }
                ));
            }
            BlockKindJson::Heading { level, content } => {
                self.syn(&"#".repeat(usize::from(*level)));
                if !content.is_empty() {
                    self.syn(" ");
                }
                self.inlines(content, rest);
            }
            BlockKindJson::CodeBlock { info, text, cover } => {
                // A backtick fence's info string can't hold a backtick.
                let c = if info.contains('`') { '~' } else { '`' };
                let fence = c.to_string().repeat(longest_run(text, c).max(2) + 1);
                let s = format!(
                    "{fence}{}\n{rest}{}{fence}",
                    info_escaped(info),
                    prefixed(text, rest)
                );
                self.atom(AtomKind::CodeBlock, s, &cover.ann, &cover.anchors);
            }
            BlockKindJson::DisplayMath { tex, cover } => {
                let s = format!("$${}$$", prefixed(tex, rest));
                self.paragraph_atom(AtomKind::DisplayMath, s, rest, &cover.ann, &cover.anchors);
            }
            BlockKindJson::Picture {
                src,
                alt,
                title,
                cover,
            } => {
                let s = image(src, alt, title, rest);
                self.atom(image_kind(src), s, &cover.ann, &cover.anchors);
            }
            BlockKindJson::Rule { cover } => {
                // Right after a bullet marker, `---` (or `***`) would make
                // the whole line one thematic break; right under a
                // paragraph line, a setext underline.
                let s = if under_paragraph || self.after_bullet() {
                    "___"
                } else {
                    "---"
                };
                self.atom(
                    AtomKind::ThematicBreak,
                    s.to_owned(),
                    &cover.ann,
                    &cover.anchors,
                );
            }
            BlockKindJson::HtmlBlock { raw, cover } => {
                self.atom(
                    AtomKind::HtmlBlock,
                    prefixed(raw, rest),
                    &cover.ann,
                    &cover.anchors,
                );
            }
            BlockKindJson::Transclusion {
                entry,
                anchor_ref,
                cover,
            } => {
                let s = format!("![](tx:{entry}#{anchor_ref})");
                self.atom(AtomKind::Embed, s, &cover.ann, &cover.anchors);
            }
            BlockKindJson::Excerpt { capture, cover } => {
                let s = format!("![](ex:{capture})");
                self.atom(AtomKind::Embed, s, &cover.ann, &cover.anchors);
            }
            BlockKindJson::Blockquote { content } => {
                if content.is_empty() {
                    self.syn(">");
                } else {
                    self.syn("> ");
                    let inner = format!("{rest}> ");
                    self.blocks(content, &inner, true, false);
                }
            }
            BlockKindJson::BulletList {
                tight,
                items,
                checked,
            } => {
                let bullet = if alternate { "*" } else { "-" };
                let markers: Vec<String> = items.iter().map(|_| bullet.to_owned()).collect();
                self.list(items, &markers, checked.as_deref(), *tight, rest);
            }
            BlockKindJson::OrderedList {
                start,
                tight,
                items,
                checked,
            } => {
                let delim = if alternate { ")" } else { "." };
                let markers: Vec<String> = (0..items.len() as u64)
                    .map(|i| format!("{}{delim}", start.saturating_add(i)))
                    .collect();
                self.list(items, &markers, checked.as_deref(), *tight, rest);
            }
            BlockKindJson::Table { align, rows } => self.table(align, rows, rest),
        }
    }

    /// Whether the last syntax written, past block anchors, is a bullet
    /// list item's marker.
    fn after_bullet(&self) -> bool {
        self.bullet_before().is_some()
    }

    /// The bullet of the list marker the next block follows on its line.
    fn bullet_before(&self) -> Option<char> {
        let last = self
            .pieces
            .iter()
            .rev()
            .find(|p| !matches!(p, What::BlockStart(_)))?;
        match *last {
            What::Syntax { s } => match self.strings.get(s).map(String::as_str) {
                Some("- ") => Some('-'),
                Some("* ") => Some('*'),
                Some("+ ") => Some('+'),
                _ => None,
            },
            _ => None,
        }
    }

    fn list(
        &mut self,
        items: &[Vec<Block>],
        markers: &[String],
        checked: Option<&[Option<bool>]>,
        tight: bool,
        rest: &str,
    ) {
        for (i, (blocks, marker)) in items.iter().zip(markers).enumerate() {
            if i > 0 {
                self.syn("\n");
                if !tight {
                    self.syn(rest.trim_end());
                    self.syn("\n");
                }
                self.syn(rest);
            }
            let task = match checked.and_then(|c| c.get(i)).copied().flatten() {
                Some(true) => "[x] ",
                Some(false) => "[ ] ",
                None => "",
            };
            if blocks.is_empty() && task.is_empty() {
                self.syn(marker);
                continue;
            }
            self.syn(&format!("{marker} {task}"));
            let inner = format!("{rest}{}", " ".repeat(marker.len() + 1));
            self.blocks(blocks, &inner, !tight, false);
        }
    }

    fn table(&mut self, align: &[Option<ColumnAlign>], rows: &[Vec<Vec<Inline>>], rest: &str) {
        for (r, row) in rows.iter().enumerate() {
            if r > 0 {
                self.syn("\n");
                self.syn(rest);
            }
            self.syn("|");
            for cell in row {
                self.syn(" ");
                self.in_cell = true;
                self.inlines(cell, rest);
                self.in_cell = false;
                self.syn(" |");
            }
            if r == 0 {
                self.syn("\n");
                self.syn(rest);
                self.syn("|");
                for a in align {
                    self.syn(match a {
                        None => " --- |",
                        Some(ColumnAlign::Left) => " :-- |",
                        Some(ColumnAlign::Center) => " :-: |",
                        Some(ColumnAlign::Right) => " --: |",
                    });
                }
            }
        }
    }

    /// `_` for an italic element whose delimiter touches a `*` (so that
    /// `**_a_**` doesn't read as `***a***`).
    fn respell_italics(&mut self) {
        for p in self.italics.clone() {
            let touches =
                |i: usize, c: char| self.char_before(i) == Some(c) || self.char_after(i) == Some(c);
            let star = touches(p.open, '*') || touches(p.close, '*');
            // Nor where `_` would join an underscore next to it, a
            // delimiter or a literal one, into `__`.
            let underscore = touches(p.open, '_') || touches(p.close, '_');
            if star && !underscore {
                let underscore = self.intern("_");
                for i in [p.open, p.close] {
                    if let Some(x @ What::Syntax { .. }) = self.pieces.get_mut(i) {
                        *x = What::Syntax { s: underscore };
                    }
                }
            }
        }
    }

    /// The text of pieces `range`.
    fn layout(&self, range: Range<usize>) -> String {
        let mut text = String::new();
        for p in self.pieces.get(range).into_iter().flatten() {
            self.push_piece(&mut text, p);
        }
        text
    }

    /// The atom kind a piece stands for, if it is an atom.
    fn atom_kind(p: &Piece) -> Option<AtomKind> {
        match *p {
            What::Char { esc: Esc::None, .. } => Some(AtomKind::Char),
            What::Char {
                esc: Esc::Backslash,
                ..
            } => Some(AtomKind::Escape),
            What::Char {
                esc: Esc::Entity, ..
            } => Some(AtomKind::Entity),
            What::Atom { kind, .. } => Some(kind),
            _ => None,
        }
    }

    /// The first place where `got` differs from the unit's atoms: the piece
    /// of the atom that reads differently (`None` when the text reads as
    /// more atoms than written) and its byte offset. `None` when they agree.
    /// Compares as it walks, keeping no list of the expected atoms (04 M9).
    fn divergence(
        &self,
        unit: &Range<usize>,
        got: &[markdown::Atom],
        hard: &BTreeSet<usize>,
        depth: &[u8],
    ) -> Option<(Option<usize>, usize)> {
        let mut off = 0;
        let mut k = 0;
        // Whether the last atom written was a hard break's `\`.
        let mut after_break = false;
        for (i, p) in self
            .pieces
            .iter()
            .enumerate()
            .skip(unit.start)
            .take(unit.len())
        {
            let len = self.piece_len(p);
            if let Some(kind) = Self::atom_kind(p) {
                // A hard break is written as a `\` atom and a line feed;
                // any other `\` before a line feed must not read as one.
                let backslash = matches!(
                    p,
                    What::Atom {
                        kind: AtomKind::Char,
                        ..
                    }
                );
                let want_hard = backslash || (kind == AtomKind::SoftBreak && after_break);
                after_break = backslash;
                // And inside as many elements as written: emphasis that
                // pairs differently can still read as the same atoms.
                let want_depth = match *p {
                    What::Char { atom, .. } | What::Atom { atom, .. } => {
                        self.atom_depth.get(atom).copied()
                    }
                    _ => None,
                };
                let same = got.get(k).is_some_and(|g| {
                    (g.start, g.end, g.kind) == (off, off + len, kind)
                        && hard.contains(&g.start) == want_hard
                        && depth.get(k).copied() == want_depth
                });
                if !same {
                    return Some((Some(i), off));
                }
                k += 1;
            }
            off += len;
        }
        (k != got.len()).then_some((None, off))
    }

    /// Step 2: escapes text characters of each unit until it parses back to
    /// its atoms.
    fn repair(&mut self, profile: Profile) -> Result<(), Box<Diagnostic>> {
        for unit in self.units.clone() {
            let mut rounds = 0;
            let mut escalated = false;
            let mut grown = 0;
            let mut lazied = false;
            loop {
                let text = self.layout(unit.clone());
                let md = markdown::parse(&text, profile);
                drop(text);
                let depth: Vec<u8> = (0..md.atoms.len())
                    .map(|k| u8::try_from(md.inline_depth(k)).unwrap_or(u8::MAX))
                    .collect();
                let (got, hard) = (md.atoms, md.hard_breaks);
                let Some((at, near)) = self.divergence(&unit, &got, &hard, &depth) else {
                    break;
                };
                drop(got);
                if let Some(i) = at
                    && let Some(lazy) = self.lazy.remove(&i)
                    && let Some(What::Atom { s, .. }) = self.pieces.get_mut(i)
                {
                    *s = lazy;
                    continue;
                }
                rounds += 1;
                if rounds > MAX_REPAIRS && !escalated {
                    self.escape_all(unit.clone());
                    escalated = true;
                    rounds = 0;
                    continue;
                }
                let target = self.target(&unit, at).filter(|_| rounds <= MAX_REPAIRS);
                let Some(t) = target else {
                    if !escalated {
                        self.escape_all(unit.clone());
                        escalated = true;
                        rounds = 0;
                        continue;
                    }
                    if !lazied && self.all_lazy(&unit) {
                        lazied = true;
                        escalated = false;
                        rounds = 0;
                        continue;
                    }
                    if grown < MAX_FENCE_GROWTH && self.lengthen_code_spans(&unit) {
                        grown += 1;
                        rounds = 0;
                        continue;
                    }
                    return Err(Box::new(model_error(format!(
                        "the content can't be written as Markdown that reads back the same \
                         (near byte {near} of a block)"
                    ))));
                };
                self.escape(t);
            }
        }
        Ok(())
    }

    fn escape(&mut self, i: usize) {
        if let Some(p) = self.pieces.get_mut(i)
            && let What::Char {
                atom,
                c,
                esc: Esc::None,
            } = *p
        {
            // A backslash doesn't stop a backtick from closing a code span
            // opened before it (`` `a\` `` is the code `a\`): an entity does.
            let esc = if c.is_ascii_punctuation() && c != '`' {
                Esc::Backslash
            } else {
                Esc::Entity
            };
            *p = What::Char { atom, c, esc };
        }
    }

    fn escape_all(&mut self, unit: Range<usize>) {
        for i in unit {
            if matches!(
                self.pieces.get(i).copied(),
                Some(What::Char { c, esc: Esc::None, .. }) if c.is_ascii_punctuation()
            ) {
                self.escape(i);
            }
        }
    }

    fn unescaped_char(&self, i: usize) -> Option<char> {
        match self.pieces.get(i).copied() {
            Some(What::Char {
                c, esc: Esc::None, ..
            }) => Some(c),
            _ => None,
        }
    }

    /// The text character to escape for the first difference, at piece `at`
    /// (`None`: past the unit's last atom).
    fn target(&self, unit: &Range<usize>, at: Option<usize>) -> Option<usize> {
        if let Some(i) = at
            && let Some(c) = self.unescaped_char(i)
        {
            if c.is_ascii_punctuation() || c.is_whitespace() {
                return Some(i);
            }
            // `1. x`: escape the `.` rather than the digit; failing that,
            // the delimiter before the letter (`**x` read as strong).
            let punct = |j: &usize| {
                self.unescaped_char(*j)
                    .is_some_and(|c| c.is_ascii_punctuation())
            };
            let next_punct = (i + 1..unit.end)
                .take(12)
                .take_while(|&j| !self.is_break(j))
                .find(punct);
            let prev_punct = || {
                (unit.start..i)
                    .rev()
                    .take(12)
                    .take_while(|&j| !self.is_break(j))
                    .find(punct)
            };
            return Some(next_punct.or_else(prev_punct).unwrap_or(i));
        }
        let here = at.unwrap_or(unit.end);
        (here.saturating_add(1).min(unit.end)..unit.end)
            .find(|&j| self.unescaped_char(j).is_some())
            .or_else(|| {
                (unit.start..here)
                    .rev()
                    .find(|&j| self.unescaped_char(j).is_some())
            })
    }

    /// Writes every multi-line atom of the unit with lazy lines and starts
    /// its escapes over: a table or other block that the container prefixes
    /// let form can break the paragraph before its first such atom, where
    /// the per-atom fallback isn't reached.
    fn all_lazy(&mut self, unit: &Range<usize>) -> bool {
        let lazy: Vec<(usize, usize)> = self
            .lazy
            .range(unit.clone())
            .map(|(&i, &s)| (i, s))
            .collect();
        if lazy.is_empty() {
            return false;
        }
        for (i, lazy) in lazy {
            self.lazy.remove(&i);
            if let Some(What::Atom { s, .. }) = self.pieces.get_mut(i) {
                *s = lazy;
            }
        }
        self.unescape(unit);
        true
    }

    /// Drops the unit's escapes, for a repair to start over.
    fn unescape(&mut self, unit: &Range<usize>) {
        for i in unit.clone() {
            if let Some(What::Char { esc, .. }) = self.pieces.get_mut(i) {
                *esc = Esc::None;
            }
        }
    }

    /// Writes each code span in the unit with a fence one backtick longer.
    /// A backtick that escapes can't reach, in an image's alt text or a
    /// link title, can pair with a code span's fence (`![`](u)`x``).
    fn lengthen_code_spans(&mut self, unit: &Range<usize>) -> bool {
        let mut any = false;
        for i in unit.clone() {
            let Some(What::Atom {
                kind: AtomKind::CodeSpan,
                s,
                ..
            }) = self.pieces.get(i).copied()
            else {
                continue;
            };
            let Some(longer) = self.strings.get(s).and_then(|w| longer_code_span(w)) else {
                continue;
            };
            let s = self.string(longer);
            if let Some(What::Atom { s: at, .. }) = self.pieces.get_mut(i) {
                *at = s;
                any = true;
            }
        }
        if any {
            self.unescape(unit);
        }
        any
    }

    fn is_break(&self, i: usize) -> bool {
        matches!(
            self.pieces.get(i).copied(),
            Some(What::Atom {
                kind: AtomKind::SoftBreak,
                ..
            })
        )
    }
}

impl PartW {
    fn char_before(&self, i: usize) -> Option<char> {
        self.pieces
            .get(..i)?
            .iter()
            .rev()
            .find_map(|p| self.edge_char(p, true))
    }

    fn char_after(&self, i: usize) -> Option<char> {
        self.pieces
            .get(i + 1..)?
            .iter()
            .find_map(|p| self.edge_char(p, false))
    }
}

/// An info string as written: it reads backslash escapes and entity
/// references, so a `\\` before punctuation and a `&` that starts one are
/// escaped.
fn info_escaped(info: &str) -> String {
    let mut out = String::with_capacity(info.len());
    for (i, c) in info.char_indices() {
        let after = info.get(i + c.len_utf8()..).unwrap_or_default();
        let entity = || {
            let name = after.split(';').next().unwrap_or_default();
            after.contains(';')
                && !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '#')
        };
        let escape = match c {
            '\\' => after.starts_with(|n: char| n.is_ascii_punctuation()),
            '&' => entity(),
            _ => false,
        };
        if escape {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Whether block `next`, written on the line after `prev` with no blank
/// line between (a tight list item), would read as part of it: a second
/// block quote or table joins the first, and an HTML block that only a
/// blank line ends (CommonMark types 6 and 7) takes in whatever follows.
fn runs_on(prev: &BlockKindJson, next: &BlockKindJson) -> bool {
    match (prev, next) {
        (BlockKindJson::Blockquote { .. }, BlockKindJson::Blockquote { .. })
        | (BlockKindJson::Table { .. }, BlockKindJson::Table { .. }) => true,
        (BlockKindJson::HtmlBlock { raw, .. }, _) => !ends_by_itself(raw),
        _ => false,
    }
}

/// Whether an HTML block ends at its own end marker (CommonMark types 1 to
/// 5) rather than at a blank line.
fn ends_by_itself(raw: &str) -> bool {
    let lower = raw
        .get(..raw.len().min(12))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let tag = |name: &str| {
        lower
            .strip_prefix(name)
            .is_some_and(|r| r.is_empty() || r.starts_with([' ', '\t', '>', '\n']))
    };
    tag("<pre")
        || tag("<script")
        || tag("<style")
        || tag("<textarea")
        || lower.starts_with("<!--")
        || lower.starts_with("<?")
        || lower.starts_with("<![cdata[")
        || lower
            .strip_prefix("<!")
            .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_alphabetic()))
}

/// Whether heading content holds a line feed that must stay: a hard
/// break, or one inside a formula, an image's alt text or title, raw HTML
/// or a link title.
fn keeps_line_feed(content: &[Inline]) -> bool {
    content.iter().any(|i| {
        let in_atom = match i {
            Inline::Atom(a) => match a.as_ref() {
                Atom::Math { tex, .. } => tex.contains('\n'),
                Atom::Image { alt, title, .. } => alt.contains('\n') || title.contains('\n'),
                Atom::Html { raw, .. } => raw.contains('\n'),
                Atom::HardBreak { .. } => true,
                _ => false,
            },
            Inline::Text(_) => false,
        };
        let in_link = i
            .common()
            .link
            .as_ref()
            .is_some_and(|l| l.title.contains('\n'));
        in_atom || in_link
    })
}

/// An item's elements, outermost first, with the link's destination.
fn marks_of(c: &Common) -> Vec<(Mark, Option<Link>)> {
    c.marks
        .iter()
        .map(|m| {
            let link = (*m == Mark::Link)
                .then(|| c.link.as_deref().cloned())
                .flatten();
            (*m, link)
        })
        .collect()
}

/// Adds `rest` after each line feed (continuation lines in containers).
fn prefixed(text: &str, rest: &str) -> String {
    if rest.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        out.push_str(line);
        if lines.peek().is_some() {
            out.push('\n');
            // After a final line feed too: the closing fence or `$$` follows.
            out.push_str(rest);
        }
    }
    out
}

fn longest_run(text: &str, c: char) -> usize {
    let mut best = 0;
    let mut cur = 0;
    for ch in text.chars() {
        if ch == c {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

/// A code span with the shortest backtick run the text doesn't hold, padded
/// with a space on each side when CommonMark would otherwise strip or join.
fn code_span(text: &str) -> String {
    code_span_from(text, 1)
}

/// A written code span again, with a fence one backtick longer.
fn longer_code_span(written: &str) -> Option<String> {
    let k = written.chars().take_while(|&c| c == '`').count();
    let inner = written.get(k..written.len().checked_sub(k)?)?;
    let text = if inner.len() >= 2
        && inner.starts_with(' ')
        && inner.ends_with(' ')
        && !inner.bytes().all(|b| b == b' ')
    {
        inner.get(1..inner.len() - 1)?
    } else {
        inner
    };
    Some(code_span_from(text, k + 1))
}

/// A code span whose fence is at least `min` backticks long.
fn code_span_from(text: &str, min: usize) -> String {
    let mut n = min;
    while has_run(text, '`', n) {
        n += 1;
    }
    let fence = "`".repeat(n);
    let pad = text.starts_with('`')
        || text.ends_with('`')
        || (text.len() >= 2
            && text.starts_with(' ')
            && text.ends_with(' ')
            && !text.bytes().all(|b| b == b' '));
    let pad = if pad { " " } else { "" };
    format!("{fence}{pad}{text}{pad}{fence}")
}

fn has_run(text: &str, c: char, n: usize) -> bool {
    let mut cur = 0;
    for ch in text.chars().chain(std::iter::once('\0')) {
        if ch == c {
            cur += 1;
        } else {
            if cur == n {
                return true;
            }
            cur = 0;
        }
    }
    false
}

fn image_kind(src: &str) -> AtomKind {
    if src.starts_with("cite:") {
        AtomKind::Cite
    } else if src.starts_with("tx:") || src.starts_with("ex:") {
        AtomKind::Embed
    } else {
        AtomKind::Image
    }
}

fn image(src: &str, alt: &str, title: &str, rest: &str) -> String {
    format!("![{}]({})", prefixed(alt, rest), destination(src, title))
}

/// A link or image destination and title: `<…>` when the destination holds
/// spaces, parentheses or angle brackets.
fn destination(dest: &str, title: &str) -> String {
    let needs_angle = dest.is_empty()
        || dest
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>'));
    let mut out = String::new();
    if needs_angle {
        out.push('<');
        for c in dest.chars() {
            if matches!(c, '<' | '>' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('>');
    } else {
        for c in dest.chars() {
            if c == '\\' {
                out.push('\\');
            }
            out.push(c);
        }
    }
    if !title.is_empty() {
        out.push_str(" \"");
        for c in title.chars() {
            if matches!(c, '"' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
    }
    out
}

/// The envelope escape (spec §1.6): one more backslash before a line that
/// is backslashes then `:::`.
fn env_escape(line: &str) -> String {
    if line.trim_start_matches('\\').starts_with(":::") {
        format!("\\{line}")
    } else {
        line.to_owned()
    }
}

/// A written span part: clean text, atom offsets and block anchor offsets.
struct Written {
    name: PartName,
    clean: String,
    atoms: Vec<(usize, usize)>,
    /// Each atom's entry in `covers`.
    atom_cover: Vec<u32>,
    covers: Vec<Covered>,
    block_anchors: Vec<(String, usize)>,
}

impl Written {
    /// Runs of atoms with the same cover entry: (first, end, entry).
    fn runs(&self) -> Vec<(usize, usize, &Covered)> {
        let mut out: Vec<(usize, usize, u32)> = Vec::new();
        for (i, &c) in self.atom_cover.iter().enumerate() {
            match out.last_mut() {
                Some(r) if r.2 == c && r.1 == i => r.1 = i + 1,
                _ => out.push((i, i + 1, c)),
            }
        }
        out.into_iter()
            .filter_map(|(a, b, c)| {
                let c = self.covers.get(usize::try_from(c).ok()?)?;
                Some((a, b, c))
            })
            .collect()
    }
}

fn finish_part(mut w: PartW, name: PartName, profile: Profile) -> Result<Written, Box<Diagnostic>> {
    // A part whose pieces already pass the source cap can't be saved:
    // refuse it before `repair` parses it back, at many times its size.
    // Escapes and line prefixes only add bytes, so this counts the syntax
    // between items that `written_at_least` leaves out (04 M9, DEC-24;
    // security review of DEC-24, second pass).
    let least: usize = w.pieces.iter().map(|p| w.piece_len(p)).sum();
    if least > annotate::MAX_SOURCE_BYTES {
        return Err(Box::new(err(
            annotate::E_BUDGET,
            format!(
                "the {} part alone would be at least {least} bytes; an entry holds at most {}",
                name.as_str(),
                annotate::MAX_SOURCE_BYTES
            ),
        )));
    }
    w.respell_italics();
    // A body whose tables pass the cap is refused before `repair` parses
    // it back (04 M9, DEC-24 follow-up); reading the entry would refuse it
    // anyway.
    if profile == Profile::Block
        && let Some(d) = annotate::tables_too_big(&w.layout(0..w.pieces.len()))
    {
        return Err(Box::new(d));
    }
    w.repair(profile)?;
    let clean = w.layout(0..w.pieces.len());
    let mut atoms = vec![(0, 0); w.atoms.len()];
    let mut block_anchors = Vec::new();
    let mut off = 0;
    for p in &w.pieces {
        let len = w.piece_len(p);
        match *p {
            What::BlockStart(n) => {
                if let Some(id) = w.block_anchors.get(n) {
                    block_anchors.push((id.clone(), off));
                }
            }
            What::Char { atom, .. } | What::Atom { atom, .. } => {
                if let Some(a) = atoms.get_mut(atom) {
                    *a = (off, off + len);
                }
            }
            What::Syntax { .. } => {}
        }
        off += len;
    }
    Ok(Written {
        name,
        clean,
        atoms,
        atom_cover: w.atoms,
        covers: w.covers,
        block_anchors,
    })
}

fn write_inline_part(items: &[Inline], name: PartName) -> Result<Written, Box<Diagnostic>> {
    let mut w = PartW::default();
    w.inlines(items, "");
    w.units.push(0..w.pieces.len());
    w.syn("\n");
    finish_part(w, name, Profile::Inline)
}

fn write_body(blocks: &[Block]) -> Result<Written, Box<Diagnostic>> {
    let mut w = PartW::default();
    w.blocks(blocks, "", true, true);
    if !blocks.is_empty() {
        w.syn("\n");
    }
    finish_part(w, PartName::Body, Profile::Block)
}

fn write_note(items: &[Inline]) -> Result<String, Box<Diagnostic>> {
    let mut w = PartW::default();
    w.inlines(items, "");
    w.units.push(0..w.pieces.len());
    let written = finish_part(w, PartName::Notes, Profile::Note)?;
    Ok(written.clean)
}

/// A span: (part, first atom, one past the last atom).
type Extent = (PartName, usize, usize);

/// Each ID's atoms must be one run in one part (AN15, A1).
fn extents(
    parts: &[Written],
    pick: impl Fn(&Covered) -> &Vec<String>,
    what: &str,
    diags: &mut Vec<Diagnostic>,
) -> BTreeMap<String, Extent> {
    // Each ID's runs, in order: the work is runs times IDs per run, not
    // atoms times IDs (04 M9).
    let mut seen: BTreeMap<String, Vec<(PartName, usize, usize)>> = BTreeMap::new();
    for p in parts {
        for (a, b, c) in p.runs() {
            for id in pick(c) {
                seen.entry(id.clone()).or_default().push((p.name, a, b));
            }
        }
    }
    let mut out = BTreeMap::new();
    for (id, at) in seen {
        if !lex::is_id(&id) {
            diags.push(model_error(format!(
                "{what} ID {:?} is not a valid ID",
                trunc(&id)
            )));
            continue;
        }
        let parts: BTreeSet<PartName> = at.iter().map(|(p, _, _)| *p).collect();
        if parts.len() > 1 {
            diags.push(err(
                E_CROSS_PART,
                format!("{what} '{id}' covers content in more than one part"),
            ));
            continue;
        }
        // Runs come in atom order; together they must be one range.
        let joined = at.windows(2).all(|w| match (w.first(), w.get(1)) {
            (Some(x), Some(y)) => x.2 == y.1,
            _ => true,
        });
        let (Some(&(part, first, _)), Some(&(_, _, end))) = (at.first(), at.last()) else {
            continue;
        };
        if !joined {
            diags.push(err(
                E_DISCONTIGUOUS,
                format!("{what} '{id}' covers separate ranges (AN15)"),
            ));
            continue;
        }
        out.insert(id, (part, first, end));
    }
    out
}

fn trunc(s: &str) -> &str {
    let mut end = s.len().min(40);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.get(..end).unwrap_or_default()
}

/// Writes a model as its canonical source (WIT `editor.serialize-entry`).
/// The source is checked by reading it back. Takes the model, so that it is
/// freed before the check reads the source again.
pub fn serialize(mut model: Model) -> Result<String, Vec<Diagnostic>> {
    // A model whose content alone passes the source cap is refused before
    // it is written: the writer parses each unit back as it goes, so a
    // model under the model cap could otherwise cost many times the source
    // cap first (04 M9, DEC-24; security review of DEC-24).
    let least = written_at_least(&model);
    if least > annotate::MAX_SOURCE_BYTES {
        return Err(vec![err(
            annotate::E_BUDGET,
            format!(
                "the model's content alone is {least} bytes; an entry holds at most {}",
                annotate::MAX_SOURCE_BYTES
            ),
        )]);
    }
    drop_empty_paragraphs(&mut model.body);
    let src = write(&model)?;
    // Keep what the check needs, then free the model before the file is
    // read again: two models of a long entry don't fit the memory budget
    // together (04 M9).
    let want = content_json(&model);
    let want_blocks = block_anchors(&model);
    drop(model);
    // A model that writes out over the source cap is refused before the
    // file is read again (04 M9).
    if let Some(d) = annotate::source_too_big(src.len()) {
        return Err(vec![d]);
    }
    let doc = annotate::analyse(&src);
    if doc.has_errors() {
        return Err(doc.diagnostics);
    }
    let back = entry::from_doc(&doc);
    drop(doc);
    if content_json(&back) != want {
        if want_blocks.iter().any(Option::is_some) && block_anchors(&back) != want_blocks {
            return Err(vec![err(
                annotate::E_ANCHOR_BLOCK,
                "a block anchor must name the outermost block that starts where it does \
                 (spec §7.1)"
                    .to_owned(),
            )]);
        }
        return Err(vec![model_error(
            "the model can't be written so that it reads back the same",
        )]);
    }
    Ok(src)
}

/// A lower bound on the size of a model's written source: the bytes of
/// each item's own text, which the writer writes once, escaped or as is,
/// never shorter. A link's `href` and `title` are left out, as items share
/// them, and so are IDs and the markup between items.
fn written_at_least(m: &Model) -> usize {
    fn inline(items: &[Inline]) -> usize {
        items
            .iter()
            .map(|i| match i {
                Inline::Text(t) => t.text.len(),
                Inline::Atom(a) => match a.as_ref() {
                    Atom::Math { tex, .. } => tex.len(),
                    Atom::Code { text, .. } => text.len(),
                    Atom::Image {
                        src, alt, title, ..
                    } => src.len() + alt.len() + title.len(),
                    Atom::Citation { key, locator, .. } => key.len() + locator.len(),
                    Atom::HardBreak { .. } => 0,
                    Atom::Html { raw, .. } | Atom::Autolink { raw, .. } => raw.len(),
                },
            })
            .sum()
    }
    fn blocks(bs: &[Block]) -> usize {
        bs.iter()
            .map(|b| match &b.kind {
                BlockKindJson::Paragraph { content } | BlockKindJson::Heading { content, .. } => {
                    inline(content)
                }
                BlockKindJson::BulletList { items, .. }
                | BlockKindJson::OrderedList { items, .. } => items.iter().map(|i| blocks(i)).sum(),
                BlockKindJson::Blockquote { content } => blocks(content),
                BlockKindJson::Table { rows, .. } => rows.iter().flatten().map(|c| inline(c)).sum(),
                BlockKindJson::CodeBlock { info, text, .. } => info.len() + text.len(),
                BlockKindJson::DisplayMath { tex, .. } => tex.len(),
                BlockKindJson::Picture {
                    src, alt, title, ..
                } => src.len() + alt.len() + title.len(),
                BlockKindJson::Rule { .. } => 0,
                BlockKindJson::HtmlBlock { raw, .. } => raw.len(),
                BlockKindJson::Transclusion {
                    entry, anchor_ref, ..
                } => entry.len() + anchor_ref.len(),
                BlockKindJson::Excerpt { capture, .. } => capture.len(),
            })
            .sum()
    }
    let verbatim = [&m.front_matter, &m.references, &m.excerpts]
        .into_iter()
        .flatten()
        .map(String::len)
        .sum::<usize>();
    verbatim
        + inline(&m.title)
        + inline(&m.subtitle)
        + blocks(&m.body)
        + m.notes.values().map(|n| inline(n)).sum::<usize>()
}

/// A model's content (all but the derived `numbers` and `anchors`) as
/// compact JSON, for the read-back check.
fn content_json(m: &Model) -> String {
    #[derive(serde::Serialize)]
    struct Content<'a> {
        front_matter: &'a Option<String>,
        title: &'a [Inline],
        subtitle: &'a [Inline],
        body: &'a [Block],
        notes: &'a BTreeMap<String, Vec<Inline>>,
        references: &'a Option<String>,
        excerpts: &'a Option<String>,
    }
    serde_json::to_string(&Content {
        front_matter: &m.front_matter,
        title: &m.title,
        subtitle: &m.subtitle,
        body: &m.body,
        notes: &m.notes,
        references: &m.references,
        excerpts: &m.excerpts,
    })
    .unwrap_or_default()
}

/// Every body block's `anchor_block`, in document order.
/// Leaves out paragraphs with no content and no block anchor, as
/// `parse-entry` does: Markdown can't write one, and the editor makes them
/// (an empty line).
fn drop_empty_paragraphs(blocks: &mut Vec<Block>) {
    blocks.retain(|b| {
        !matches!(&b.kind, BlockKindJson::Paragraph { content } if content.is_empty())
            || b.anchor_block.is_some()
    });
    for b in blocks {
        match &mut b.kind {
            BlockKindJson::Blockquote { content } => drop_empty_paragraphs(content),
            BlockKindJson::BulletList { items, .. } | BlockKindJson::OrderedList { items, .. } => {
                items.iter_mut().for_each(drop_empty_paragraphs);
            }
            _ => {}
        }
    }
}

fn block_anchors(m: &Model) -> Vec<Option<String>> {
    fn walk(bs: &[Block], out: &mut Vec<Option<String>>) {
        for b in bs {
            out.push(b.anchor_block.clone());
            match &b.kind {
                BlockKindJson::Blockquote { content } => walk(content, out),
                BlockKindJson::BulletList { items, .. }
                | BlockKindJson::OrderedList { items, .. } => {
                    for i in items {
                        walk(i, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&m.body, &mut out);
    out
}

/// The canonical source of a model, without the read-back check.
pub fn write(model: &Model) -> Result<String, Vec<Diagnostic>> {
    let mut diags = Vec::new();
    let mut parts = Vec::new();
    let mut take = |r: Result<Written, Box<Diagnostic>>, diags: &mut Vec<Diagnostic>| match r {
        Ok(w) => parts.push(w),
        Err(d) => diags.push(*d),
    };
    take(write_inline_part(&model.title, PartName::Title), &mut diags);
    if !model.subtitle.is_empty() {
        take(
            write_inline_part(&model.subtitle, PartName::Subtitle),
            &mut diags,
        );
    }
    take(write_body(&model.body), &mut diags);
    let mut notes = BTreeMap::new();
    for (id, items) in &model.notes {
        if !lex::is_id(id) {
            diags.push(model_error(format!(
                "note ID {:?} is not a valid ID",
                trunc(id)
            )));
            continue;
        }
        match write_note(items) {
            Ok(t) => {
                notes.insert(id.clone(), t);
            }
            Err(d) => diags.push(*d),
        }
    }
    if !diags.is_empty() {
        return Err(diags);
    }

    let ann = extents(&parts, |c| &c.ann, "annotation", &mut diags);
    let ranges = extents(&parts, |c| &c.anchors, "anchor", &mut diags);
    let mut block_ids = BTreeSet::new();
    for p in &parts {
        for (id, _) in &p.block_anchors {
            if !lex::is_id(id) {
                diags.push(model_error(format!(
                    "anchor ID {:?} is not a valid ID",
                    trunc(id)
                )));
            } else if ranges.contains_key(id) || !block_ids.insert(id.clone()) {
                diags.push(err(
                    E_DUP_ID,
                    format!("anchor ID '{id}' is used more than once in this entry"),
                ));
            }
        }
    }
    for id in ann.keys() {
        if !notes.contains_key(id) {
            diags.push(err(E_NOTE_MISSING, format!("'{id}' has no note")));
        }
    }
    let covered: BTreeSet<&String> = parts
        .iter()
        .flat_map(|p| p.covers.iter().flat_map(|c| c.ann.iter()))
        .collect();
    for id in notes.keys() {
        if !covered.contains(id) {
            diags.push(err(E_NOTE_ORPHAN, format!("note '{id}' has no span")));
        }
    }
    if !diags.is_empty() {
        return Err(diags);
    }

    // N-ORDER, N-TIE (AN3, AN17).
    let mut order: Vec<(usize, usize, usize, &String)> = ann
        .iter()
        .map(|(id, (p, gs, ge))| (annotate::part_rank(*p), *gs, *ge, id))
        .collect();
    order.sort();
    let numbers: BTreeMap<&String, usize> = order
        .iter()
        .enumerate()
        .map(|(n, (_, _, _, id))| (*id, n + 1))
        .collect();

    let mut out: Vec<String> = Vec::new();
    if let Some(fm) = &model.front_matter {
        out.push("+++".to_owned());
        if !fm.is_empty() {
            out.extend(fm.split('\n').map(str::to_owned));
        }
        out.push("+++".to_owned());
    }
    for p in &parts {
        // Spec §1.9 rule 3: ends (by number), anchor ends, block anchors,
        // anchor starts, starts (by number).
        let mut inserts: Vec<(usize, (u8, usize, String), String)> = Vec::new();
        let at = |i: usize| p.atoms.get(i).copied().unwrap_or_default();
        for (id, (part, gs, ge)) in &ann {
            if *part != p.name {
                continue;
            }
            let n = numbers.get(id).copied().unwrap_or_default();
            inserts.push((
                at(*gs).0,
                (4, n, String::new()),
                format!("[]{{ann-start={id}}}"),
            ));
            inserts.push((
                at(ge - 1).1,
                (0, n, String::new()),
                format!("[]{{ann-end={id}}}"),
            ));
        }
        for (id, (part, gs, ge)) in &ranges {
            if *part != p.name {
                continue;
            }
            inserts.push((
                at(*gs).0,
                (3, 0, id.clone()),
                format!("[]{{anchor-start={id}}}"),
            ));
            inserts.push((
                at(ge - 1).1,
                (1, 0, id.clone()),
                format!("[]{{anchor-end={id}}}"),
            ));
        }
        for (id, off) in &p.block_anchors {
            inserts.push((*off, (2, 0, id.clone()), format!("[]{{anchor-block={id}}}")));
        }
        let text = lex::annotate(&p.clean, &mut inserts);
        if p.name == PartName::Subtitle && text.trim().is_empty() {
            continue;
        }
        out.push(format!("::: {}", p.name.as_str()));
        let mut lines: Vec<&str> = text.split('\n').collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        out.extend(lines.into_iter().map(env_escape));
        out.push(":::".to_owned());
    }
    if !notes.is_empty() {
        out.push("::: notes".to_owned());
        let mut by_number: Vec<(usize, &String)> = notes
            .keys()
            .map(|id| (numbers.get(id).copied().unwrap_or_default(), id))
            .collect();
        by_number.sort();
        for (_, id) in by_number {
            let text = notes.get(id).map(String::as_str).unwrap_or_default();
            let line = format!("[^{id}]: {}", text.replace(lex::SIGIL, lex::ESC_TOKEN));
            out.push(env_escape(line.trim_end()));
        }
        out.push(":::".to_owned());
    }
    for (name, text) in [
        (PartName::References, &model.references),
        (PartName::Excerpts, &model.excerpts),
    ] {
        let Some(text) = text.as_deref().filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        out.push(format!("::: {}", name.as_str()));
        let mut lines: Vec<&str> = text.split('\n').collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        out.extend(lines.into_iter().map(env_escape));
        out.push(":::".to_owned());
    }
    Ok(out.join("\n") + "\n")
}

/// The canonical source of a valid analysed entry (for W-NONCANON and
/// `parse-entry`'s write-back check).
pub fn canonical(doc: &annotate::Doc) -> Result<String, Vec<Diagnostic>> {
    serialize(entry::from_doc(doc))
}

#[cfg(test)]
mod tests;
