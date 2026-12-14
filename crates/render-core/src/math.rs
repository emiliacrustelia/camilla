//! The `$`/`$$` math tokenizer (spec §1.8, AN8; Pandoc `tex_math_dollars`)
//! and the two-pass mask that plugs it into the Markdown parser (S13,
//! DEC-16).
//!
//! The rules, as the reference checker implements them (`annref.py`
//! `parse_inline` and `scan_inline_math`; phase 06 decisions 1, 2, 8, 9):
//!
//! - `\` followed by ASCII punctuation is an escape: `\$` is a literal
//!   dollar.
//! - `$$` opens display math, which ends at the next `$$` in the same inline
//!   container. Its content must not be empty, but whitespace counts as
//!   content, so `$$ $$` is math (decision 8). A `$$` that doesn't open makes
//!   both dollars literal.
//! - A single `$` opens inline math only if the next character is neither
//!   whitespace nor `$`. It closes at the first later `$` that has a
//!   non-whitespace character before it, no digit after it (inside the
//!   container), and an even run of backslashes before it. "Whitespace" and
//!   "digit" are Python's `str.isspace()` and `str.isdigit()` (decision 2),
//!   so `$y$²` is not math and NBSP is whitespace.
//! - Math can't start inside a code span, raw HTML, an autolink, an image
//!   or a link destination; link text is its own container (decision 9).
//!   Code blocks and HTML blocks are not inline containers at all.
//! - The construct that starts first wins: a formula that starts before a
//!   code span swallows it.
//!
//! **Linear time (S13, 04 M9).** A direct port of `scan_inline_math` is
//! O(n²) on `$a $a $a …` (1.7 s on 60 KB in S13). Here every candidate
//! closing `$` and every `$$` is found once, up front; each opener then
//! finds its closer by binary search.
//!
//! **Mask (decision 1).** Pass 2 parses a copy of the text in which only a
//! formula's *interior* is masked (each byte becomes `x`), keeping line
//! breaks and the container prefix (spaces, tabs, `>`) of continuation
//! lines. The `$` delimiters stay, so emphasis flanking sees them as
//! punctuation: in `a*$x$*b` the `*`s stay literal, as in the checker.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::unicode::{is_py_digit, is_py_space};

/// One formula: its byte range, delimiters included, and whether it is
/// display math (`$$…$$`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Formula {
    /// The first `$`.
    pub start: usize,
    /// One past the last `$`.
    pub end: usize,
    /// `$$…$$` rather than `$…$`.
    pub display: bool,
}

impl Formula {
    /// The interior: the TeX source between the delimiters.
    pub fn interior(&self) -> Range<usize> {
        let d = if self.display { 2 } else { 1 };
        (self.start + d)..self.end.saturating_sub(d).max(self.start + d)
    }
}

/// What the tokenizer needs from pass 1 (the Markdown parse with math off).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shape {
    /// Inline containers: paragraphs, headings, table cells and the text of
    /// tight list items.
    pub leaves: Vec<Range<usize>>,
    /// Constructs a formula can't start inside: code spans, raw HTML,
    /// autolinks, images.
    pub skips: Vec<Range<usize>>,
    /// Links: the whole construct and its text, which is a container of its
    /// own.
    pub links: Vec<(Range<usize>, Range<usize>)>,
}

/// Precomputed `$` positions, so each scan is a binary search (S13).
struct Dollars {
    /// Positions of `$` that close an inline formula in the whole text:
    /// an even backslash run before, non-whitespace before, no digit after.
    closers: Vec<usize>,
    /// Positions of `$` that would close but for a digit right after them.
    /// They close when the digit lies outside the container.
    digit_after: Vec<usize>,
    /// Positions `p` with `$$` at `p` (overlapping: `$$$` gives two).
    doubles: Vec<usize>,
}

fn char_before(s: &str, i: usize) -> Option<char> {
    s.get(..i).and_then(|t| t.chars().next_back())
}

fn char_at(s: &str, i: usize) -> Option<char> {
    s.get(i..).and_then(|t| t.chars().next())
}

impl Dollars {
    fn new(s: &str) -> Dollars {
        let b = s.as_bytes();
        let mut closers = Vec::new();
        let mut digit_after = Vec::new();
        let mut doubles = Vec::new();
        let mut run = 0usize; // backslashes immediately before the current byte
        for (i, &c) in b.iter().enumerate() {
            if c == b'$' {
                if b.get(i + 1) == Some(&b'$') {
                    doubles.push(i);
                }
                let before_ok = char_before(s, i).is_some_and(|ch| !is_py_space(ch));
                if run.is_multiple_of(2) && before_ok {
                    if char_at(s, i + 1).is_some_and(is_py_digit) {
                        digit_after.push(i);
                    } else {
                        closers.push(i);
                    }
                }
            }
            run = if c == b'\\' { run + 1 } else { 0 };
        }
        Dollars {
            closers,
            digit_after,
            doubles,
        }
    }

