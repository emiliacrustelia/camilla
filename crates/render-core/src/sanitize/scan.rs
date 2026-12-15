//! A pre-scan that bounds what the parsers build before they build it
//! (04 M9; phase 09 decision D).
//!
//! html5ever's tokenizer collects a tag's attributes before the tree sees
//! the tag, and checks each new one against the ones before it, so one
//! tag with millions of attributes costs quadratic time and its memory is
//! spent before any cap in the tree applies. roxmltree checks duplicates
//! the same way. This scan reads the input once and refuses input with
//! too many tags or attributes before either parser runs.
//!
//! **It never counts less than a tokenizer reads.** Whether a `<` opens a
//! tag depends on state the scan can't know: a comment, raw text, an
//! attribute value, or foreign content where `<style>` is an ordinary
//! element. So the scan follows *every* `<` that could open a tag, at
//! once, with the tokenizer's own rules for the inside of a tag (names,
//! `=`, quoted and unquoted values, `/`, `>`). Each path ends at the `>`
//! that would end its tag. Paths that reach the same tag state on the
//! same byte have the same future, so they are merged, keeping the
//! larger attribute count and how many tags they stand for; at most one
//! path per state is live, so the scan stays linear. Any tag a tokenizer
//! really reads is one of the paths, so its attributes are counted, and
//! no quote inside a comment or raw text can hide the tags after it. The
//! cost is overcounting where a tokenizer reads text, which can only
//! refuse more. The rules are HTML's; for well-formed XML they read the
//! same attributes.

use super::{MAX_ATTR_NAME_BYTES, MAX_ATTRS_PER_TAG};

/// What the scan counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    /// Start tags, plus every attribute (on start and end tags).
    pub units: usize,
    /// The most attributes on one tag.
    pub max_attrs: usize,
    /// The longest attribute name, in bytes.
    pub max_name: usize,
}

fn tag_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b':' || b >= 0x80
}

fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

/// The tokenizer's states inside a tag (WHATWG HTML §13.2.5.8 to
/// §13.2.5.40, the tag states).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum St {
    /// After the `<` of `</`: the `/` comes next.
    EndOpen,
    TagName,
    BeforeName,
    Name,
    AfterName,
    BeforeValue,
    DoubleQuoted,
    SingleQuoted,
    Unquoted,
    AfterQuoted,
    SelfClosing,
}

const STATES: usize = 11;

impl St {
    fn index(self) -> usize {
        self as usize
    }
}

/// The state after byte `c`, or `None` where the tag ends; and whether
/// `c` starts a new attribute.
fn step(st: St, c: u8) -> (Option<St>, bool) {
    use St::*;
    match st {
        EndOpen => (Some(TagName), false),
        TagName => match c {
            c if space(c) => (Some(BeforeName), false),
            b'/' => (Some(SelfClosing), false),
            b'>' => (None, false),
            _ => (Some(TagName), false),
        },
        BeforeName => match c {
            c if space(c) => (Some(BeforeName), false),
            b'/' | b'>' => step(AfterName, c),
            // `=` here starts a name that begins with `=`.
            _ => (Some(Name), true),
        },
        Name => match c {
            c if space(c) => (Some(AfterName), false),
            b'/' | b'>' => step(AfterName, c),
            b'=' => (Some(BeforeValue), false),
            _ => (Some(Name), false),
        },
        AfterName => match c {
            c if space(c) => (Some(AfterName), false),
            b'/' => (Some(SelfClosing), false),
            b'=' => (Some(BeforeValue), false),
            b'>' => (None, false),
            _ => (Some(Name), true),
        },
        BeforeValue => match c {
            c if space(c) => (Some(BeforeValue), false),
            b'"' => (Some(DoubleQuoted), false),
            b'\'' => (Some(SingleQuoted), false),
            b'>' => (None, false),
            _ => (Some(Unquoted), false),
        },
        DoubleQuoted => match c {
            b'"' => (Some(AfterQuoted), false),
            _ => (Some(DoubleQuoted), false),
        },
        SingleQuoted => match c {
            b'\'' => (Some(AfterQuoted), false),
            _ => (Some(SingleQuoted), false),
        },
        Unquoted => match c {
            c if space(c) => (Some(BeforeName), false),
            b'>' => (None, false),
            _ => (Some(Unquoted), false),
        },
        AfterQuoted => match c {
            c if space(c) => (Some(BeforeName), false),
            b'/' => (Some(SelfClosing), false),
            b'>' => (None, false),
            _ => step(BeforeName, c),
        },
        SelfClosing => match c {
            b'>' => (None, false),
            _ => step(BeforeName, c),
        },
    }
}

/// The live paths, at most one per state: the most attributes any of
/// them has read so far, and how many tags the path stands for.
#[derive(Debug, Clone, Copy, Default)]
struct Path {
    attrs: usize,
    tags: usize,
    /// The length of the attribute name being read, in bytes.
    name: usize,
}

