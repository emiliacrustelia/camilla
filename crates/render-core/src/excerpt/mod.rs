//! The `excerpts` part (spec §7.5; EX1–EX6, storage only; DEC-15): stored
//! captures of external passages, read, checked and rendered. Fetching,
//! selectors, re-checks and the editor UI are iteration 2 (phase 41).
//!
//! - The part is TOML: each top-level table is one capture, keyed by its
//!   capture ID (annotation ID syntax), placed in the body as `![](ex:ID)`.
//! - **E-EX-SYNTAX**: TOML that doesn't parse; a bad ID or a non-table; a
//!   missing or wrongly typed required field (`ref`, `source` as an
//!   http(s) URL, `captured` as a TOML date-time or date, `html`,
//!   `selector.quote.exact`, not blank); an optional field render-core
//!   shows that has the wrong type (`archive`, an http(s) URL;
//!   `document.title`; `selector.quote.prefix` and `.suffix`); a `media`
//!   item without `src` and `choice = "copy"` (with a plain relative
//!   `file`, plan D5) or `"omit"`, or two items for one `src`.
//! - **E-EX-UNSAFE** (plan D6): the stored HTML, its media handled, fails
//!   `sanitize::assert_policy` with the `excerpt` profile; the policy's
//!   message is attached. Media must be handled first, because the
//!   profile allows only local media: an element without a media item is
//!   judged as omitted.
//! - **E-EX-MEDIA**: an `img`, `video`, `audio` or `source` with a `src`
//!   that no media item names ([`media::scan`]).
//!
//! One diagnostic per capture, in that order (the reference checker's
//! `load_excerpts`). A capture that has one counts as defined, so its
//! placements aren't also E-EX-MISSING. [`crate::annotate`] checks the
//! rest: each placement names a capture (E-EX-MISSING), each valid
//! capture's `ref` is a reference (E-REF-MISSING) and uses it
//! (W-REF-UNUSED), and each valid capture is placed (W-EX-UNUSED).
//!
//! A valid capture's figure contents (spec §7.5 markup: the `blockquote`
//! and the attribution) are built here and must pass `assert_policy` with
//! the `excerpt` profile too, so rendering can't fail. Never hotlinked
//! (T8.6): that profile keeps only page-relative media.

pub mod media;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use model::{Diagnostic, Origin};
use toml::value::{Datetime, Offset};

use crate::annotate::lex;
use crate::diag::rc_error;
use crate::render::esc;
use crate::sanitize::{self, Profile};
use crate::unicode::{is_py_blank, py_strip};
use media::{Action, Tag};

/// An `ex:` atom names no capture (spec §2).
pub const E_EX_MISSING: &str = "E-EX-MISSING";
/// The `excerpts` part or a capture is malformed (spec §2).
pub const E_EX_SYNTAX: &str = "E-EX-SYNTAX";
/// A media element in a capture's HTML has no `copy` or `omit` choice
/// (spec §2).
pub const E_EX_MEDIA: &str = "E-EX-MEDIA";
/// A capture's stored HTML isn't sanitized (spec §2; plan D6).
pub const E_EX_UNSAFE: &str = "E-EX-UNSAFE";
/// A capture is stored but not placed in the body (spec §2).
pub const W_EX_UNUSED: &str = "W-EX-UNUSED";

/// The part name the diagnostics carry.
const PART: &str = "excerpts";

/// At most this many bytes of an ID, URL or message detail in a
/// diagnostic.
const SHOWN: usize = 64;

/// At most [`SHOWN`] bytes of `s`, on a character boundary.
fn shown(s: &str) -> &str {
    let mut end = s.len().min(SHOWN);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.get(..end).unwrap_or_default()
}

fn error(code: &str, message: String) -> Diagnostic {
    rc_error(code, message).with_part(PART)
}

fn bad(code: &str, message: String) -> Box<Diagnostic> {
    Box::new(error(code, message))
}

/// A media item's choice (spec §7.5, EX4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Use the local copy `file`, stored next to the entry.
    Copy {
        /// The file, a plain relative path (plan D5).
        file: String,
    },
    /// Don't show the element.
    Omit,
}

/// One `media` item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Media {
    /// The `src` it is for.
    pub src: String,
    /// What to do with it.
    pub choice: Choice,
}

