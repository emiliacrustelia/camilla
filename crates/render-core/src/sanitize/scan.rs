//! A pre-scan that bounds what the parsers build before they build it
//! (04 M9; phase 09 decision D).
//!
//! html5ever's tokenizer collects a tag's attributes before the tree sees
//! the tag, and checks each new one against the ones before it, so one
//! tag with millions of attributes costs quadratic time and its memory is
//! spent before any cap in the tree applies. roxmltree checks duplicates
//! the same way. This scan reads the input once, counts tags and
//! attributes the way the tokenizers find them, and refuses input with
//! too many before either parser runs.
//!
//! It overcounts where the real tokenizers wouldn't look (text inside
//! `<script>`, comments): that can only refuse more, never less.

/// What the scan counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    /// Start tags, plus every attribute (on start and end tags).
    pub units: usize,
    /// The most attributes on one tag.
    pub max_attrs: usize,
}

fn tag_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b':' || b >= 0x80
}

fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

/// Counts tags and attributes; stops early once `stop` units are
/// counted.
pub(crate) fn count(input: &str, stop: usize) -> Counts {
    let b = input.as_bytes();
    let at = |i: usize| b.get(i).copied();
    let mut counts = Counts::default();
    let mut i = 0;
    while i < b.len() {
        if at(i) != Some(b'<') {
            i += 1;
            continue;
        }
        let end_tag = at(i + 1) == Some(b'/');
        let name = if end_tag { i + 2 } else { i + 1 };
        if !at(name).is_some_and(tag_name_start) {
            i += 1;
            continue;
        }
        // An end tag makes no node, but the tokenizer still collects (and
        // checks) its attributes.
        if !end_tag {
            counts.units += 1;
        }
        i = name;
        while at(i).is_some_and(|c| !space(c) && c != b'/' && c != b'>') {
            i += 1;
        }
        let mut attrs = 0usize;
        loop {
            while at(i).is_some_and(|c| space(c) || c == b'/') {
                i += 1;
            }
            match at(i) {
                None => break,
                Some(b'>') => {
                    i += 1;
                    break;
                }
                Some(_) => {}
            }
            attrs += 1;
            counts.units += 1;
            if counts.units > stop {
                counts.max_attrs = counts.max_attrs.max(attrs);
                return counts;
            }
            // The name runs to a space, `/`, `>` or `=` (its first
            // character may be `=`).
            i += 1;
            while at(i).is_some_and(|c| !space(c) && !matches!(c, b'/' | b'>' | b'=')) {
                i += 1;
            }
            while at(i).is_some_and(space) {
                i += 1;
            }
            if at(i) != Some(b'=') {
                continue;
            }
            i += 1;
            while at(i).is_some_and(space) {
                i += 1;
            }
            match at(i) {
                Some(q @ (b'"' | b'\'')) => {
                    i += 1;
                    while at(i).is_some_and(|c| c != q) {
                        i += 1;
                    }
                    i += 1;
                }
                _ => {
                    while at(i).is_some_and(|c| !space(c) && c != b'>') {
                        i += 1;
                    }
                }
            }
        }
        counts.max_attrs = counts.max_attrs.max(attrs);
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m9_counts_tags_and_attributes_as_tokenizers_find_them() {
        // (units, most attributes on one tag)
        let c = |s: &str| {
            let k = count(s, usize::MAX);
            (k.units, k.max_attrs)
        };
        assert_eq!(c("text only"), (0, 0));
        assert_eq!(c("<p>a</p>"), (1, 0));
        assert_eq!(c("<a href=x title='y z' hidden>"), (4, 3));
        assert_eq!(c("<b a=\"x\"b c=d/e>"), (4, 3));
        assert_eq!(c("<b =a>"), (2, 1));
        assert_eq!(c("</b x y>"), (2, 2));
        assert_eq!(c("a < b <3 <!-- <? "), (0, 0));
        assert_eq!(c("<svg:rect x='1'/><_a b>"), (4, 1));
        assert_eq!(c("<b a=\"unterminated"), (2, 1));
    }

    #[test]
    fn m9_count_stops_at_the_limit() {
        let many = format!("<b{}>", " a".repeat(100));
        assert!(count(&many, 10).units <= 11);
    }
}
