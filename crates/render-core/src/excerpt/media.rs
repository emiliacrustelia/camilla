//! Media in a capture's stored HTML (spec §7.5 "Media"; EX4; phase 10 plan
//! D5).
//!
//! - [`scan`] finds the start tags of `img`, `video`, `audio` and `source`
//!   (and `image`, which the HTML parser reads as `img`) with their `src`
//!   and `alt` values, as the tokenizer reads a tag: attribute values in
//!   double quotes, single quotes or none, `/` between attributes, the
//!   first of two equal names. Comments and the insides of other tags are
//!   skipped, so a `<img` in an attribute value isn't a tag.
//! - [`rewrite`] gives each one its media choice: `copy` puts the local
//!   file in `src`, `omit` replaces the start tag with the `ex-omitted`
//!   span (the reference checker's `excerpt_body`).
//! - [`is_plain_file`] is the rule for a `copy` item's `file` (plan D5).
//!
//! The scan only has to be right for markup that passes the excerpt
//! profile: the rewritten HTML must pass `assert_policy` (E-EX-UNSAFE),
//! and that profile refuses any `src`, `srcset` or `poster` that isn't
//! page-relative. So a tag the scan misreads can't hotlink: it fails
//! closed (T8.6).

use std::ops::Range;

use model::SafePath;

use crate::render::esc;

/// The elements whose `src` needs a media item (spec §7.5). `image` is
/// read as `img` by the HTML parser.
const MEDIA: [&str; 5] = ["img", "image", "video", "audio", "source"];

/// One media start tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// The element name, lowercased (`img`, `image`, `video`, …).
    pub name: String,
    /// The whole start tag, from `<` to `>`.
    pub range: Range<usize>,
    /// The `src` value: its range in the HTML (quotes included) and its
    /// text as written.
    pub src: Option<(Range<usize>, String)>,
    /// The `alt` value as written.
    pub alt: Option<String>,
}

impl Tag {
    /// The `src` value with the HTML character references the sanitizer
    /// writes decoded (`&amp;` and the like), as a browser reads it.
    pub fn src_decoded(&self) -> Option<String> {
        self.src.as_ref().map(|(_, raw)| decode(raw))
    }
}