/// A capture's `selector.quote` (spec §7.5; W3C `TextQuoteSelector`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Quote {
    /// The quoted text.
    pub exact: String,
    /// The text before it; empty for none.
    pub prefix: String,
    /// The text after it; empty for none.
    pub suffix: String,
}

/// One valid capture (spec §7.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    /// The key of the source's item in `references` (`ref`).
    pub reference: String,
    /// The page the passage came from: an http(s) URL.
    pub source: String,
    /// The UTC date of `captured`, `YYYY-MM-DD` (EX3).
    pub as_of: String,
    /// An archived copy: an http(s) URL.
    pub archive: Option<String>,
    /// `document.title`, when not empty.
    pub title: Option<String>,
    /// The text quote.
    pub quote: Quote,
    /// The media items, as written.
    pub media: Vec<Media>,
    /// The `copy` files the stored HTML uses, in tag order, each once.
    copied: Vec<String>,
    /// The stored HTML with its media handled, as the excerpt profile
    /// writes it.
    pub html: String,
    /// The figure's contents: the `blockquote` and the `figcaption`.
    contents: String,
}

impl Capture {
    /// The browser "link to text" URL (spec §7.5, EX2).
    pub fn link(&self) -> String {
        text_fragment_link(&self.source, &self.quote)
    }

    /// The figure's contents (spec §7.5 markup): `blockquote cite` with
    /// the stored HTML, media rewritten, then `figcaption.ex-attr`.
    pub fn contents(&self) -> &str {
        &self.contents
    }

    /// The local files the figure shows: those of `copy` items whose `src`
    /// an element of the stored HTML has, in tag order, each once. The
    /// publish view carries them and the asset pipeline copies them with
    /// the entry (01 §3.4; 04 M12(a); phase 13). A `copy` item no element
    /// uses names no file here, so it isn't published.
    pub fn copies(&self) -> impl Iterator<Item = &str> {
        self.copied.iter().map(String::as_str)
    }
}

