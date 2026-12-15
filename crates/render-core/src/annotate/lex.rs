//! Layer 2, annotation tokens (spec §1.2 step 3, §1.4, §1.6, §1.10 layer 2;
//! anchors §7.1, D11).
//!
//! [`lex`] finds every `[]{` in a part's L1 text. A valid token is removed and
//! recorded with its offset in the **clean text**; `[]{ann-esc}` becomes the
//! three characters `[]{`; any other `[]{` is E-LEX and is read literally, as
//! the reference checker does (`annref.py lex`). Markdown never sees a
//! marker, so markers can't change how Markdown or `$` parse (D1).

/// The family a marker belongs to: annotation IDs and anchor IDs are separate
/// namespaces (spec §7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    /// `ann-start`, `ann-end`.
    Ann,
    /// `anchor-start`, `anchor-end`, `anchor-block`.
    Anchor,
}

/// What a marker does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MarkerKind {
    /// Opens a span.
    Start,
    /// Closes a span.
    End,
    /// Names the block that starts here (anchors only).
    Block,
}

impl MarkerKind {
    /// The word used in messages.
    pub fn as_str(self) -> &'static str {
        match self {
            MarkerKind::Start => "start",
            MarkerKind::End => "end",
            MarkerKind::Block => "block",
        }
    }
}

/// One marker token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    /// Annotation or anchor.
    pub family: Family,
    /// Start, end or block.
    pub kind: MarkerKind,
    /// The ID (`[a-z][a-z0-9-]{0,31}`).
    pub id: String,
    /// The offset in the clean text the marker stands at.
    pub offset: usize,
    /// The token's byte range in the L1 text.
    pub raw: std::ops::Range<usize>,
}

/// The result of [`lex`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lexed {
    /// The text with every token removed and `[]{ann-esc}` unescaped.
    pub clean: String,
    /// The markers, in text order.
    pub markers: Vec<Marker>,
    /// L1 ranges of malformed tokens (E-LEX): `[]{` plus what follows on the
    /// line, at most 24 bytes, for the message.
    pub bad: Vec<std::ops::Range<usize>>,
    /// For each removed or shortened token: (clean offset, L1 offset just
    /// after the token), sorted, to map clean offsets back (DEC-20 D2).
    shifts: Vec<(usize, usize)>,
}

impl Lexed {
    /// Text that isn't lexed (WIT `content.markdown`): clean as given, no
    /// markers.
    pub fn verbatim(text: &str) -> Self {
        Self {
            clean: text.to_owned(),
            markers: Vec::new(),
            bad: Vec::new(),
            shifts: Vec::new(),
        }
    }
}

/// `[]{`, the token sigil (spec §1.6).
pub const SIGIL: &str = "[]{";
/// The escape token for a literal `[]{` (spec §1.6).
pub const ESC_TOKEN: &str = "[]{ann-esc}";
/// The longest ID (spec §1.4).
pub const MAX_ID_LEN: usize = 32;

/// Whether `s` is an ID: `[a-z][a-z0-9-]{0,31}` (spec §1.4).
pub fn is_id(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= MAX_ID_LEN
        && b.first().is_some_and(u8::is_ascii_lowercase)
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// Parses the token at the start of `s` (which starts with `[]{`): the
/// marker family, kind and ID, or `None` for the escape, and the token's
/// length. `Err(())` for a malformed token.
/// A token: the marker it stands for (`None` for the escape) and its length.
type Token<'a> = (Option<(Family, MarkerKind, &'a str)>, usize);