    fn first_at_or_after(list: &[usize], k: usize) -> Option<usize> {
        list.get(list.partition_point(|&p| p < k)).copied()
    }

    /// Inline `$…$` opened at `i` in the container ending at `hi`.
    fn scan_inline(&self, s: &str, i: usize, hi: usize) -> Option<usize> {
        let next = char_at(s, i + 1).filter(|_| i + 1 < hi)?;
        if is_py_space(next) || next == '$' {
            return None;
        }
        // The first closer in (i, hi): a global closer whose digit check
        // looked inside the container, or a `$` at hi - 1 whose only fault
        // is a digit outside it.
        let global = Self::first_at_or_after(&self.closers, i + 1).filter(|&j| j < hi);
        let last = hi.checked_sub(1).filter(|&l| l > i + 1);
        let local_last = last.filter(|&l| self.digit_after.binary_search(&l).is_ok());
        let j = match (global, local_last) {
            (Some(g), Some(l)) => g.min(l),
            (Some(g), None) => g,
            (None, Some(l)) => l,
            (None, None) => return None,
        };
        Some(j + 1)
    }

    /// Display `$$…$$` opened at `i`: the end, or `None` if it doesn't open.
    fn scan_display(&self, i: usize, hi: usize) -> Option<usize> {
        let j = Self::first_at_or_after(&self.doubles, i + 2)?;
        (j + 2 <= hi && j > i + 2).then_some(j + 2)
    }
}

/// Finds every formula in the containers of `shape` (spec §1.8). The result
/// is sorted and non-overlapping.
pub fn tokenize(s: &str, shape: &Shape) -> Vec<Formula> {
    let dollars = Dollars::new(s);
    let skips: BTreeMap<usize, usize> = shape.skips.iter().map(|r| (r.start, r.end)).collect();
    let links: BTreeMap<usize, (usize, Range<usize>)> = shape
        .links
        .iter()
        .map(|(whole, text)| (whole.start, (whole.end, text.clone())))
        .collect();
    let mut out = Vec::new();
    let mut work: Vec<Range<usize>> = shape.leaves.iter().rev().cloned().collect();
    while let Some(container) = work.pop() {
        let hi = container.end.min(s.len());
        let mut i = container.start;
        while i < hi {
            let Some(&c) = s.as_bytes().get(i) else { break };
            if matches!(c, b'`' | b'<' | b'!' | b'[') {
                if let Some(&end) = skips.get(&i) {
                    i = end.clamp(i + 1, hi.max(i + 1));
                    continue;
                }
                if let Some((end, text)) = links.get(&i) {
                    if text.start >= i && text.end <= *end {
                        work.push(text.clone());
                    }
                    i = (*end).clamp(i + 1, hi.max(i + 1));
                    continue;
                }
            }
            match c {
                b'\\'
                    if s.as_bytes()
                        .get(i + 1)
                        .is_some_and(u8::is_ascii_punctuation)
                        && i + 1 < hi =>
                {
                    i += 2;
                }
                b'$' if s.as_bytes().get(i + 1) == Some(&b'$') && i + 1 < hi => {
                    match dollars.scan_display(i, hi) {
                        Some(end) => {
                            out.push(Formula {
                                start: i,
                                end,
                                display: true,
                            });
                            i = end;
                        }
                        None => i += 2,
                    }
                }
                b'$' => match dollars.scan_inline(s, i, hi) {
                    Some(end) => {
                        out.push(Formula {
                            start: i,
                            end,
                            display: false,
                        });
                        i = end;
                    }
                    None => i += 1,
                },
                _ => i += char_at(s, i).map_or(1, char::len_utf8),
            }
        }
    }
    out.sort();
    // Containers are disjoint, so formulas are too; drop any overlap anyway
    // so the atom invariants hold whatever pass 1 reported.
    let mut kept: Vec<Formula> = Vec::with_capacity(out.len());
    for f in out {
        if kept.last().is_none_or(|p| p.end <= f.start) {
            kept.push(f);
        }
    }
    kept
}