/// One part of a text directive (spec §7.5): trimmed, then
/// percent-encoded as UTF-8, leaving only `A–Z a–z 0–9 _ . ~` (the
/// checker's `quote(t, safe="")` with `-` also encoded).
fn directive_part(text: &str) -> String {
    let mut out = String::new();
    for b in py_strip(text).bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// `source` without its fragment, then `#:~:text=[prefix-,]exact[,-suffix]`
/// (spec §7.5 "Link"); an empty prefix or suffix is left out.
pub fn text_fragment_link(source: &str, quote: &Quote) -> String {
    let base = source.split('#').next().unwrap_or_default();
    let mut link = format!("{base}#:~:text=");
    let prefix = directive_part(&quote.prefix);
    if !prefix.is_empty() {
        link.push_str(&prefix);
        link.push_str("-,");
    }
    link.push_str(&directive_part(&quote.exact));
    let suffix = directive_part(&quote.suffix);
    if !suffix.is_empty() {
        link.push_str(",-");
        link.push_str(&suffix);
    }
    link
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in(y: i32, m: u8) -> u8 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The UTC date of a TOML date-time or date, `YYYY-MM-DD` (spec §7.5 "As
/// of"): a date-time with an offset moves to UTC; a local date-time or a
/// date is taken as written. `None` for a time without a date.
pub fn utc_date(dt: &Datetime) -> Option<String> {
    let d = dt.date?;
    let (mut y, mut m, mut day) = (i32::from(d.year), d.month, d.day);
    if let (Some(t), Some(Offset::Custom { minutes })) = (dt.time, dt.offset) {
        let utc = i32::from(t.hour) * 60 + i32::from(t.minute) - i32::from(minutes);
        if utc < 0 {
            if day > 1 {
                day -= 1;
            } else if m > 1 {
                m -= 1;
                day = days_in(y, m);
            } else {
                y -= 1;
                m = 12;
                day = 31;
            }
        } else if utc >= 24 * 60 {
            if day < days_in(y, m) {
                day += 1;
            } else if m < 12 {
                m += 1;
                day = 1;
            } else {
                y += 1;
                m = 1;
                day = 1;
            }
        }
    }
    Some(format!("{y:04}-{m:02}-{day:02}"))
}

/// Whether `s` is an http(s) URL: the scheme in any case, `//`, a host,
/// and no whitespace or control character.
pub fn is_web_url(s: &str) -> bool {
    let rest = ["https://", "http://"].iter().find_map(|p| {
        s.get(..p.len())
            .filter(|head| head.eq_ignore_ascii_case(p))
            .and_then(|_| s.get(p.len()..))
    });
    rest.is_some_and(|r| {
        r.chars()
            .next()
            .is_some_and(|c| !matches!(c, '/' | '\\' | '?' | '#'))
    }) && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A capture's fields, read and typed: everything but the HTML checks.
struct Fields {
    reference: String,
    source: String,
    as_of: String,
    archive: Option<String>,
    title: Option<String>,
    quote: Quote,
    media: Vec<Media>,
    html: String,
}

/// An optional string field; `Err` names it when it has another type.
fn opt_str(t: &toml::Table, key: &str, name: &str) -> Result<Option<String>, String> {
    match t.get(key) {
        None => Ok(None),
        Some(toml::Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("'{name}' must be a string")),
    }
}

/// Reads one media item (spec §7.5, plan D5).
fn media_item(v: &toml::Value) -> Result<Media, String> {
    const WANT: &str = "media items need src and choice = \"copy\" (with file) or \"omit\"";
    let t = v.as_table().ok_or(WANT)?;
    let src = t.get("src").and_then(toml::Value::as_str).ok_or(WANT)?;
    let choice = match t.get("choice").and_then(toml::Value::as_str) {
        Some("copy") => {
            let file = t.get("file").and_then(toml::Value::as_str).ok_or(WANT)?;
            media::is_plain_file(file).map_err(|why| {
                format!(
                    "media file '{}' must be a plain relative path: {why}",
                    shown(file)
                )
            })?;
            Choice::Copy {
                file: file.to_owned(),
            }
        }
        Some("omit") => Choice::Omit,
        _ => return Err(WANT.to_owned()),
    };
    Ok(Media {
        src: src.to_owned(),
        choice,
    })
}

/// Reads a capture's fields (E-EX-SYNTAX); `Err` gives the first problem.
fn fields(value: &toml::Value) -> Result<Fields, String> {
    const REQUIRED: &str = "needs ref, source (http/https), captured (a date-time or date), \
                            html and selector.quote.exact";
    let t = value.as_table().ok_or("a capture must be a table")?;
    let string = |k: &str| t.get(k).and_then(toml::Value::as_str);
    let (Some(reference), Some(source), Some(html)) =
        (string("ref"), string("source"), string("html"))
    else {
        return Err(REQUIRED.to_owned());
    };
    let as_of = t
        .get("captured")
        .and_then(toml::Value::as_datetime)
        .and_then(utc_date)
        .ok_or(REQUIRED)?;
    let quote = t
        .get("selector")
        .and_then(toml::Value::as_table)
        .and_then(|s| s.get("quote"))
        .and_then(toml::Value::as_table)
        .ok_or(REQUIRED)?;
    let exact = quote
        .get("exact")
        .and_then(toml::Value::as_str)
        .ok_or(REQUIRED)?;
    if !is_web_url(source) {
        return Err(format!(
            "source '{}' must be an http or https URL",
            shown(source)
        ));
    }
    if is_py_blank(exact) {
        return Err("selector.quote.exact must not be blank".to_owned());
    }
    let quote = Quote {
        exact: exact.to_owned(),
        prefix: opt_str(quote, "prefix", "selector.quote.prefix")?.unwrap_or_default(),
        suffix: opt_str(quote, "suffix", "selector.quote.suffix")?.unwrap_or_default(),
    };
    let archive = opt_str(t, "archive", "archive")?;
    if let Some(a) = &archive
        && !is_web_url(a)
    {
        return Err(format!(
            "archive '{}' must be an http or https URL",
            shown(a)
        ));
    }
    let title = match t.get("document") {
        None => None,
        Some(toml::Value::Table(d)) => opt_str(d, "title", "document.title")?,
        Some(_) => return Err("'document' must be a table".to_owned()),
    }
    .filter(|s| !s.is_empty());
    let media = match t.get("media") {
        None => Vec::new(),
        Some(toml::Value::Array(items)) => {
            let mut out: Vec<Media> = Vec::new();
            for item in items {
                let m = media_item(item)?;
                if out.iter().any(|x| x.src == m.src) {
                    return Err(format!("media lists src '{}' twice", shown(&m.src)));
                }
                out.push(m);
            }
            out
        }
        Some(_) => return Err("'media' must be an array of tables".to_owned()),
    };
    Ok(Fields {
        reference: reference.to_owned(),
        source: source.to_owned(),
        as_of,
        archive,
        title,
        quote,
        media,
        html: html.to_owned(),
    })
}

/// The media item for a tag: the one whose `src` is the tag's `src` as a
/// browser reads it, or as written.
fn item_for<'m>(items: &'m [Media], tag: &Tag) -> Option<&'m Media> {
    let (_, raw) = tag.src.as_ref()?;
    let decoded = media::decode(raw);
    items
        .iter()
        .find(|m| m.src == decoded)
        .or_else(|| items.iter().find(|m| m.src == *raw))
}

/// The figure's contents (spec §7.5 markup) for a capture whose HTML is
/// `html` (media handled, sanitized).
fn figure_contents(f: &Fields, html: &str) -> String {
    let mut s = format!(
        "<blockquote cite=\"{}\">{html}</blockquote><figcaption class=\"ex-attr\">Source: \
         <a href=\"{}\">{}</a>",
        esc(&f.source),
        esc(&text_fragment_link(&f.source, &f.quote)),
        esc(f.title.as_deref().unwrap_or(&f.source)),
    );
    if let Some(a) = &f.archive {
        let _ = write!(s, " (<a href=\"{}\">archived copy</a>)", esc(a));
    }
    let _ = write!(
        s,
        ", as of <time datetime=\"{d}\">{d}</time>.</figcaption>",
        d = f.as_of
    );
    s
}

/// Reads and checks one capture (spec §7.5): E-EX-SYNTAX, then
/// E-EX-UNSAFE, then E-EX-MEDIA.
/// How much of a capture to check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Checks {
    /// Everything, for rendering and the editor.
    Full,
    /// The fields and media items, not the stored HTML: the site index
    /// needs only [`Capture::copies`], and the sanitizer passes over every
    /// capture of every entry would slow `snapshot.load` (04 M9, DEC-24).
    /// The capture's HTML and figure are then empty; it is never rendered.
    Index,
}

fn capture(id: &str, value: &toml::Value, checks: Checks) -> Result<Capture, Box<Diagnostic>> {
    let who = format!("excerpt '{}'", shown(id));
    if !lex::is_id(id) {
        return Err(bad(
            E_EX_SYNTAX,
            format!("{who}: capture IDs follow the annotation ID syntax and hold a table"),
        ));
    }
    let f = fields(value).map_err(|why| bad(E_EX_SYNTAX, format!("{who}: {why}")))?;
    let tags = media::scan(&f.html);
    let mut missing: Vec<String> = Vec::new();
    let handled = media::rewrite(&f.html, &tags, |tag| match item_for(&f.media, tag) {
        Some(Media {
            choice: Choice::Copy { file },
            ..
        }) => Action::Copy(file),
        Some(_) => Action::Omit,
        None if tag.src.is_some() => Action::Omit,
        None => Action::Keep,
    });
    let mut copied: Vec<String> = Vec::new();
    for tag in &tags {
        match item_for(&f.media, tag) {
            Some(Media {
                choice: Choice::Copy { file },
                ..
            }) if tag.src.is_some() => {
                if !copied.iter().any(|c| c == file) {
                    copied.push(file.clone());
                }
            }
            None if tag.src.is_some() => missing.push(tag.src_decoded().unwrap_or_default()),
            _ => {}
        }
    }
    if checks == Checks::Index {
        return Ok(Capture {
            reference: f.reference,
            source: f.source,
            as_of: f.as_of,
            archive: f.archive,
            title: f.title,
            quote: f.quote,
            media: f.media,
            copied,
            html: String::new(),
            contents: String::new(),
        });
    }
    let unsafe_html = |d: Box<Diagnostic>| {
        bad(
            E_EX_UNSAFE,
            format!(
                "{who}: its stored HTML isn't sanitized for the excerpt profile: {}",
                d.message
            ),
        )
    };
    sanitize::assert_policy(&handled, &Profile::Excerpt).map_err(unsafe_html)?;
    if !missing.is_empty() {
        let list: Vec<String> = missing.iter().map(|s| format!("'{}'", shown(s))).collect();
        return Err(bad(
            E_EX_MEDIA,
            format!(
                "{who}: no media item (copy or omit) for {} (EX4)",
                list.join(", ")
            ),
        ));
    }
    // The canonical form: balanced, so it can't close the blockquote.
    let html = sanitize::sanitize(&handled, &Profile::Excerpt).map_err(unsafe_html)?;
    // The attribution around it must pass the profile too. The HTML is
    // already the profile's own output, which stays the same inside a
    // `blockquote` (flow content, `docs/dev/sanitizer.md`), so the wrapper
    // is checked alone: the passes over a large capture stay three, not
    // five (04 M9).
    sanitize::assert_policy(&figure_contents(&f, ""), &Profile::Excerpt).map_err(|d| {
        bad(
            E_EX_UNSAFE,
            format!(
                "{who}: its attribution doesn't pass the excerpt profile: {}",
                d.message
            ),
        )
    })?;
    let contents = figure_contents(&f, &html);
    Ok(Capture {
        reference: f.reference,
        source: f.source,
        as_of: f.as_of,
        archive: f.archive,
        title: f.title,
        quote: f.quote,
        media: f.media,
        copied,
        html,
        contents,
    })
}

/// An entry's captures: the valid ones by ID, and the IDs refused (EX1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Captures {
    /// Valid captures, by ID.
    valid: BTreeMap<String, Capture>,
    /// IDs defined but refused (E-EX-SYNTAX, E-EX-UNSAFE, E-EX-MEDIA).
    invalid: BTreeSet<String>,
}