fn token(s: &str) -> Result<Token<'_>, ()> {
    let rest = s.get(SIGIL.len()..).ok_or(())?;
    if rest.starts_with("ann-esc}") {
        return Ok((None, ESC_TOKEN.len()));
    }
    // Match the key in place: a scan for `=` would run to the end of the
    // text on every sigil (quadratic, 04 M9).
    let (key, family, kind) = [
        ("ann-start", Family::Ann, MarkerKind::Start),
        ("ann-end", Family::Ann, MarkerKind::End),
        ("anchor-start", Family::Anchor, MarkerKind::Start),
        ("anchor-end", Family::Anchor, MarkerKind::End),
        ("anchor-block", Family::Anchor, MarkerKind::Block),
    ]
    .into_iter()
    .find(|(k, _, _)| rest.strip_prefix(k).is_some_and(|r| r.starts_with('=')))
    .ok_or(())?;
    let after = rest.get(key.len() + 1..).ok_or(())?;
    // The ID runs to the first byte that can't be in one; then `}`.
    let id_len = after
        .bytes()
        .take(MAX_ID_LEN + 1)
        .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        .count();
    let id = after.get(..id_len).ok_or(())?;
    if !is_id(id) || after.as_bytes().get(id_len) != Some(&b'}') {
        return Err(());
    }
    Ok((
        Some((family, kind, id)),
        SIGIL.len() + key.len() + 1 + id_len + 1,
    ))
}

/// Splits a part's L1 text into clean text and markers (spec §1.10 layer 2).
pub fn lex(text: &str) -> Lexed {
    let mut out = Lexed::default();
    let mut i = 0;
    while let Some(k) = text.get(i..).and_then(|s| s.find(SIGIL)).map(|k| i + k) {
        out.clean.push_str(text.get(i..k).unwrap_or_default());
        let at = text.get(k..).unwrap_or_default();
        match token(at) {
            Ok((None, len)) => {
                out.clean.push_str(SIGIL);
                out.shifts.push((out.clean.len(), k + len));
                i = k + len;
            }
            Ok((Some((family, kind, id)), len)) => {
                out.markers.push(Marker {
                    family,
                    kind,
                    id: id.to_owned(),
                    offset: out.clean.len(),
                    raw: k..k + len,
                });
                out.shifts.push((out.clean.len(), k + len));
                i = k + len;
            }
            Err(()) => {
                // At most 24 bytes, and not past the line's end: look no
                // further than that (04 M9).
                let mut end = at.len().min(24);
                while !at.is_char_boundary(end) {
                    end -= 1;
                }
                if let Some(nl) = at.get(..end).and_then(|h| h.find('\n')) {
                    end = nl;
                }
                out.bad.push(k..k + end.max(SIGIL.len()));
                out.clean.push_str(SIGIL);
                i = k + SIGIL.len();
            }
        }
    }
    out.clean.push_str(text.get(i..).unwrap_or_default());
    out
}

impl Lexed {
    /// Maps a clean offset to the L1 offset of the same character. An offset
    /// right after a removed token maps to just after the token.
    pub fn l1_offset(&self, clean: usize) -> usize {
        let i = self.shifts.partition_point(|&(c, _)| c <= clean);
        match i.checked_sub(1).and_then(|k| self.shifts.get(k)) {
            Some(&(c, l1)) => l1 + (clean - c),
            None => clean,
        }
    }

    /// The L1 range of a clean range.
    pub fn l1_range(&self, start: usize, end: usize) -> std::ops::Range<usize> {
        let s = self.l1_offset(start);
        // An end offset maps to the end of the character before it, so a range
        // never swallows a following marker.
        let e = if end > start {
            self.l1_offset(end - 1) + 1
        } else {
            s
        };
        s..e.max(s)
    }
}

