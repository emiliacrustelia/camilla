//! Layer 1, the envelope (spec §1.3, §1.6, §1.10 layer 1; A7, D3; DEC-20 D7).
//!
//! An entry file is optional TOML front matter between two lines `+++`, then
//! the parts `::: title`, `::: subtitle`, `::: body`, `::: notes`,
//! `::: references` and `::: excerpts`, in that order, each closed by a line
//! that is exactly `:::`. This module follows the reference checker's
//! `parse_envelope` (`annref.py`) exactly:
//!
//! - one leading BOM is dropped and CRLF becomes LF;
//! - between parts, any line that is empty or whitespace only (Python's
//!   `str.strip()`, phase 06 decision 6) is blank and ignored;
//! - a content line that starts with one or more `\` followed by `:::` loses
//!   its first `\` (the L1 escape, spec §1.6);
//! - the first structural problem is one `E-ENV` and parsing stops, except
//!   that a missing title and a missing body are both reported;
//! - the front matter is kept as written (DEC-20 D7) and parsed with
//!   [`Header::parse`]: invalid TOML is `E-ENV`, a wrongly typed well-known
//!   field `E-HEADER-TYPE` (spec §7.6).
//!
//! An empty or whitespace-only subtitle is the same as no subtitle (spec
//! §1.3), so it is left out of [`Envelope::parts`].
//!
//! **Diagnostic ranges** (DEC-20 D2) are byte ranges in the file exactly as
//! stored, before CRLF normalisation and unescaping: relative to the part's
//! first content byte when `part` is set, and to the start of the file when
//! no part applies (a structural error, a missing part, invalid TOML). Each
//! [`Part`] keeps the map from its clean text back to the stored bytes.

use model::header::E_ENV;
use model::{ByteRange, Diagnostic, Header, Origin};

use crate::diag::byte_range;
use crate::unicode::is_py_blank;

/// The name of a part, in the fixed order of spec §1.3 and §7.4–§7.5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartName {
    /// `::: title` (required).
    Title,
    /// `::: subtitle`.
    Subtitle,
    /// `::: body` (required).
    Body,
    /// `::: notes`.
    Notes,
    /// `::: references` (TOML, draft 3).
    References,
    /// `::: excerpts` (TOML, draft 3).
    Excerpts,
}

impl PartName {
    /// Every part, in file order.
    pub const ALL: [PartName; 6] = [
        PartName::Title,
        PartName::Subtitle,
        PartName::Body,
        PartName::Notes,
        PartName::References,
        PartName::Excerpts,
    ];

    /// The name as written after `::: `.
    pub fn as_str(self) -> &'static str {
        match self {
            PartName::Title => "title",
            PartName::Subtitle => "subtitle",
            PartName::Body => "body",
            PartName::Notes => "notes",
            PartName::References => "references",
            PartName::Excerpts => "excerpts",
        }
    }

    fn from_fence(line: &str) -> Option<PartName> {
        let name = line.strip_prefix("::: ")?;
        PartName::ALL.into_iter().find(|p| p.as_str() == name)
    }
}

/// A point where the map from a part's clean text to the stored file
/// shifts: from `clean` up to the next shift, a clean offset `c` is at
/// stored offset `stored + (c - clean)`. A part's first content line starts
/// a shift, and so does a line after a CRLF terminator or one whose L1
/// unescape dropped a byte. An LF part without escapes keeps one shift, not
/// one entry per line (04 M9, DEC-24).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shift {
    /// Offset in the part's clean text.
    clean: usize,
    /// The stored offset it maps to.
    stored: usize,
}

/// A part's text after L1 (spec §1.10: the concatenation of its unescaped
/// content lines, each ending in `\n`), with the map back to the stored file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Which part.
    pub name: PartName,
    /// The clean (L1) text: LF line endings, escapes undone.
    pub text: String,
    /// Stored offset of the part's first content byte (the line after the
    /// fence).
    stored_start: usize,
    /// The map's shifts, in clean order; empty for a part without lines.
    shifts: Vec<Shift>,
    /// Clean offset of the last content line's `\n`.
    clean_end: usize,
    /// Stored offset after the last content line's terminator, where every
    /// clean offset past that `\n` maps.
    stored_end: usize,
}

impl Part {
    /// Stored offset (from the start of the file) of the part's first
    /// content byte.
    pub fn stored_start(&self) -> usize {
        self.stored_start
    }

    /// Maps an offset in [`Part::text`] to an offset in the stored file
    /// (from the start of the file). Offsets past the end clamp to the end.
    pub fn stored_offset(&self, clean: usize) -> usize {
        if clean > self.clean_end && !self.shifts.is_empty() {
            return self.stored_end;
        }
        let i = self.shifts.partition_point(|s| s.clean <= clean);
        let Some(shift) = i.checked_sub(1).and_then(|k| self.shifts.get(k)) else {
            return self.stored_start;
        };
        shift.stored + (clean - shift.clean)
    }