/// The pass-2 input: a copy of `s` with each formula's interior masked
/// (decision 1). Every masked byte becomes `x`; line breaks and, after a
/// line break, the container prefix (spaces, tabs, `>`) stay. Backticks
/// stay too, with a backslash right before one: a backtick in a fence's
/// info string keeps the line from opening a code block, and pass 1 found
/// the formula with its backticks pairing with none, so they pair with none
/// in pass 2 either. The copy has the same length as `s`, so offsets carry
/// over unchanged.
pub fn mask(s: &str, formulas: &[Formula]) -> String {
    let mut out = String::with_capacity(s.len());
    let mut f = formulas.iter().peekable();
    let mut at_line_start = false;
    for (i, ch) in s.char_indices() {
        while f.peek().is_some_and(|x| x.end <= i) {
            f.next();
        }
        let inside = f.peek().is_some_and(|x| x.interior().contains(&i));
        if !inside {
            at_line_start = false;
            out.push(ch);
            continue;
        }
        if ch == '\n' || ch == '\r' {
            at_line_start = true;
            out.push(ch);
        } else if at_line_start && matches!(ch, ' ' | '\t' | '>') {
            out.push(ch);
        } else if ch == '`' || (ch == '\\' && s.get(i + 1..).is_some_and(|r| r.starts_with('`'))) {
            at_line_start = false;
            out.push(ch);
        } else {
            at_line_start = false;
            for _ in 0..ch.len_utf8() {
                out.push('x');
            }
        }
    }
    out
}

// --------------------------------------------------------------------------
// Formula budget (DEC-17, S11; limits approved by the user 2026-12-13)
// --------------------------------------------------------------------------

/// The code for a formula over budget (DEC-17, 01 §3.1 KaTeX row).
pub const E_MATH_BUDGET: &str = "E-MATH-BUDGET";

/// The longest TeX source a formula may have, in bytes. S11: a 40 kB formula
/// takes 0.7–2.9 s to render.
pub const MAX_FORMULA_BYTES: usize = 8 * 1024;

/// The deepest a formula may nest. S11: Chromium 160 crashes at 124 nested
/// `\frac`, `\sqrt` or `^{}`.
pub const MAX_FORMULA_DEPTH: usize = 64;

/// Why a formula is over budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverBudget {
    /// Its TeX source has this many bytes (more than [`MAX_FORMULA_BYTES`]).
    TooLong(usize),
    /// It nests this deep (more than [`MAX_FORMULA_DEPTH`]).
    TooDeep(usize),
}

impl OverBudget {
    /// The diagnostic message.
    pub fn message(self) -> String {
        match self {
            OverBudget::TooLong(n) => {
                format!("formula is {n} bytes of TeX; the limit is {MAX_FORMULA_BYTES} (DEC-17)")
            }
            OverBudget::TooDeep(d) => {
                format!("formula nests {d} levels deep; the limit is {MAX_FORMULA_DEPTH} (DEC-17)")
            }
        }
    }
}

