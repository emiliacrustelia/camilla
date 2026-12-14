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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Esc {
    None,
    Backslash,
    Entity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    /// Delimiters, prefixes, fences: no atom.
    Syntax,
    /// One text character.
    Char { atom: usize, c: char, esc: Esc },
    /// Any other atom, written whole.
    Atom { atom: usize, kind: AtomKind },
    /// Where block anchor `n` goes (empty).
    BlockStart(usize),
}

#[derive(Debug, Clone)]
struct Piece {
    s: String,
    what: What,
}

impl Piece {
    fn char_text(c: char, esc: Esc) -> String {
        match esc {
            Esc::None => c.to_string(),
            Esc::Backslash => format!("\\{c}"),
            Esc::Entity => format!("&#{};", u32::from(c)),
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
    atoms: Vec<Covered>,
    block_anchors: Vec<String>,
    italics: Vec<Pair>,
    /// Piece ranges checked on their own (top-level blocks, or the whole
    /// part), each with its profile.
    units: Vec<Range<usize>>,
}

fn model_error(msg: impl Into<String>) -> Diagnostic {
    rc_error(E_MODEL, msg)
}

fn err(code: &str, msg: String) -> Diagnostic {
    rc_error(code, msg)
}

impl PartW {
    fn syn(&mut self, s: &str) {
        if !s.is_empty() {
            self.pieces.push(Piece {
                s: s.to_owned(),
                what: What::Syntax,
            });
        }
    }

    fn new_atom(&mut self, ann: &[String], anchors: &[String]) -> usize {
        self.atoms.push(Covered {
            ann: ann.to_vec(),
            anchors: anchors.to_vec(),
        });
        self.atoms.len() - 1
    }

    fn atom(&mut self, kind: AtomKind, s: String, ann: &[String], anchors: &[String]) {
        let atom = self.new_atom(ann, anchors);
        self.pieces.push(Piece {
            s,
            what: What::Atom { atom, kind },
        });
    }

    fn text_char(&mut self, c: char, common: &Common) {
        let atom = self.new_atom(&common.ann, &common.anchors);
        self.pieces.push(Piece {
            s: c.to_string(),
            what: What::Char {
                atom,
                c,
                esc: Esc::None,
            },
        });
    }

    fn block_start(&mut self, anchor: Option<&String>) {
        if let Some(id) = anchor {
            self.block_anchors.push(id.clone());
            self.pieces.push(Piece {
                s: String::new(),
                what: What::BlockStart(self.block_anchors.len() - 1),
            });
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
            self.item(item, rest);
        }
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
                for ch in t.text.chars() {
                    if ch == '\n' {
                        self.atom(
                            AtomKind::SoftBreak,
                            "\n".to_owned(),
                            &t.common.ann,
                            &t.common.anchors,
                        );
                        self.syn(rest);
                    } else {
                        self.text_char(ch, &t.common);
                    }
                }
            }
            Inline::Atom(a) => {
                let c = item.common();
                let (kind, s) = match a {
                    Atom::Math { tex, display, .. } => {
                        let d = if *display { "$$" } else { "$" };
                        let kind = if *display {
                            AtomKind::DisplayMath
                        } else {
                            AtomKind::InlineMath
                        };
                        (kind, format!("{d}{}{d}", prefixed(tex, rest)))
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
                self.atom(kind, s, &c.ann, &c.anchors);
            }
        }
    }

    /// Blocks in a container whose first-line prefix is already written.
    /// Between blocks: a line break, a blank line if `loose`, then `rest`.
    fn blocks(&mut self, blocks: &[Block], rest: &str, loose: bool, top: bool) {
        let mut prev: Option<&Block> = None;
        for b in blocks {
            if prev.is_some() {
                self.syn("\n");
                if loose {
                    self.syn(rest.trim_end());
                    self.syn("\n");
                }
                self.syn(rest);
            }
            let start = self.pieces.len();
            self.block(b, rest, prev);
            if top {
                self.units.push(start..self.pieces.len());
            }
            prev = Some(b);
        }
    }

    fn block(&mut self, b: &Block, rest: &str, prev: Option<&Block>) {
        self.block_start(b.anchor_block.as_ref());
        match &b.kind {
            BlockKindJson::Paragraph { content } => self.inlines(content, rest),
            BlockKindJson::Heading { level, content } => {
                self.syn(&"#".repeat(usize::from(*level)));
                if !content.is_empty() {
                    self.syn(" ");
                }
                self.inlines(content, rest);
            }
            BlockKindJson::CodeBlock { info, text, cover } => {
                let fence = "`".repeat(longest_run(text, '`').max(2) + 1);
                let s = format!("{fence}{info}\n{rest}{}{fence}", prefixed(text, rest));
                self.atom(AtomKind::CodeBlock, s, &cover.ann, &cover.anchors);
            }
            BlockKindJson::DisplayMath { tex, cover } => {
                let s = format!("$${}$$", prefixed(tex, rest));
                self.atom(AtomKind::DisplayMath, s, &cover.ann, &cover.anchors);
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
                self.atom(
                    AtomKind::ThematicBreak,
                    "---".to_owned(),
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
                // Two lists in a row would read as one: alternate the bullet.
                let bullet = match prev.map(|p| &p.kind) {
                    Some(BlockKindJson::BulletList { .. }) => "*",
                    _ => "-",
                };
                let markers: Vec<String> = items.iter().map(|_| bullet.to_owned()).collect();
                self.list(items, &markers, checked.as_deref(), *tight, rest);
            }
            BlockKindJson::OrderedList {
                start,
                tight,
                items,
                checked,
            } => {
                let delim = match prev.map(|p| &p.kind) {
                    Some(BlockKindJson::OrderedList { .. }) => ")",
                    _ => ".",
                };
                let markers: Vec<String> = (0..items.len() as u64)
                    .map(|i| format!("{}{delim}", start.saturating_add(i)))
                    .collect();
                self.list(items, &markers, checked.as_deref(), *tight, rest);
            }
            BlockKindJson::Table { align, rows } => self.table(align, rows, rest),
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
                self.inlines(cell, rest);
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
            let touches = |i: usize| {
                char_before(&self.pieces, i) == Some('*')
                    || char_after(&self.pieces, i) == Some('*')
            };
            if touches(p.open) || touches(p.close) {
                for i in [p.open, p.close] {
                    if let Some(x) = self.pieces.get_mut(i) {
                        x.s = "_".to_owned();
                    }
                }
            }
        }
    }

    /// The text of pieces `range` and the atoms they hold:
    /// (start, end, kind, piece index), offsets relative to the range.
    fn layout(&self, range: Range<usize>) -> (String, Vec<(usize, usize, AtomKind, usize)>) {
        let mut text = String::new();
        let mut atoms = Vec::new();
        for (i, p) in self
            .pieces
            .iter()
            .enumerate()
            .skip(range.start)
            .take(range.len())
        {
            let start = text.len();
            text.push_str(&p.s);
            let kind = match p.what {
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
            };
            if let Some(kind) = kind {
                atoms.push((start, text.len(), kind, i));
            }
        }
        (text, atoms)
    }

    /// Step 2: escapes text characters of each unit until it parses back to
    /// its atoms.
    fn repair(&mut self, profile: Profile) -> Result<(), Box<Diagnostic>> {
        for unit in self.units.clone() {
            let mut rounds = 0;
            let mut escalated = false;
            loop {
                let (text, want) = self.layout(unit.clone());
                let got = markdown::parse(&text, profile).atoms;
                let k = want
                    .iter()
                    .zip(&got)
                    .position(|(w, g)| (w.0, w.1, w.2) != (g.start, g.end, g.kind))
                    .or_else(|| (want.len() != got.len()).then(|| want.len().min(got.len())));
                let Some(k) = k else { break };
                rounds += 1;
                if rounds > MAX_REPAIRS && !escalated {
                    self.escape_all(unit.clone());
                    escalated = true;
                    rounds = 0;
                    continue;
                }
                let target = self
                    .target(&unit, &want, k)
                    .filter(|_| rounds <= MAX_REPAIRS);
                let Some(t) = target else {
                    return Err(Box::new(model_error(format!(
                        "the content can't be written as Markdown that reads back the same \
                         (near byte {} of a block)",
                        want.get(k).map_or(text.len(), |w| w.0)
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
            } = p.what
        {
            let esc = if c.is_ascii_punctuation() {
                Esc::Backslash
            } else {
                Esc::Entity
            };
            p.what = What::Char { atom, c, esc };
            p.s = Piece::char_text(c, esc);
        }
    }

    fn escape_all(&mut self, unit: Range<usize>) {
        for i in unit {
            if matches!(
                self.pieces.get(i).map(|p| p.what),
                Some(What::Char { c, esc: Esc::None, .. }) if c.is_ascii_punctuation()
            ) {
                self.escape(i);
            }
        }
    }

    fn unescaped_char(&self, i: usize) -> Option<char> {
        match self.pieces.get(i).map(|p| p.what) {
            Some(What::Char {
                c, esc: Esc::None, ..
            }) => Some(c),
            _ => None,
        }
    }

    /// The text character to escape for the first difference, at atom `k`
    /// of the expected list.
    fn target(
        &self,
        unit: &Range<usize>,
        want: &[(usize, usize, AtomKind, usize)],
        k: usize,
    ) -> Option<usize> {
        let at = want.get(k).map(|w| w.3);
        if let Some(i) = at
            && let Some(c) = self.unescaped_char(i)
        {
            if c.is_ascii_punctuation() || c.is_whitespace() {
                return Some(i);
            }
            // `1. x`: escape the `.` rather than the digit.
            let next_punct = (i + 1..unit.end)
                .take(12)
                .take_while(|&j| !self.is_break(j))
                .find(|&j| {
                    self.unescaped_char(j)
                        .is_some_and(|c| c.is_ascii_punctuation())
                });
            return Some(next_punct.unwrap_or(i));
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

    fn is_break(&self, i: usize) -> bool {
        matches!(
            self.pieces.get(i).map(|p| p.what),
            Some(What::Atom {
                kind: AtomKind::SoftBreak,
                ..
            })
        )
    }
}

fn char_before(pieces: &[Piece], i: usize) -> Option<char> {
    pieces
        .get(..i)?
        .iter()
        .rev()
        .find_map(|p| p.s.chars().next_back())
}

fn char_after(pieces: &[Piece], i: usize) -> Option<char> {
    pieces.get(i + 1..)?.iter().find_map(|p| p.s.chars().next())
}

/// An item's elements, outermost first, with the link's destination.
fn marks_of(c: &Common) -> Vec<(Mark, Option<Link>)> {
    c.marks
        .iter()
        .map(|m| {
            let link = (*m == Mark::Link).then(|| c.link.clone()).flatten();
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
    let mut n = 1;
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
    covers: Vec<Covered>,
    block_anchors: Vec<(String, usize)>,
}

fn finish_part(mut w: PartW, name: PartName, profile: Profile) -> Result<Written, Box<Diagnostic>> {
    w.respell_italics();
    w.repair(profile)?;
    let (clean, laid) = w.layout(0..w.pieces.len());
    let mut atoms = vec![(0, 0); w.atoms.len()];
    let mut block_anchors = Vec::new();
    let mut off = 0;
    for p in &w.pieces {
        match p.what {
            What::BlockStart(n) => {
                if let Some(id) = w.block_anchors.get(n) {
                    block_anchors.push((id.clone(), off));
                }
            }
            What::Char { atom, .. } | What::Atom { atom, .. } => {
                if let Some(a) = atoms.get_mut(atom) {
                    *a = (off, off + p.s.len());
                }
            }
            What::Syntax => {}
        }
        off += p.s.len();
    }
    debug_assert_eq!(laid.len(), w.atoms.len());
    Ok(Written {
        name,
        clean,
        atoms,
        covers: w.atoms,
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
    let mut seen: BTreeMap<String, Vec<(PartName, usize)>> = BTreeMap::new();
    for p in parts {
        for (i, c) in p.covers.iter().enumerate() {
            for id in pick(c) {
                seen.entry(id.clone()).or_default().push((p.name, i));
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
        let parts: BTreeSet<PartName> = at.iter().map(|(p, _)| *p).collect();
        if parts.len() > 1 {
            diags.push(err(
                E_CROSS_PART,
                format!("{what} '{id}' covers content in more than one part"),
            ));
            continue;
        }
        let mut idx: Vec<usize> = at.iter().map(|(_, i)| *i).collect();
        idx.sort_unstable();
        idx.dedup();
        let (Some(&first), Some(&last), Some((part, _))) = (idx.first(), idx.last(), at.first())
        else {
            continue;
        };
        if last + 1 - first != idx.len() {
            diags.push(err(
                E_DISCONTIGUOUS,
                format!("{what} '{id}' covers separate ranges (AN15)"),
            ));
            continue;
        }
        out.insert(id, (*part, first, last + 1));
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
/// The source is checked by reading it back.
pub fn serialize(model: &Model) -> Result<String, Vec<Diagnostic>> {
    let src = write(model)?;
    let doc = annotate::analyse(&src);
    if doc.has_errors() {
        return Err(doc.diagnostics);
    }
    let back = entry::from_doc(&doc).content();
    let want = model.content();
    if back != want {
        let blocks = |m: &Model| -> Vec<Option<String>> {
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
        };
        if blocks(&back) != blocks(&want) {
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
    serialize(&entry::from_doc(doc))
}

#[cfg(test)]
mod tests;