    /// Maps a range in [`Part::text`] to a [`ByteRange`] relative to the
    /// part's first stored content byte (DEC-20 D2). `None` only for a part
    /// over 4 GiB.
    pub fn stored_range(&self, start: usize, end: usize) -> Option<ByteRange> {
        let s = self.stored_offset(start).saturating_sub(self.stored_start);
        let e = self
            .stored_offset(end.max(start))
            .saturating_sub(self.stored_start);
        byte_range(s, e)
    }
}

/// The parsed envelope of one entry file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Envelope {
    /// The front matter as written between the `+++` lines (LF line endings,
    /// each line ending in `\n`), if there is a front matter block.
    pub front_matter: Option<String>,
    /// The parsed header, when the envelope and the TOML are valid.
    pub header: Option<Header>,
    /// The parts in file order. An empty subtitle is left out.
    pub parts: Vec<Part>,
    /// `E-ENV` and `E-HEADER-TYPE` diagnostics, origin `render-core`.
    pub diagnostics: Vec<Diagnostic>,
}

impl Envelope {
    /// The part with this name, if present.
    pub fn part(&self, name: PartName) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    /// Whether an error stopped the envelope or the header (the entry can't
    /// be trusted: the publish view fails closed on it, 04 M12(a)).
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }
}

/// A line of the stored file.
struct Line<'a> {
    /// The line after CRLF normalisation, without its terminator.
    text: &'a str,
    /// Stored offset of the line's first byte.
    start: usize,
    /// Stored offset of the end of `text`.
    end: usize,
    /// Stored offset after the terminator.
    after: usize,
}

fn split_lines(src: &str, base: usize) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let mut pos = base;
    let rest = src.get(base..).unwrap_or_default();
    let mut pieces = rest.split('\n').peekable();
    while let Some(piece) = pieces.next() {
        let last = pieces.peek().is_none();
        if last && piece.is_empty() {
            break; // a final "\n" makes no extra line (annref pops it)
        }
        // CRLF -> LF: a '\r' just before a '\n' belongs to the terminator.
        let text = if last {
            piece
        } else {
            piece.strip_suffix('\r').unwrap_or(piece)
        };
        let after = if last {
            pos + piece.len()
        } else {
            pos + piece.len() + 1
        };
        lines.push(Line {
            text,
            start: pos,
            end: pos + text.len(),
            after,
        });
        pos = after;
    }
    lines
}

fn env_error(message: String, start: usize, end: usize) -> Diagnostic {
    let mut d = Diagnostic::error(E_ENV, message).with_origin(Origin::RenderCore);
    d.range = byte_range(start, end);
    d
}