/// Counts tags and attributes; stops early once more than `stop` units,
/// more than [`MAX_ATTRS_PER_TAG`] attributes on one tag, or an attribute
/// name longer than [`MAX_ATTR_NAME_BYTES`] are counted.
pub(crate) fn count(input: &str, stop: usize) -> Counts {
    let b = input.as_bytes();
    let at = |i: usize| b.get(i).copied();
    let mut counts = Counts::default();
    let mut paths: [Option<Path>; STATES] = [None; STATES];
    let mut live = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        if live == 0 {
            // Outside every possible tag: jump to the next `<`.
            match b
                .get(i..)
                .and_then(|rest| rest.iter().position(|&c| c == b'<'))
            {
                Some(k) => i += k,
                None => break,
            }
        }
        let Some(c) = at(i) else { break };
        if live > 0 {
            let mut next: [Option<Path>; STATES] = [None; STATES];
            for (s, slot) in ALL.iter().zip(paths.iter()) {
                let Some(mut p) = *slot else { continue };
                let (to, starts) = step(*s, c);
                if starts {
                    p.attrs = p.attrs.saturating_add(1);
                    p.name = 1;
                    counts.units = counts.units.saturating_add(p.tags);
                    counts.max_attrs = counts.max_attrs.max(p.attrs);
                } else if *s == St::Name && to == Some(St::Name) {
                    p.name = p.name.saturating_add(1);
                }
                counts.max_name = counts.max_name.max(p.name);
                if let Some(to) = to
                    && let Some(n) = next.get_mut(to.index())
                {
                    *n = Some(match *n {
                        Some(q) => Path {
                            attrs: q.attrs.max(p.attrs),
                            tags: q.tags.saturating_add(p.tags),
                            name: q.name.max(p.name),
                        },
                        None => p,
                    });
                }
            }
            paths = next;
        }
        // A `<` that could open a tag starts a path: at the tag name, or
        // before the `/` of an end tag (no node, but the tokenizer still
        // collects and checks its attributes).
        if c == b'<' {
            let start = at(i + 1).is_some_and(tag_name_start);
            let end = at(i + 1) == Some(b'/') && at(i + 2).is_some_and(tag_name_start);
            let state = if start {
                counts.units = counts.units.saturating_add(1);
                Some(St::TagName)
            } else if end {
                Some(St::EndOpen)
            } else {
                None
            };
            if let Some(slot) = state.and_then(|st| paths.get_mut(st.index())) {
                *slot = Some(match *slot {
                    Some(q) => Path {
                        tags: q.tags.saturating_add(1),
                        ..q
                    },
                    None => Path {
                        attrs: 0,
                        tags: 1,
                        name: 0,
                    },
                });
            }
        }
        live = paths.iter().filter(|p| p.is_some()).count();
        if counts.units > stop
            || counts.max_attrs > MAX_ATTRS_PER_TAG
            || counts.max_name > MAX_ATTR_NAME_BYTES
        {
            return counts;
        }
        i += 1;
    }
    counts
}

const ALL: [St; STATES] = [
    St::EndOpen,
    St::TagName,
    St::BeforeName,
    St::Name,
    St::AfterName,
    St::BeforeValue,
    St::DoubleQuoted,
    St::SingleQuoted,
    St::Unquoted,
    St::AfterQuoted,
    St::SelfClosing,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// (units, most attributes on one tag)
    fn c(s: &str) -> (usize, usize) {
        let k = count(s, usize::MAX);
        (k.units, k.max_attrs)
    }

    #[test]
    fn m9_counts_tags_and_attributes_as_tokenizers_find_them() {
        assert_eq!(c("text only"), (0, 0));
        assert_eq!(c("<p>a</p>"), (1, 0));
        assert_eq!(c("<a href=x title='y z' hidden>"), (4, 3));
        assert_eq!(c("<b a=\"x\"b c=d/e>"), (4, 3));
        assert_eq!(c("<b =a>"), (2, 1));
        assert_eq!(c("</b x y>"), (2, 2));
        assert_eq!(c("a < b <3 <!-- <? "), (0, 0));
        assert_eq!(c("<svg:rect x='1'/><_a b>"), (4, 1));
        assert_eq!(c("<b a=\"unterminated"), (2, 1));
        assert_eq!(c("<g a0=\"\" a1=\"\"/>"), (3, 2));
        assert_eq!(c("<b a / c>"), (3, 2));
    }

    /// A quote that a tokenizer reads as text (in a comment, raw text or
    /// an attribute value) can't hide the tags after it (04 M9; phase 09
    /// security review).
    #[test]
    fn m9_quotes_in_text_hide_no_tags() {
        let attrs = |n: usize| (0..n).map(|i| format!(" a{i}")).collect::<String>();
        for prefix in [
            "<style><x a=\"</style>",
            "<!-- <x a=' -->",
            "<textarea><x a=\"</textarea>",
            "<p title='<x a=\"'>",
            "<script>if (a <b && c == \"</script>",
        ] {
            let input = format!("{prefix}<b{}>", attrs(1_001));
            assert!(
                count(&input, usize::MAX).max_attrs > MAX_ATTRS_PER_TAG,
                "{prefix}"
            );
        }
    }

    /// Overlapping paths are merged, so the scan stays linear: here every
    /// `<` starts a path inside the same name.
    #[test]
    fn m9_overlapping_paths_stay_linear() {
        let input = "<x".repeat(500_000);
        let k = count(&input, usize::MAX);
        assert_eq!(k.units, 500_000);
        assert_eq!(k.max_attrs, 0);
    }

    /// The duplicate checks compare names, so long names make them slower
    /// (phase 09 security re-review); the longest name is counted.
    #[test]
    fn m9_counts_the_longest_attribute_name() {
        assert_eq!(count("<b abc=1 de>", usize::MAX).max_name, 3);
        assert_eq!(
            count("<b a=\"xxxxxx\" b='yyyyyyy'>", usize::MAX).max_name,
            1
        );
        let long = format!("<!-- <x {} -->", "n".repeat(300));
        assert_eq!(count(&long, usize::MAX).max_name, MAX_ATTR_NAME_BYTES + 1);
    }

    #[test]
    fn m9_count_stops_at_the_limit() {
        let many = format!("<b{}>", " a".repeat(100));
        assert!(count(&many, 10).units <= 11);
        let one_tag = format!("<b{}>", " a".repeat(5_000));
        assert_eq!(count(&one_tag, usize::MAX).max_attrs, MAX_ATTRS_PER_TAG + 1);
    }
}