/// How deep a formula's TeX source nests: `{…}` groups, `\left…\right` and
/// `\begin…\end` pairs. A control symbol (`\{`, `\}`, `\\`) and a `%`
/// comment to the end of its line don't count. Unbalanced closers are
/// ignored. Linear time.
pub fn tex_depth(tex: &str) -> usize {
    let b = tex.as_bytes();
    let (mut depth, mut max) = (0usize, 0usize);
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        match c {
            b'\\' => {
                let start = i + 1;
                let mut j = start;
                while b.get(j).is_some_and(u8::is_ascii_alphabetic) {
                    j += 1;
                }
                if j == start {
                    // A control symbol: skip the next byte. A UTF-8
                    // continuation byte left behind never matches below.
                    i += 2;
                    continue;
                }
                match tex.get(start..j) {
                    Some("left" | "begin") => {
                        depth += 1;
                        max = max.max(depth);
                    }
                    Some("right" | "end") => depth = depth.saturating_sub(1),
                    _ => {}
                }
                i = j;
                continue;
            }
            b'%' => {
                while b.get(i).is_some_and(|&c| c != b'\n') {
                    i += 1;
                }
                continue;
            }
            b'{' => {
                depth += 1;
                max = max.max(depth);
            }
            b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    max
}

/// Checks a formula's TeX source (without its delimiters) against the
/// budget: length first, then depth.
pub fn check_budget(tex: &str) -> Option<OverBudget> {
    if tex.len() > MAX_FORMULA_BYTES {
        return Some(OverBudget::TooLong(tex.len()));
    }
    let depth = tex_depth(tex);
    (depth > MAX_FORMULA_DEPTH).then_some(OverBudget::TooDeep(depth))
}

#[cfg(test)]
mod tests {

    #[test]
    fn dec17_tex_depth() {
        assert_eq!(tex_depth("x"), 0);
        assert_eq!(tex_depth(r"\frac{a}{b}"), 1);
        assert_eq!(tex_depth(r"\frac{\frac{a}{b}}{c}"), 2);
        assert_eq!(tex_depth(r"\{ \} \\ \%"), 0);
        assert_eq!(tex_depth(r"\left( \left[ x \right] \right)"), 2);
        assert_eq!(tex_depth(r"\begin{matrix} a \end{matrix}"), 2);
        assert_eq!(tex_depth("a % {{{{\n b"), 0);
        assert_eq!(tex_depth("}}}{"), 1);
        assert_eq!(tex_depth("\\é{"), 1);
        assert_eq!(tex_depth("x^{y^{z}}"), 2);
    }

    #[test]
    fn dec17_budget_limits() {
        let nest = |d: usize| format!("{}x{}", r"\frac{".repeat(d), "}{y}".repeat(d));
        assert_eq!(check_budget(&nest(MAX_FORMULA_DEPTH)), None);
        assert_eq!(
            check_budget(&nest(MAX_FORMULA_DEPTH + 1)),
            Some(OverBudget::TooDeep(MAX_FORMULA_DEPTH + 1))
        );
        assert_eq!(check_budget(&"x".repeat(MAX_FORMULA_BYTES)), None);
        assert_eq!(
            check_budget(&"x".repeat(MAX_FORMULA_BYTES + 1)),
            Some(OverBudget::TooLong(MAX_FORMULA_BYTES + 1))
        );
    }
    use super::*;

    fn leaf(s: &str) -> Shape {
        Shape {
            leaves: std::iter::once(0..s.len()).collect(),
            ..Shape::default()
        }
    }

    fn spans(s: &str) -> Vec<(&str, bool)> {
        tokenize(s, &leaf(s))
            .into_iter()
            .map(|f| (s.get(f.start..f.end).unwrap_or("?"), f.display))
            .collect()
    }

    #[test]
    fn an8_section_1_8_rules() {
        assert_eq!(spans("See $x$ and $y$."), [("$x$", false), ("$y$", false)]);
        assert_eq!(spans("$20 and $30"), []);
        assert_eq!(spans("Costs $30."), []);
        assert_eq!(spans("$ x$"), []);
        assert_eq!(spans("$x $"), []);
        assert_eq!(spans("$x$1"), []);
        assert_eq!(spans("\\$x$"), []);
        assert_eq!(spans("$a\\$b$"), [("$a\\$b$", false)]);
        assert_eq!(spans("$a\\\\$b"), [("$a\\\\$", false)]);
        assert_eq!(spans("$$x$$"), [("$$x$$", true)]);
        assert_eq!(spans("$$$$"), []);
        assert_eq!(spans("$$a$b$$"), [("$$a$b$$", true)]);
        assert_eq!(spans("price $5 and $x$"), [("$5 and $x$", false)]);
        assert_eq!(spans("$x$$y$"), [("$x$", false), ("$y$", false)]);
        assert_eq!(spans("$x$y$"), [("$x$", false)]);
    }

    #[test]
    fn decision8_whitespace_display_is_math() {
        assert_eq!(spans("$$ $$"), [("$$ $$", true)]);
    }

    #[test]
    fn decision2_unicode_digit_and_space() {
        assert_eq!(spans("$y$\u{b2}"), []);
        assert_eq!(spans("$\u{a0}y$"), []);
        assert_eq!(spans("$y\u{a0}$"), []);
        assert_eq!(spans("$y$\u{a0}"), [("$y$", false)]);
    }

    #[test]
    fn an8_digit_after_outside_the_container_closes() {
        let s = "$x$1";
        let shape = Shape {
            leaves: std::iter::once(0..3).collect(),
            ..Shape::default()
        };
        assert_eq!(
            tokenize(s, &shape),
            [Formula {
                start: 0,
                end: 3,
                display: false
            }]
        );
    }

    #[test]
    fn decision9_skips_and_link_text() {
        // `$x` in a code span can't open; link text is its own container.
        let s = "`$x` $y$ [a $b$](u$) c$";
        let shape = Shape {
            leaves: std::iter::once(0..s.len()).collect(),
            skips: std::iter::once(0..4).collect(),
            links: Vec::from([(9..20, 10..15)]),
        };
        let got: Vec<&str> = tokenize(s, &shape)
            .into_iter()
            .map(|f| s.get(f.start..f.end).unwrap_or("?"))
            .collect();
        assert_eq!(got, ["$y$", "$b$"]);
    }

    #[test]
    fn decision1_mask_keeps_delimiters_and_line_prefixes() {
        let s = "a*$x*y$*b > $$p\n> q$$";
        let f = tokenize(s, &leaf(s));
        assert_eq!(mask(s, &f), "a*$xxx$*b > $$x\n> x$$");
    }
}