#[cfg(test)]
thread_local! {
    /// How many envelopes this thread has read: the site index reads each
    /// entry's once (04 M9, DEC-24). Test builds only.
    pub(crate) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Parses an entry file's envelope (spec §1.3, §1.10 layer 1).
pub fn parse(src: &str) -> Envelope {
    #[cfg(test)]
    READS.with(|n| n.set(n.get() + 1));
    let mut env = Envelope::default();
    let base = if src.starts_with('\u{feff}') { 3 } else { 0 };
    let lines = split_lines(src, base);
    let mut i = 0;
    let mut front_range: Option<(usize, usize)> = None;
    let mut front_end = base;

    if lines.first().is_some_and(|l| l.text == "+++") {
        let close = lines
            .iter()
            .skip(1)
            .position(|l| l.text == "+++")
            .map(|k| k + 1);
        let Some(j) = close else {
            let (s, e) = lines.first().map_or((base, base), |l| (l.start, l.end));
            env.diagnostics
                .push(env_error("front matter is not closed".to_owned(), s, e));
            return env;
        };
        let body = lines.get(1..j).unwrap_or_default();
        let mut front = String::new();
        for l in body {
            front.push_str(l.text);
            front.push('\n');
        }
        let fm_start = lines.get(1).map_or(base, |l| l.start);
        let fm_end = lines.get(j).map_or(fm_start, |l| l.start);
        front_range = Some((fm_start, fm_end.max(fm_start)));
        front_end = lines.get(j).map_or(fm_end, |l| l.after);
        env.front_matter = Some(front);
        i = j + 1;
    }

    // Stored offset after each part's closing line, by part rank (for the
    // position of a missing part's diagnostic).
    let mut part_ends: Vec<(PartName, usize)> = Vec::new();
    let mut last: Option<PartName> = None;
    while let Some(line) = lines.get(i) {
        if is_py_blank(line.text) {
            i += 1;
            continue;
        }
        let Some(name) = PartName::from_fence(line.text) else {
            env.diagnostics.push(env_error(
                format!("line {}: expected a part fence, got {:?}", i + 1, line.text),
                line.start,
                line.end,
            ));
            return env;
        };
        if last.is_some_and(|l| name <= l) {
            env.diagnostics.push(env_error(
                format!(
                    "line {}: part '{}' duplicated or out of order",
                    i + 1,
                    name.as_str()
                ),
                line.start,
                line.end,
            ));
            return env;
        }
        last = Some(name);
        let fence = line;
        let mut part = Part {
            name,
            text: String::new(),
            stored_start: fence.after,
            shifts: Vec::new(),
            clean_end: 0,
            stored_end: 0,
        };
        let mut j = i + 1;
        let mut closed = false;
        while let Some(l) = lines.get(j) {
            if l.text == ":::" {
                closed = true;
                break;
            }
            if PartName::from_fence(l.text).is_some() {
                env.diagnostics.push(env_error(
                    format!(
                        "line {}: part '{}' not closed before the next fence",
                        j + 1,
                        name.as_str()
                    ),
                    l.start,
                    l.end,
                ));
                return env;
            }
            // L1 unescape: '\'+ ':::' at the line start loses its first '\'.
            let unescape =
                l.text.trim_start_matches('\\').starts_with(":::") && l.text.starts_with('\\');
            let dropped = usize::from(unescape);
            let content = l.text.get(dropped..).unwrap_or_default();
            let clean = part.text.len();
            let stored = l.start + dropped;
            // The last shift reaches this line unless a CRLF or an unescape
            // moved it.
            let reaches = part
                .shifts
                .last()
                .is_some_and(|s| s.stored + (clean - s.clean) == stored);
            if !reaches {
                part.shifts.push(Shift { clean, stored });
            }
            part.clean_end = clean + content.len();
            part.stored_end = l.after;
            part.text.push_str(content);
            part.text.push('\n');
            j += 1;
        }
        if !closed {
            env.diagnostics.push(env_error(
                format!("part '{}' is not closed", name.as_str()),
                fence.start,
                fence.end,
            ));
            return env;
        }
        // Spare capacity is released: the body's text and shifts stay in
        // memory while the body is parsed (04 M9, DEC-24).
        part.text.shrink_to_fit();
        part.shifts.shrink_to_fit();
        let close_after = lines.get(j).map_or(fence.after, |l| l.after);
        part_ends.push((name, close_after));
        let empty_subtitle = name == PartName::Subtitle && is_py_blank(&part.text);
        if !empty_subtitle {
            env.parts.push(part);
        }
        i = j + 1;
    }

    for required in [PartName::Title, PartName::Body] {
        if part_ends.iter().any(|(n, _)| *n == required) {
            continue;
        }
        let at = part_ends
            .iter()
            .filter(|(n, _)| *n < required)
            .map(|(_, e)| *e)
            .max()
            .unwrap_or(front_end);
        env.diagnostics.push(env_error(
            format!("required part '{}' is missing", required.as_str()),
            at,
            at,
        ));
    }
    if env.has_errors() {
        return env;
    }

    match Header::parse(env.front_matter.as_deref().unwrap_or_default()) {
        Ok((header, diags)) => {
            env.diagnostics
                .extend(diags.into_iter().map(|d| d.with_origin(Origin::RenderCore)));
            env.header = Some(header);
        }
        Err(d) => {
            let (s, e) = front_range.unwrap_or((base, base));
            let mut d = d.with_origin(Origin::RenderCore);
            d.range = byte_range(s, e);
            env.diagnostics.push(d);
        }
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(env: &Envelope) -> Vec<&str> {
        env.diagnostics.iter().map(|d| d.code.as_str()).collect()
    }

    #[test]
    fn spec_1_3_minimal_entry() {
        let env = parse("::: title\nT\n:::\n::: body\nB\n:::\n");
        assert!(env.diagnostics.is_empty(), "{:?}", env.diagnostics);
        assert_eq!(env.front_matter, None);
        assert_eq!(
            env.part(PartName::Title).map(|p| p.text.as_str()),
            Some("T\n")
        );
        assert_eq!(
            env.part(PartName::Body).map(|p| p.text.as_str()),
            Some("B\n")
        );
        assert!(env.header.is_some());
    }

    /// 04 M9 (DEC-24): a part's text and shifts hold no spare capacity
    /// once parsed. The body's stay in memory while it is parsed, so the
    /// slack a doubling vector leaves would count against the module's
    /// memory.
    #[test]
    fn m9_parts_keep_no_spare_capacity() {
        let body = "a\n\n".repeat(1000) + "\\:::\r\n";
        let env = parse(&format!("::: title\nT\n:::\n::: body\n{body}:::\n"));
        assert!(env.diagnostics.is_empty(), "{:?}", env.diagnostics);
        assert_eq!(env.parts.len(), 2);
        for p in &env.parts {
            assert_eq!(p.text.capacity(), p.text.len(), "{:?}", p.name);
            assert_eq!(p.shifts.capacity(), p.shifts.len(), "{:?}", p.name);
        }
    }

    /// The stored offset of each clean offset `0..=text.len() + 2` as the
    /// per-line map gave it before only its shifts were kept: one entry per
    /// content line, from the part's first line to its closing fence.
    fn per_line_offsets(src: &str, part: &Part) -> Vec<usize> {
        let base = if src.starts_with('\u{feff}') { 3 } else { 0 };
        let mut map = Vec::new();
        let mut clean = 0;
        for l in split_lines(src, base)
            .iter()
            .skip_while(|l| l.start < part.stored_start)
            .take_while(|l| l.text != ":::")
        {
            let dropped = usize::from(
                l.text.starts_with('\\') && l.text.trim_start_matches('\\').starts_with(":::"),
            );
            let len = l.text.len() - dropped;
            map.push((clean, len, l.start + dropped, l.after));
            clean += len + 1;
        }
        assert_eq!(clean, part.text.len());
        (0..=part.text.len() + 2)
            .map(|c| {
                let i = map.partition_point(|m| m.0 <= c);
                match i.checked_sub(1).and_then(|k| map.get(k)) {
                    None => part.stored_start,
                    Some(&(at, len, stored, after)) => {
                        if c - at <= len {
                            stored + c - at
                        } else {
                            after
                        }
                    }
                }
            })
            .collect()
    }

    /// Content lines for [`m9_shifts_map_like_the_per_line_map`]: escapes,
    /// a lone `\r`, blank and multi-byte lines.
    const LINES: [&str; 9] = [
        "a",
        "",
        "x y",
        "\\::: e",
        "\\\\::: f",
        "\\:::",
        "a\rb",
        "é",
        "  b",
    ];

    proptest::proptest! {
        /// 04 M9, DEC-20 D2: keeping only the map's shifts maps every clean
        /// offset, past the end too, where the per-line map did.
        #[test]
        fn m9_shifts_map_like_the_per_line_map(
            bom in proptest::bool::ANY,
            crlf_fences in proptest::bool::ANY,
            body in proptest::collection::vec(
                (
                    proptest::sample::select(&LINES[..]),
                    proptest::sample::select(&["\n", "\r\n"][..]),
                ),
                0..24,
            ),
        ) {
            let nl = if crlf_fences { "\r\n" } else { "\n" };
            let mut src = String::new();
            if bom {
                src.push('\u{feff}');
            }
            src.push_str(&format!("::: title{nl}T{nl}:::{nl}::: body{nl}"));
            for (line, end) in &body {
                src.push_str(line);
                src.push_str(end);
            }
            src.push_str(&format!(":::{nl}"));
            let env = parse(&src);
            proptest::prop_assert!(!env.has_errors(), "{:?}", env.diagnostics);
            proptest::prop_assert_eq!(env.parts.len(), 2);
            for p in &env.parts {
                let got: Vec<usize> = (0..=p.text.len() + 2).map(|c| p.stored_offset(c)).collect();
                proptest::prop_assert_eq!(got, per_line_offsets(&src, p), "{:?} in {:?}", p.name, src);
            }
        }
    }

    /// 04 M9 (DEC-24): an LF part without escapes keeps one shift; an
    /// escape adds one; a CRLF part keeps one per line.
    #[test]
    fn m9_lf_part_keeps_one_shift() {
        let shifts = |body: &str| {
            let env = parse(&format!("::: title\nT\n:::\n::: body\n{body}:::\n"));
            assert!(!env.has_errors(), "{:?}", env.diagnostics);
            env.part(PartName::Body).map_or(0, |p| p.shifts.len())
        };
        assert_eq!(shifts(&"a\n\n".repeat(1000)), 1);
        assert_eq!(shifts(&format!("{0}\\::: x\n{0}", "a\n".repeat(500))), 2);
        assert_eq!(shifts(&"a\r\n".repeat(1000)), 1000);
    }

    #[test]
    fn spec_1_3_closing_line_without_final_newline() {
        let env = parse("::: title\nT\n:::\n::: body\nB\n:::");
        assert!(env.diagnostics.is_empty(), "{:?}", env.diagnostics);
    }

    #[test]
    fn spec_1_3_unclosed_front_matter() {
        let env = parse("+++\nx = 1\n::: title\nT\n:::\n");
        assert_eq!(codes(&env), ["E-ENV"]);
        assert_eq!(env.diagnostics[0].range, ByteRange::new(0, 3).ok());
    }
}