/// The HTML tokenizer's whitespace (CR is read as LF).
fn is_ws(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

/// The byte after the first `needle` at or after `from`, or the end.
fn after(html: &str, from: usize, needle: &str) -> usize {
    html.get(from..)
        .and_then(|rest| rest.find(needle))
        .map_or(html.len(), |i| from + i + needle.len())
}

/// One attribute: its lowercased name, and its value's range (quotes
/// included) and text, if it has a value.
type Attr = (String, Option<(Range<usize>, String)>);

/// The attributes of a tag whose name ends at `at`, and the byte after its
/// `>`; `None` when the text ends inside the tag (the tokenizer then drops
/// it).
fn attributes(html: &str, mut at: usize) -> Option<(Vec<Attr>, usize)> {
    let b = html.as_bytes();
    let mut attrs: Vec<Attr> = Vec::new();
    loop {
        while b.get(at).is_some_and(|&c| is_ws(c) || c == b'/') {
            at += 1;
        }
        match b.get(at) {
            None => return None,
            Some(b'>') => return Some((attrs, at + 1)),
            Some(_) => {}
        }
        // The first character may be anything, `=` included.
        let name_start = at;
        at += 1;
        while b
            .get(at)
            .is_some_and(|&c| !is_ws(c) && !matches!(c, b'/' | b'>' | b'='))
        {
            at += 1;
        }
        let name = html.get(name_start..at)?.to_ascii_lowercase();
        while b.get(at).copied().is_some_and(is_ws) {
            at += 1;
        }
        let mut value = None;
        if b.get(at) == Some(&b'=') {
            at += 1;
            while b.get(at).copied().is_some_and(is_ws) {
                at += 1;
            }
            match b.get(at) {
                None => return None,
                Some(&q @ (b'"' | b'\'')) => {
                    let close = html
                        .get(at + 1..)?
                        .bytes()
                        .position(|c| c == q)
                        .map(|i| at + 1 + i)?;
                    value = Some((at..close + 1, html.get(at + 1..close)?.to_owned()));
                    at = close + 1;
                }
                // `name=>`: an empty value; the loop then sees the `>`.
                Some(b'>') => value = Some((at..at, String::new())),
                Some(_) => {
                    let start = at;
                    while b.get(at).is_some_and(|&c| !is_ws(c) && c != b'>') {
                        at += 1;
                    }
                    value = Some((start..at, html.get(start..at)?.to_owned()));
                }
            }
        }
        // A repeated name is dropped by the tokenizer: the first one holds.
        if !attrs.iter().any(|(n, _)| *n == name) {
            attrs.push((name, value));
        }
    }
}

/// The media start tags of `html`, in order (spec §7.5).
pub fn scan(html: &str) -> Vec<Tag> {
    let b = html.as_bytes();
    let mut tags = Vec::new();
    let mut i = 0;
    while let Some(lt) = html.get(i..).and_then(|r| r.find('<')).map(|k| i + k) {
        let next = b.get(lt + 1).copied();
        if html.get(lt + 1..).is_some_and(|r| r.starts_with("!--")) {
            i = after(html, lt + 4, "-->");
            continue;
        }
        if matches!(next, Some(b'!' | b'?')) {
            i = after(html, lt + 1, ">");
            continue;
        }
        let end_tag = next == Some(b'/');
        let name_start = lt + 1 + usize::from(end_tag);
        if !b.get(name_start).is_some_and(u8::is_ascii_alphabetic) {
            i = lt + 1;
            continue;
        }
        let mut at = name_start;
        while b
            .get(at)
            .is_some_and(|&c| !is_ws(c) && !matches!(c, b'/' | b'>'))
        {
            at += 1;
        }
        let name = html
            .get(name_start..at)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let Some((attrs, end)) = attributes(html, at) else {
            break;
        };
        if !end_tag && MEDIA.contains(&name.as_str()) {
            let value = |n: &str| {
                attrs
                    .iter()
                    .find(|(k, _)| k == n)
                    .and_then(|(_, v)| v.clone())
            };
            tags.push(Tag {
                name,
                range: lt..end,
                src: value("src"),
                alt: value("alt").map(|(_, text)| text),
            });
        }
        i = end;
    }
    tags
}

/// Decodes the character references the sanitizer writes in attribute
/// values (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&#x27;`, `&nbsp;`, numeric
/// references). Anything else is left as written.
pub fn decode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(rest.get(..amp).unwrap_or_default());
        let tail = rest.get(amp..).unwrap_or_default();
        let semi = tail.find(';').filter(|&s| s <= 10);
        let name = semi.and_then(|s| tail.get(1..s));
        let ch = name.and_then(|n| match n {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => {
                let num = n.strip_prefix('#')?;
                let code = match num.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => num.parse::<u32>().ok()?,
                };
                Some(
                    char::from_u32(code)
                        .filter(|&c| c != '\0')
                        .unwrap_or('\u{fffd}'),
                )
            }
        });
        match (ch, semi) {
            (Some(c), Some(s)) => {
                out.push(c);
                rest = tail.get(s + 1..).unwrap_or_default();
            }
            _ => {
                out.push('&');
                rest = tail.get(1..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}

/// What to do with one media element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action<'a> {
    /// Point `src` at this local file.
    Copy(&'a str),
    /// Replace the start tag with the `ex-omitted` span.
    Omit,
    /// Leave the tag as it is (it has no `src`).
    Keep,
}

/// The span that replaces an omitted element (spec §7.5): `[ALT: not
/// copied]`, ALT being the `alt` value as written, or `media` without one
/// (the checker's `excerpt_body`). `<` and `>` are escaped so the value
/// stays text.
pub fn omitted(alt: Option<&str>) -> String {
    let alt = alt
        .unwrap_or("media")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("<span class=\"ex-omitted\">[{alt}: not copied]</span>")
}

/// `html` with each tag of `tags` (as [`scan`] gave them) handled as
/// `action` says.
pub fn rewrite<'a>(html: &str, tags: &[Tag], action: impl Fn(&Tag) -> Action<'a>) -> String {
    let mut out = String::with_capacity(html.len());
    let mut pos = 0;
    for tag in tags {
        match (action(tag), &tag.src) {
            (Action::Copy(file), Some((range, _))) => {
                out.push_str(html.get(pos..range.start).unwrap_or_default());
                out.push('"');
                out.push_str(&esc(file));
                out.push('"');
                pos = range.end;
            }
            (Action::Omit, _) => {
                out.push_str(html.get(pos..tag.range.start).unwrap_or_default());
                out.push_str(&omitted(tag.alt.as_deref()));
                pos = tag.range.end;
            }
            _ => {}
        }
    }
    out.push_str(html.get(pos..).unwrap_or_default());
    out
}

/// Whether `file` may be a `copy` item's file (plan D5): a plain relative
/// path, which as a URL in `src` names the same file. It must be a
/// [`SafePath`] (04 M8: relative, no scheme or `:`, no backslash, no `.` or
/// `..` segment, no empty segment, no `?` and the like), and hold no `#` or
/// `%`, which a URL reads as a fragment or an escape.
pub fn is_plain_file(file: &str) -> Result<(), String> {
    SafePath::parse(file).map_err(|e| e.to_string())?;
    match file.chars().find(|c| matches!(c, '#' | '%')) {
        Some(c) => Err(format!(
            "the path contains {c:?}, which a URL would read differently"
        )),
        None => Ok(()),
    }
}
