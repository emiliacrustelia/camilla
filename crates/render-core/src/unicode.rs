//! Character classes as the reference checker sees them (phase 06 decision 2,
//! 2026-12-13): "whitespace" and "digit" in the spec §1.8 `$` rules, and
//! "blank line" in the envelope, are Python's `str.isspace()` and
//! `str.isdigit()`, not Rust's `char::is_whitespace` or `is_ascii_digit`.
//! So `$y$²` is not math (`²` is a digit) and NBSP is whitespace.
//!
//! The tables come from `scripts/gen-unicode-tables.py` (see the header of
//! `unicode_tables.rs` for the command and the Unicode version).

use crate::unicode_tables::{PY_ISDIGIT, PY_ISSPACE};

fn in_table(table: &[(u32, u32)], c: char) -> bool {
    let cp = u32::from(c);
    let i = table.partition_point(|&(_, hi)| hi < cp);
    table.get(i).is_some_and(|&(lo, _)| lo <= cp)
}

/// Python's `str.isspace()` for one character.
pub fn is_py_space(c: char) -> bool {
    in_table(PY_ISSPACE, c)
}

/// Python's `str.isdigit()` for one character (so `²` and `٣` are digits).
pub fn is_py_digit(c: char) -> bool {
    in_table(PY_ISDIGIT, c)
}

/// Python's `not s.strip()`: the string is empty or all whitespace.
pub fn is_py_blank(s: &str) -> bool {
    s.chars().all(is_py_space)
}

/// Python's `s.strip()`.
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(is_py_space)
}

/// The Unicode version the tables were generated from.
pub fn unidata_version() -> &'static str {
    crate::unicode_tables::UNIDATA_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision2_known_whitespace_code_points() {
        for c in [
            '\t', '\n', '\u{b}', '\u{c}', '\r', '\u{1c}', '\u{1f}', ' ', '\u{85}', '\u{a0}',
            '\u{1680}', '\u{2000}', '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}',
            '\u{3000}',
        ] {
            assert!(is_py_space(c), "{c:?} is whitespace for Python");
        }
        for c in [
            'a', '$', '\u{0}', '\u{200b}', '\u{feff}', '\u{180e}', '\u{1b}',
        ] {
            assert!(!is_py_space(c), "{c:?} is not whitespace for Python");
        }
    }

    #[test]
    fn decision2_known_digit_code_points() {
        // Superscripts and other numeric-type Digit characters count, as in
        // Python's str.isdigit(); fractions and Roman numerals don't.
        for c in [
            '0', '9', '\u{b2}', '\u{b3}', '\u{b9}', '\u{660}', '\u{2460}', '\u{ff11}',
        ] {
            assert!(is_py_digit(c), "{c:?} is a digit for Python");
        }
        for c in ['a', '\u{bd}', '\u{2160}', '\u{3007}', '.', '-'] {
            assert!(!is_py_digit(c), "{c:?} is not a digit for Python");
        }
    }

    #[test]
    fn decision2_tables_are_sorted_and_disjoint() {
        for table in [PY_ISSPACE, PY_ISDIGIT] {
            let mut prev: Option<u32> = None;
            for &(lo, hi) in table {
                assert!(lo <= hi);
                if let Some(p) = prev {
                    assert!(p < lo, "ranges overlap or are unsorted");
                }
                prev = Some(hi);
            }
        }
        assert_eq!(unidata_version(), "14.0.0");
    }

    #[test]
    fn decision6_blank_and_strip() {
        assert!(is_py_blank(""));
        assert!(is_py_blank(" \t\u{a0}\u{3000}"));
        assert!(!is_py_blank(" x "));
        assert_eq!(py_strip("\u{a0} x \t"), "x");
    }
}
