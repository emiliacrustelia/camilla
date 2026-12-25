//! The local files of an entry's stored excerpts (spec §7.5): the `file` of
//! each `copy` item in the `excerpts` part. They move with the entry
//! (DEC-35, 01 §5.1).

use std::collections::BTreeMap;
use std::ops::Range;

use toml::de::{DeTable, DeValue};
use toml::{Table, Value};

use crate::header_edit::HeaderEditError;
use crate::toml_util::{describe_error, push_value};

/// Each `copy` item's `file`: its span and text.
fn items(excerpts: &str) -> Result<Vec<(Range<usize>, String)>, HeaderEditError> {
    let doc = DeTable::parse(excerpts)
        .map_err(|e| HeaderEditError::Toml(describe_error(excerpts, &e)))?;
    let mut out = Vec::new();
    for (_, capture) in doc.get_ref() {
        let DeValue::Table(capture) = capture.get_ref() else {
            continue;
        };
        let Some(DeValue::Array(media)) = capture.get("media").map(|m| m.get_ref()) else {
            continue;
        };
        for item in media {
            let DeValue::Table(item) = item.get_ref() else {
                continue;
            };
            let text = |key: &str| match item.get(key) {
                Some(v) => match v.get_ref() {
                    DeValue::String(s) => Some((v.span(), s.to_string())),
                    _ => None,
                },
                None => None,
            };
            if text("choice").is_some_and(|(_, c)| c == "copy")
                && let Some(file) = text("file")
            {
                out.push(file);
            }
        }
    }
    Ok(out)
}

/// The files of the `excerpts` part's `copy` items, in order.
pub fn read(excerpts: &str) -> Result<Vec<String>, HeaderEditError> {
    Ok(items(excerpts)?.into_iter().map(|(_, f)| f).collect())
}

/// Gives the files in `names` their new names and leaves every other byte.
/// The result is read back: if anything else would change, it is refused.
pub fn rename(excerpts: &str, names: &BTreeMap<String, String>) -> Result<String, HeaderEditError> {
    let mut out = excerpts.to_owned();
    let mut found = items(excerpts)?;
    // From the end, so the spans before stay right.
    found.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    for (span, file) in found {
        let Some(new) = names.get(&file) else {
            continue;
        };
        let mut text = String::new();
        push_value(&mut text, &Value::String(new.clone()));
        out.replace_range(span, &text);
    }
    let table = |s: &str| {
        toml::from_str::<Table>(s).map_err(|e| HeaderEditError::Toml(describe_error(s, &e)))
    };
    let mut wanted = table(excerpts)?;
    for (_, capture) in &mut wanted {
        let media = capture.get_mut("media").and_then(Value::as_array_mut);
        for item in media.into_iter().flatten() {
            if item.get("choice").and_then(Value::as_str) == Some("copy")
                && let Some(Value::String(file)) = item.get_mut("file")
                && let Some(new) = names.get(file)
            {
                file.clone_from(new);
            }
        }
    }
    if format!("{:?}", table(&out)?) == format!("{wanted:?}") {
        Ok(out)
    } else {
        Err(HeaderEditError::Table("media".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "# mine\n[q1]\nref = \"ex:q1\"\nhtml = '''<img src=\"a.png\">'''\n\
                       [[q1.media]]\nsrc = \"https://example.org/a.png\"\nchoice = \"copy\"\n\
                       file = 'a.png'  # a\n[[q1.media]]\nsrc = \"b\"\nchoice = \"omit\"\n\
                       file = \"a.png\"\n\n[q2]\nmedia = [{src = \"c\", choice = \"copy\", \
                       file = \"img/c.png\"}, {src = \"a\", choice = \"copy\", file = \"a.png\"}]\n";

    /// Spec §7.5, DEC-35: `copy` items only, wherever they stand.
    #[test]
    fn dec35_excerpt_files_are_found() {
        assert_eq!(read(TWO).unwrap(), ["a.png", "img/c.png", "a.png"]);
        assert!(read("").unwrap().is_empty());
        assert!(read("[q1]\nmedia = 1\n").unwrap().is_empty());
        assert!(read("[q1").is_err());
    }

    /// DEC-35: a renamed file changes in every `copy` item, and no other
    /// byte does.
    #[test]
    fn dec35_excerpt_files_are_renamed_in_place() {
        let names = BTreeMap::from([("a.png".to_owned(), "a-2.png".to_owned())]);
        let want = TWO
            .replace("file = 'a.png'", "file = \"a-2.png\"")
            .replace("\"copy\", file = \"a.png\"", "\"copy\", file = \"a-2.png\"");
        assert_eq!(rename(TWO, &names).unwrap(), want);
        assert_eq!(rename(TWO, &BTreeMap::new()).unwrap(), TWO);
    }
}
