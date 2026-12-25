//! Changes one top-level key of an entry's front matter and leaves every
//! other byte as it is (D7: the raw front matter is the source of truth;
//! DEC-35, 01 §5.1).
//!
//! A move, Unpublish and Restore change `draft`, `aliases` and `image` in a
//! file the author may have written by hand, so comments, key order and
//! spacing stay. The result is read back before it is returned: if anything
//! but the one key would change, the edit is refused.

use std::ops::Range;

use toml::de::{DeTable, DeValue};
use toml::{Table, Value};

use crate::entry::EntryPath;
use crate::toml_util::{describe_error, push_key_value, push_value};

/// Why front matter can't be edited in place.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HeaderEditError {
    /// The front matter isn't valid TOML.
    #[error("front matter is not valid TOML: {0}")]
    Toml(String),
    /// The key is a table (`[key]` or `key.sub = …`), not `key = value`.
    #[error("the header field '{0}' is a table and can't be changed in place")]
    Table(String),
}

/// Sets `draft = true`, or removes the key (DEC-35, 02 J5).
pub fn set_draft(front_matter: &str, draft: bool) -> Result<String, HeaderEditError> {
    let value = draft.then_some(Value::Boolean(true));
    set_key(front_matter, "draft", value.as_ref())
}

/// Sets `aliases`, oldest first (DEC-35, spec §7.6); an empty list removes
/// the key.
pub fn set_aliases(front_matter: &str, aliases: &[EntryPath]) -> Result<String, HeaderEditError> {
    let list = aliases
        .iter()
        .map(|a| Value::String(a.as_str().to_owned()))
        .collect();
    let value = (!aliases.is_empty()).then_some(Value::Array(list));
    set_key(front_matter, "aliases", value.as_ref())
}

/// Sets `image`, for a picture that got another name (DEC-35, 01 §5.1).
pub fn set_image(front_matter: &str, image: &str) -> Result<String, HeaderEditError> {
    set_key(
        front_matter,
        "image",
        Some(&Value::String(image.to_owned())),
    )
}

/// Sets the top-level `key` to `value`, or removes it with `None`. A key
/// that is there is replaced where it stands; a new one goes after the last
/// `key = value` line before the first table.
fn set_key(src: &str, key: &str, value: Option<&Value>) -> Result<String, HeaderEditError> {
    let toml_error = |e: toml::de::Error| HeaderEditError::Toml(describe_error(src, &e));
    let before: Table = toml::from_str(src).map_err(toml_error)?;
    let doc = DeTable::parse(src).map_err(toml_error)?;
    // `key = value` lines: where the key and the value stand. Table headers
    // and dotted keys have no `=` between the two spans.
    let assigned = |k: &Range<usize>, v: &Range<usize>| {
        src.get(k.end..v.start).is_some_and(|t| t.trim() == "=")
    };
    let mut here = None;
    let mut last = None;
    for (k, v) in doc.get_ref() {
        let (ks, vs) = (k.span(), v.span());
        let is_key = k.get_ref() == key;
        if !assigned(&ks, &vs) {
            if is_key {
                return Err(HeaderEditError::Table(key.to_owned()));
            }
            continue;
        }
        if is_key {
            if matches!(v.get_ref(), DeValue::Table(_)) {
                return Err(HeaderEditError::Table(key.to_owned()));
            }
            here = Some((ks.start, vs.clone()));
        }
        last = last.max(Some(vs.end));
    }
    let line_end = |at: usize| {
        src.get(at..)
            .and_then(|t| t.find('\n'))
            .map_or(src.len(), |n| at + n + 1)
    };
    let (range, text) = match (here, value) {
        (Some((_, span)), Some(value)) => {
            let mut text = String::new();
            push_value(&mut text, value);
            (span, text)
        }
        (Some((start, span)), None) => {
            let from = src
                .get(..start)
                .and_then(|t| t.rfind('\n'))
                .map_or(0, |n| n + 1);
            (from..line_end(span.end), String::new())
        }
        (None, Some(value)) => {
            let at = last.map_or(0, line_end);
            let newline = if src.contains("\r\n") { "\r\n" } else { "\n" };
            let mut text = String::new();
            push_key_value(&mut text, key, value);
            text.truncate(text.trim_end_matches('\n').len());
            // Without a final line feed the new line starts with one.
            let joined = at > 0 && !src.get(..at).is_some_and(|t| t.ends_with('\n'));
            let text = if joined {
                format!("{newline}{text}")
            } else {
                format!("{text}{newline}")
            };
            (at..at, text)
        }
        (None, None) => return Ok(src.to_owned()),
    };
    let mut out = String::with_capacity(src.len() + text.len());
    out.push_str(src.get(..range.start).unwrap_or_default());
    out.push_str(&text);
    out.push_str(src.get(range.end..).unwrap_or_default());

    // Read back: only `key` may have changed.
    let mut wanted = before;
    match value {
        Some(v) => drop(wanted.insert(key.to_owned(), v.clone())),
        None => drop(wanted.remove(key)),
    }
    match toml::from_str::<Table>(&out) {
        // `Debug`, since NaN never equals itself.
        Ok(after) if format!("{after:?}") == format!("{wanted:?}") => Ok(out),
        Ok(_) => Err(HeaderEditError::Table(key.to_owned())),
        Err(e) => Err(HeaderEditError::Toml(describe_error(&out, &e))),
    }
}
