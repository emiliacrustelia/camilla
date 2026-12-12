//! Spec §1.8 dollar-math tokenizer (Pandoc `tex_math_dollars`), and the two-pass
//! "mask" plug-in that lets either parser use it. S13 spike code.
//!
//! Plug-in: pass 1 parses the clean text with the parser's own math OFF and returns
//! a `Shape` (leaf blocks, code spans, HTML, images, links). The tokenizer scans each
//! leaf left to right, mirroring annref.parse_inline's precedence: a construct that
//! starts first wins. Pass 2 parses a copy of the clean text in which every formula
//! byte except '\n' (and container prefixes) is replaced by 'x', so Markdown never
//! sees `*`, `_`, `` ` ``, `[` inside a formula. Same length, so offsets are unchanged;
//! pass-2 atoms inside a formula are dropped and the formula atom is added.

use crate::atoms::{Atom, Kind, Shape};
use std::collections::BTreeMap;
use std::ops::Range;

/// One formula: byte range, delimiters included, and display flag.
pub type Formula = (Range<usize>, bool);

/// Linear-time support for the §1.8 scans (a naive scan is O(n^2) on `$a $a $a …`,
/// see the quadratic corpus). Built once per part over the whole clean text.
pub struct Index {
    /// next_close[k]: first j >= k where `$` at j closes an inline formula
    /// (not escaped, non-space before, no digit after); usize::MAX if none.
    next_close: Vec<usize>,
    /// next_dd[k]: first j >= k with `$$` at j; usize::MAX if none.
    next_dd: Vec<usize>,
    runs: Vec<usize>,
    skip: BTreeMap<usize, usize>,
    links: BTreeMap<usize, (usize, Range<usize>)>,
}

fn closes(s: &str, j: usize, hi: usize, run: usize) -> bool {
    let b = s.as_bytes();
    if b[j] != b'$' || j == 0 {
        return false;
    }
    // Escaped if preceded by an odd run of backslashes (the opener is never in the run).
    let before = s[..j].chars().next_back();
    let after = if j + 1 < hi { s[j + 1..].chars().next() } else { None };
    run % 2 == 0 && before.is_some_and(|c| !c.is_whitespace()) && !after.is_some_and(|a| a.is_ascii_digit())
}

impl Index {
    pub fn new(s: &str, shape: &Shape) -> Index {
        let n = s.len();
        let b = s.as_bytes();
        let (mut next_close, mut next_dd) = (vec![usize::MAX; n + 1], vec![usize::MAX; n + 1]);
        // runs[k]: number of backslashes immediately before k (O(n) overall).
        let mut runs = vec![0usize; n + 1];
        for k in 1..=n {
            runs[k] = if b[k - 1] == b'\\' { runs[k - 1] + 1 } else { 0 };
        }
        for k in (0..n).rev() {
            next_close[k] = if closes(s, k, n, runs[k]) { k } else { next_close[k + 1] };
            next_dd[k] = if k + 1 < n && b[k] == b'$' && b[k + 1] == b'$' { k } else { next_dd[k + 1] };
        }
        Index {
            next_close,
            next_dd,
            runs,
            skip: shape.skip.iter().map(|r| (r.start, r.end)).collect(),
            links: shape.links.iter().map(|(w, t)| (w.start, (w.end, t.clone()))).collect(),
        }
    }
}

/// Inline `$…$` per §1.8: opener not followed by whitespace; close at the next `$`
/// with a non-space before it and no digit after it; backslash escapes skipped.
fn scan_inline(s: &str, ix: &Index, i: usize, hi: usize) -> Option<usize> {
    let next = s[i + 1..hi].chars().next()?;
    if next.is_whitespace() || next == '$' {
        return None;
    }
    let j = ix.next_close[i + 1];
    if j < hi.saturating_sub(1) {
        return Some(j + 1);
    }
    // Last byte of the container: the digit rule looks inside the container only.
    let last = hi - 1;
    (last > i && closes(s, last, hi, ix.runs[last])).then_some(hi)
}

/// Tokenize `s[lo..hi]` (one inline container) into formulas.
fn scan(s: &str, ix: &Index, lo: usize, hi: usize, out: &mut Vec<Formula>) {
    let b = s.as_bytes();
    let mut i = lo;
    while i < hi {
        if let Some(&e) = ix.skip.get(&i).filter(|&&e| e <= hi) {
            i = e;
            continue;
        }
        if let Some((e, text)) = ix.links.get(&i).filter(|(e, _)| *e <= hi) {
            scan(s, ix, text.start, text.end, out);
            i = *e;
            continue;
        }
        match b[i] {
            b'\\' if i + 1 < hi && b[i + 1].is_ascii_punctuation() => i += 2,
            b'$' if i + 1 < hi && b[i + 1] == b'$' => {
                // Display: ends at the next `$$` in the same leaf; content non-empty.
                let j = ix.next_dd[i + 2];
                if j != usize::MAX && j + 2 <= hi && j > i + 2 {
                    out.push((i..j + 2, true));
                    i = j + 2;
                } else {
                    i += 2;
                }
            }
            b'$' => match scan_inline(s, ix, i, hi) {
                Some(e) => {
                    out.push((i..e, false));
                    i = e;
                }
                None => i += 1,
            },
            _ => i += s[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
}

pub fn tokenize(s: &str, shape: &Shape) -> Vec<Formula> {
    let mut out = Vec::new();
    let ix = Index::new(s, shape);
    for leaf in &shape.leaves {
        scan(s, &ix, leaf.start, leaf.end.min(s.len()), &mut out);
    }
    out.sort_by_key(|(r, _)| r.start);
    out
}

/// Pass-2 input: formula bytes replaced by 'x', newlines and the indentation /
/// container prefix of continuation lines kept.
pub fn mask(s: &str, formulas: &[Formula]) -> String {
    let mut b = s.as_bytes().to_vec();
    for (r, _) in formulas {
        let mut line_start = false;
        for k in r.clone() {
            if b[k] == b'\n' {
                line_start = true;
                continue;
            }
            if line_start && (b[k] == b' ' || b[k] == b'\t' || b[k] == b'>') {
                continue;
            }
            line_start = false;
            b[k] = b'x';
        }
    }
    // Only ASCII bytes were written over whole UTF-8 sequences (formulas start and
    // end on char boundaries), so the result is valid UTF-8.
    String::from_utf8(b).unwrap_or_default()
}

/// Merge pass-2 atoms with the formulas.
pub fn merge(mut atoms: Vec<Atom>, formulas: &[Formula]) -> Vec<Atom> {
    // Formulas are sorted and disjoint: one sweep drops pass-2 atoms inside them.
    atoms.sort();
    let mut f = 0;
    atoms.retain(|a| {
        while f < formulas.len() && formulas[f].0.end <= a.start {
            f += 1;
        }
        !(f < formulas.len() && a.start >= formulas[f].0.start && a.end <= formulas[f].0.end)
    });
    for (r, d) in formulas {
        atoms.push(Atom { start: r.start, end: r.end, kind: if *d { Kind::MathD } else { Kind::Math } });
    }
    atoms.sort();
    atoms
}
