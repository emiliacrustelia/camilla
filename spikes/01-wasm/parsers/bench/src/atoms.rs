//! Content atoms (spec §1.7) with byte ranges in a part's clean text.
//! Shared by the pulldown-cmark and comrak adapters. S13 spike code.

use std::fmt;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// One literal character, a backslash escape or an entity (spec §1.7 bullet 1).
    Text,
    Soft,
    Hard,
    Math,
    MathD,
    Code,
    CodeBlock,
    Image,
    Cite,
    Embed,
    Html,
    Rule,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Kind::Text => "text",
            Kind::Soft => "soft",
            Kind::Hard => "hard",
            Kind::Math => "math",
            Kind::MathD => "mathd",
            Kind::Code => "code",
            Kind::CodeBlock => "codeblock",
            Kind::Image => "image",
            Kind::Cite => "cite",
            Kind::Embed => "embed",
            Kind::Html => "html",
            Kind::Rule => "rule",
        };
        f.write_str(s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Atom {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

/// What pass 1 of the math plug-in needs from a parser (spec §1.8 runs on clean text
/// outside code; links bound the inline container).
#[derive(Debug, Default)]
pub struct Shape {
    /// Inline-content leaf blocks (paragraph, heading, table cell) as byte ranges.
    pub leaves: Vec<Range<usize>>,
    /// Constructs a formula scan jumps over when they start first: code spans,
    /// raw HTML, autolinks, images (spec §1.8, mirrors annref.parse_inline order).
    pub skip: Vec<Range<usize>>,
    /// Links: (whole construct, link-text range). The text is its own container.
    pub links: Vec<(Range<usize>, Range<usize>)>,
}

pub fn image_kind(dest: &str) -> Kind {
    if dest.starts_with("cite:") {
        Kind::Cite
    } else if dest.starts_with("tx:") || dest.starts_with("ex:") {
        Kind::Embed
    } else {
        Kind::Image
    }
}

/// Split a literal text run `src[r]` whose decoded value is `lit` into atoms:
/// one per character, one per backslash escape, one per entity (spec §1.7).
/// Returns None when the source and the decoded text can't be aligned.
pub fn split_text(src: &str, r: Range<usize>, lit: &str, out: &mut Vec<Atom>) -> Option<()> {
    let s = &src[r.clone()];
    let (mut i, mut k) = (0usize, 0usize); // byte positions in source and in the decoded literal
    let next = |t: &str, at: usize| t[at..].chars().next();
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next()?;
        if c == '\\' && rest.len() > 1 && rest.as_bytes()[1].is_ascii_punctuation() {
            let e = rest[1..].chars().next()?;
            if next(lit, k) == Some(e) {
                k += e.len_utf8();
                out.push(Atom { start: r.start + i, end: r.start + i + 2, kind: Kind::Text });
                i += 2;
                continue;
            }
        }
        if c == '&' {
            if let Some(ent) = entity(rest) {
                if !lit[k..].starts_with(ent) {
                    // A decoded entity is one or two chars: take one, and a second
                    // only if the source after the entity doesn't continue with it.
                    k += next(lit, k)?.len_utf8();
                    let after = &rest[ent.len()..];
                    if let Some(n) = next(lit, k) {
                        if !after.starts_with(n) {
                            k += n.len_utf8();
                        }
                    }
                    out.push(Atom { start: r.start + i, end: r.start + i + ent.len(), kind: Kind::Text });
                    i += ent.len();
                    continue;
                }
            }
        }
        if next(lit, k) == Some(c) {
            k += c.len_utf8();
            out.push(Atom { start: r.start + i, end: r.start + i + c.len_utf8(), kind: Kind::Text });
            i += c.len_utf8();
            continue;
        }
        return None;
    }
    if k < lit.len() { None } else { Some(()) }
}

/// `&name;`, `&#123;` or `&#x1F;` at the start of `s` (CommonMark entity shapes).
fn entity(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    let semi = s.get(..s.len().min(40))?.find(';')?;
    let body = &b[1..semi];
    let ok = match body {
        [b'#', b'x' | b'X', hex @ ..] => (1..=6).contains(&hex.len()) && hex.iter().all(u8::is_ascii_hexdigit),
        [b'#', dec @ ..] => (1..=7).contains(&dec.len()) && dec.iter().all(u8::is_ascii_digit),
        [first, rest @ ..] => first.is_ascii_alphabetic() && rest.iter().all(u8::is_ascii_alphanumeric),
        [] => false,
    };
    ok.then(|| &s[..=semi])
}

/// Self-consistency of an atom list against its source: ordered, non-overlapping,
/// inside the text, on char boundaries, and every Text atom is one char, `\p` or `&…;`.
pub fn check(src: &str, atoms: &[Atom]) -> Vec<String> {
    let mut errs = Vec::new();
    let mut prev = 0;
    for a in atoms {
        if a.start < prev || a.end > src.len() || a.start >= a.end {
            errs.push(format!("bad range {a:?} (prev end {prev})"));
            continue;
        }
        if !src.is_char_boundary(a.start) || !src.is_char_boundary(a.end) {
            errs.push(format!("not on char boundary {a:?}"));
            continue;
        }
        prev = a.end;
        let s = &src[a.start..a.end];
        let ok = match a.kind {
            Kind::Text => s.chars().count() == 1 || (s.starts_with('\\') && s.len() == 2)
                || (s.starts_with('&') && s.ends_with(';')),
            Kind::Soft => s == "\n",
            Kind::Hard => s.ends_with('\n'),
            Kind::Math => s.starts_with('$') && s.ends_with('$'),
            Kind::MathD => s.starts_with("$$") && s.ends_with("$$"),
            Kind::Code => s.starts_with('`') && s.ends_with('`'),
            Kind::CodeBlock => !s.ends_with('\n'),
            Kind::Image | Kind::Cite | Kind::Embed => s.starts_with("![") && s.ends_with(')'),
            Kind::Html => s.starts_with('<') && s.trim_end().ends_with('>'),
            Kind::Rule => true,
        };
        if !ok {
            errs.push(format!("{} {}..{} = {:?}", a.kind, a.start, a.end, s));
        }
    }
    errs
}

pub fn render(atoms: &[Atom]) -> String {
    let mut s = String::new();
    for a in atoms {
        s.push_str(&format!("{} {} {}\n", a.kind, a.start, a.end));
    }
    s
}