impl Captures {
    /// Reads the `excerpts` part (spec §7.5). An absent or blank part has
    /// no captures. Returns them and one diagnostic per refused capture.
    pub fn from_toml(text: &str) -> (Self, Vec<Diagnostic>) {
        Self::read(text, Checks::Full)
    }

    /// [`Self::from_toml`] with only `checks` done.
    pub(crate) fn read(text: &str, checks: Checks) -> (Self, Vec<Diagnostic>) {
        let mut caps = Self::default();
        let mut diags = Vec::new();
        if text.trim().is_empty() {
            return (caps, diags);
        }
        let table: toml::Table = match toml::from_str(text) {
            Ok(t) => t,
            Err(e) => {
                diags.push(error(
                    E_EX_SYNTAX,
                    format!("the excerpts part is not valid TOML: {}", e.message()),
                ));
                return (caps, diags);
            }
        };
        for (id, value) in &table {
            match capture(id, value, checks) {
                Ok(c) => {
                    caps.valid.insert(id.clone(), c);
                }
                Err(d) => {
                    diags.push(*d);
                    caps.invalid.insert(id.clone());
                }
            }
        }
        (caps, diags)
    }

    /// Whether `id` is defined, validly or not (E-EX-MISSING doesn't apply).
    pub fn defines(&self, id: &str) -> bool {
        self.valid.contains_key(id) || self.invalid.contains(id)
    }

    /// The valid capture with this ID.
    pub fn get(&self, id: &str) -> Option<&Capture> {
        self.valid.get(id)
    }

    /// The valid captures, by ID.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Capture)> {
        self.valid.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Whether there is no valid capture.
    pub fn is_empty(&self) -> bool {
        self.valid.is_empty()
    }

    /// E-EX-MISSING if no capture has `id` (spec §2).
    pub fn missing(&self, id: &str) -> Option<Diagnostic> {
        (!self.defines(id)).then(|| {
            rc_error(
                E_EX_MISSING,
                format!("excerpt '{}' is not in the excerpts part", shown(id)),
            )
        })
    }

    /// W-EX-UNUSED for each valid capture not in `placed`, by ID (spec
    /// §7.5 "Placement").
    pub fn unused(&self, placed: &BTreeSet<&str>) -> Vec<Diagnostic> {
        self.valid
            .keys()
            .filter(|id| !placed.contains(id.as_str()))
            .map(|id| {
                Diagnostic::warning(
                    W_EX_UNUSED,
                    format!("excerpt '{id}' is stored but not placed in the body"),
                )
                .with_origin(Origin::RenderCore)
                .with_part(PART)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