/// Inserts tokens into clean text (the inverse of [`lex`], spec §1.9 rule 6):
/// `inserts` are (clean offset, sort key, token); literal `[]{` in the clean
/// text is escaped as `[]{ann-esc}`. At one offset tokens go in sort-key
/// order (§1.9 rule 3).
pub fn annotate<K: Ord>(clean: &str, inserts: &mut [(usize, K, String)]) -> String {
    inserts.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let mut out = String::with_capacity(clean.len() + inserts.len() * 20);
    let mut prev = 0;
    for (off, _, tok) in inserts.iter() {
        out.push_str(
            &clean
                .get(prev..*off)
                .unwrap_or_default()
                .replace(SIGIL, ESC_TOKEN),
        );
        out.push_str(tok);
        prev = *off;
    }
    out.push_str(
        &clean
            .get(prev..)
            .unwrap_or_default()
            .replace(SIGIL, ESC_TOKEN),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_1_10_markers_are_removed_with_clean_offsets() {
        let l = lex("a[]{ann-start=x}b[]{ann-end=x}c");
        assert_eq!(l.clean, "abc");
        let got: Vec<_> = l
            .markers
            .iter()
            .map(|m| (m.family, m.kind, m.id.as_str(), m.offset))
            .collect();
        assert_eq!(
            got,
            [
                (Family::Ann, MarkerKind::Start, "x", 1),
                (Family::Ann, MarkerKind::End, "x", 2)
            ]
        );
        assert!(l.bad.is_empty());
    }

    #[test]
    fn spec_7_1_anchor_tokens() {
        let l = lex("[]{anchor-block=b}[]{anchor-start=r}x[]{anchor-end=r}");
        let got: Vec<_> = l.markers.iter().map(|m| (m.family, m.kind)).collect();
        assert_eq!(
            got,
            [
                (Family::Anchor, MarkerKind::Block),
                (Family::Anchor, MarkerKind::Start),
                (Family::Anchor, MarkerKind::End)
            ]
        );
        assert_eq!(l.clean, "x");
    }

    #[test]
    fn case_v17_escape_token_gives_a_literal_sigil() {
        let l = lex("[]{ann-esc} return 1; }");
        assert_eq!(l.clean, "[]{ return 1; }");
        assert!(l.markers.is_empty());
    }

    #[test]
    fn case_e14_malformed_tokens_are_e_lex_and_read_literally() {
        for bad in [
            "[]{ann-start=A1}",
            "[]{ann-start=}",
            "[]{ann-start=a",
            "[]{x}",
            "[]{ann-mid=a}",
            "[]{ann-start=abcdefghijabcdefghijabcdefghijabc}",
        ] {
            let l = lex(bad);
            assert_eq!(l.bad.len(), 1, "{bad}");
            assert!(l.clean.starts_with(SIGIL), "{bad}");
            assert!(l.markers.is_empty(), "{bad}");
        }
        let ok = lex("[]{ann-start=abcdefghijabcdefghijabcdefghijab}");
        assert_eq!(ok.markers.len(), 1);
    }

    #[test]
    fn dec20_d2_clean_offsets_map_back_to_l1() {
        let l = lex("ab[]{ann-start=x}cd[]{ann-esc}e");
        assert_eq!(l.clean, "abcd[]{e");
        assert_eq!(l.l1_offset(0), 0);
        assert_eq!(l.l1_offset(2), 17); // 'c', after the marker
        assert_eq!(l.l1_offset(4), 19); // the escape token's first byte
        assert_eq!(l.l1_offset(7), 30); // 'e'
        assert_eq!(l.l1_range(2, 4), 17..19);
    }

    #[test]
    fn spec_1_9_annotate_inverts_lex() {
        let src = "a[]{ann-start=x}b[]{ann-esc}[]{ann-end=x}c";
        let l = lex(src);
        let mut ins: Vec<(usize, u8, String)> = l
            .markers
            .iter()
            .map(|m| {
                let tok = format!(
                    "[]{{ann-{}={}}}",
                    if m.kind == MarkerKind::Start {
                        "start"
                    } else {
                        "end"
                    },
                    m.id
                );
                (m.offset, 0, tok)
            })
            .collect();
        assert_eq!(annotate(&l.clean, &mut ins), src);
    }

    #[test]
    fn spec_1_4_id_syntax() {
        assert!(is_id("a"));
        assert!(is_id("k3-x"));
        assert!(!is_id("3a"));
        assert!(!is_id("A"));
        assert!(!is_id(""));
        assert!(!is_id(&"a".repeat(33)));
    }
}
