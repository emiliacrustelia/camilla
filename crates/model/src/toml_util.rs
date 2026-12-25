//! Small TOML helpers shared by the header, manifest, lock and config types:
//! error messages with a line and column, and an infallible, deterministic
//! writer for keys and values (no `unwrap` inside, unlike `toml::Value`'s
//! `Display`).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Range;

use toml::Value;

/// The parser's message plus `(line L, column C)` when the error has a span.
pub(crate) fn describe_error(src: &str, err: &toml::de::Error) -> String {
    let message = err.message().trim_end();
    match err.span() {
        Some(span) => {
            let (line, column) = line_column(src, span.start);
            format!("{message} (line {line}, column {column})")
        }
        None => message.to_owned(),
    }
}

/// 1-based line and column (in characters) of byte `offset` in `src`.
fn line_column(src: &str, offset: usize) -> (usize, usize) {
    let mut end = offset.min(src.len());
    while !src.is_char_boundary(end) {
        end -= 1;
    }
    let before = src.get(..end).unwrap_or_default();
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}

/// `src` with the strings at these spans replaced by their new names, where
/// they have one. Every other byte stays.
pub(crate) fn rename_strings(
    src: &str,
    mut found: Vec<(Range<usize>, String)>,
    names: &BTreeMap<String, String>,
) -> String {
    found.sort_by_key(|(span, _)| span.start);
    let mut out = String::with_capacity(src.len());
    let mut done = 0;
    for (span, old) in found {
        if let Some(new) = names.get(&old) {
            out.push_str(src.get(done..span.start).unwrap_or_default());
            push_basic_string(&mut out, new);
            done = span.end;
        }
    }
    out.push_str(src.get(done..).unwrap_or_default());
    out
}

/// Appends `key = value\n`.
pub(crate) fn push_key_value(out: &mut String, key: &str, value: &Value) {
    push_key(out, key);
    out.push_str(" = ");
    push_value(out, value);
    out.push('\n');
}

/// Appends a key: bare when it is `[A-Za-z0-9_-]+`, else a basic string.
pub(crate) fn push_key(out: &mut String, key: &str) {
    let bare = !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if bare {
        out.push_str(key);
    } else {
        push_basic_string(out, key);
    }
}

/// Appends a one-line basic string with every character TOML forbids
/// escaped.
pub(crate) fn push_basic_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c.is_ascii_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Appends a value in inline form (arrays and inline tables on one line).
pub(crate) fn push_value(out: &mut String, value: &Value) {
    match value {
        Value::String(s) => push_basic_string(out, s),
        Value::Integer(i) => {
            let _ = write!(out, "{i}");
        }
        Value::Float(f) => push_float(out, *f),
        Value::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Datetime(dt) => {
            let _ = write!(out, "{dt}");
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                push_value(out, item);
            }
            out.push(']');
        }
        Value::Table(table) => {
            if table.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{ ");
            for (i, (k, v)) in table.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                push_key(out, k);
                out.push_str(" = ");
                push_value(out, v);
            }
            out.push_str(" }");
        }
    }
}

/// TOML float syntax: `nan`, `inf`, `-0.0`, and a `.0` on whole numbers.
/// Rust's `Display` gives the shortest text that parses back to the same
/// value, so finite floats round-trip exactly.
fn push_float(out: &mut String, f: f64) {
    let sign = if f.is_sign_negative() { "-" } else { "" };
    if f.is_nan() {
        out.push_str(sign);
        out.push_str("nan");
    } else if f.is_infinite() {
        out.push_str(sign);
        out.push_str("inf");
    } else if f.fract() == 0.0 {
        let _ = write!(out, "{f}.0");
    } else {
        let _ = write!(out, "{f}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_column_counts_characters() {
        assert_eq!(line_column("a = 1\nbé = x", 10), (2, 4));
        assert_eq!(line_column("é", 1), (1, 1));
        assert_eq!(line_column("", 9), (1, 1));
    }

    #[test]
    fn floats_and_strings_parse_back() {
        for f in [
            0.0,
            -0.0,
            1.0,
            -2.5,
            1e300,
            5e-324,
            f64::MAX,
            f64::MIN_POSITIVE,
        ] {
            let mut out = String::from("x = ");
            push_float(&mut out, f);
            let table: toml::Table = out.parse().unwrap();
            assert_eq!(table["x"].as_float().map(f64::to_bits), Some(f.to_bits()));
        }
        let s = "q\"b\\s\u{0}\u{1f}\u{7f}\t\n\r\u{8}\u{c}é";
        let mut out = String::from("x = ");
        push_basic_string(&mut out, s);
        let table: toml::Table = out.parse().unwrap();
        assert_eq!(table["x"].as_str(), Some(s));
    }
}
