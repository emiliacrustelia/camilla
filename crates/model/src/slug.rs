//! An address made from a title (R4, DEC-35; 01 §3.5).

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::{decompose_canonical, is_combining_mark};

use crate::entry::{EntryPath, MAX_ENTRY_PATH_BYTES, is_address_letter};

/// The characters left out of an address rather than replaced: the
/// apostrophes people type, and the letters used as one (`ʼ`, `ʻ`).
const APOSTROPHES: [char; 9] = [
    '\'', '\u{2018}', '\u{2019}', '\u{201b}', '\u{2bb}', '\u{2bc}', '\u{2032}', '\u{ff07}', '`',
];

/// Whether `c` is a letter of the Latin script, whose accents an address
/// leaves out: Basic Latin to Latin Extended-B and Latin Extended
/// Additional. Other scripts keep their marks, which are part of the word
/// (`й`, `が`, `की`).
fn is_latin(c: char) -> bool {
    c.is_alphabetic() && matches!(c, '\0'..='\u{24f}' | '\u{1e00}'..='\u{1eff}')
}

/// `title` as one address segment: lowercase, without the accents of Latin
/// letters and without apostrophes, every run of other characters as one
/// `-`, none at the ends. Empty when the title has no letter or digit an
/// address can hold.
fn segment(title: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    // Whether the last letter was Latin, so its marks are left out; `None`
    // at the start and after a gap, where a mark has no letter.
    let mut latin = None;
    let lower = title.to_lowercase();
    for c in lower.nfc() {
        if APOSTROPHES.contains(&c) {
            continue;
        }
        if is_combining_mark(c) {
            if latin == Some(false) && !gap {
                out.push(c);
            }
            continue;
        }
        let mut base = c;
        if is_latin(c) {
            let mut first = None;
            decompose_canonical(c, |d| {
                first.get_or_insert(d);
            });
            base = first.unwrap_or(c);
        }
        if !base.is_ascii_digit() && !is_address_letter(base) {
            gap = true;
            latin = None;
            continue;
        }
        if gap && !out.is_empty() {
            out.push('-');
        }
        gap = false;
        latin = Some(is_latin(base));
        out.push(base);
    }
    out.nfc().collect()
}

/// The largest number [`EntryPath::from_title`] tries: a bound on its work
/// (04 M9), far more than entries of one title.
const MAX_NUMBER: u32 = 100_000;

/// At most `max` bytes of `s`, cut between words if it has several.
fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    let (kept, rest) = s.split_at(end);
    let kept = match kept.rfind('-') {
        Some(at) if !rest.starts_with('-') => kept.split_at(at).0,
        _ => kept,
    };
    kept.trim_end_matches('-')
}

impl EntryPath {
    /// The first address made from `title` (plain text) that is a valid
    /// entry path and for which `taken` is false: the title in lowercase,
    /// without accents and apostrophes, other characters as `-`, and with
    /// `-2`, `-3` and so on added when needed (R4, DEC-35). `None` for a
    /// title without a letter or digit an address can hold, or when the
    /// first 100,000 are taken.
    pub fn from_title(title: &str, taken: impl Fn(&EntryPath) -> bool) -> Option<Self> {
        let base = segment(title);
        if base.is_empty() {
            return None;
        }
        (1..=MAX_NUMBER)
            .map(|n| {
                let number = if n == 1 {
                    String::new()
                } else {
                    format!("-{n}")
                };
                let words = cut(&base, MAX_ENTRY_PATH_BYTES - number.len());
                format!("{words}{number}")
            })
            // A reserved name (`index`, `con`) is free with a number.
            .filter_map(|s| Self::parse(&s).ok())
            .find(|p| !taken(p))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn slug(title: &str) -> Option<String> {
        EntryPath::from_title(title, |_| false).map(String::from)
    }

    /// R4, DEC-35: lowercase, accents of Latin letters and apostrophes
    /// dropped, other characters as one `-`.
    #[test]
    fn dec35_suggest_from_latin_titles() {
        for (title, want) in [
            ("On Margins", "on-margins"),
            ("  A week, without maps!  ", "a-week-without-maps"),
            ("Café Crème à Zürich", "cafe-creme-a-zurich"),
            ("Cafe\u{301}", "cafe"),
            ("Tiếng Việt", "tieng-viet"),
            ("İstanbul", "istanbul"),
            (
                "Don't, don\u{2019}t, rock \u{2018}n\u{2019} roll",
                "dont-dont-rock-n-roll",
            ),
            (
                "2025: Year-End Pictures (part 1/2)",
                "2025-year-end-pictures-part-1-2",
            ),
            ("snake_case --- and...dots", "snake-case-and-dots"),
            ("Straße, Ærø", "straße-ærø"),
        ] {
            assert_eq!(slug(title).as_deref(), Some(want), "{title}");
        }
    }

    /// R4, DEC-20 D3: other scripts keep their letters and marks.
    #[test]
    fn dec35_suggest_keeps_other_scripts() {
        for (title, want) in [
            ("Мой йогурт", "мой-йогурт"),
            ("がっこう 2", "がっこう-2"),
            ("Οδός", "οδός"),
            ("地図のない一週間", "地図のない一週間"),
            ("मेरी किताब", "मेरी-किताब"),
        ] {
            assert_eq!(slug(title).as_deref(), Some(want), "{title}");
        }
    }

    /// DEC-35: a title without usable characters gives none.
    #[test]
    fn dec35_suggest_nothing_from_an_empty_title() {
        for title in ["", "  ", "?!", "\u{2019}", "\u{301}", "🎉", "²"] {
            assert_eq!(slug(title), None, "{title:?}");
        }
    }

    /// DEC-35, DEC-20 D3: a number is added when the address is taken or
    /// reserved.
    #[test]
    fn dec35_suggest_adds_a_number() {
        let taken = ["maps", "maps-2"];
        let got = EntryPath::from_title("Maps", |p| taken.contains(&p.as_str()));
        assert_eq!(got.unwrap().as_str(), "maps-3");
        assert_eq!(slug("Index").as_deref(), Some("index-2"));
        assert_eq!(slug("Shared").as_deref(), Some("shared-2"));
        assert_eq!(slug("CON").as_deref(), Some("con-2"));
    }

    /// DEC-20 D3: at most 200 bytes, number included, cut between words.
    #[test]
    fn dec35_suggest_fits_200_bytes() {
        let long = "word ".repeat(80);
        let got = slug(&long).unwrap();
        assert_eq!(got, "word-".repeat(40).trim_end_matches('-'));
        let taken = got.clone();
        let next = EntryPath::from_title(&long, |p| p.as_str() == taken).unwrap();
        assert_eq!(next.as_str(), format!("{}2", "word-".repeat(39)));
        // One word, cut at a character boundary.
        let got = slug(&"か".repeat(100)).unwrap();
        assert_eq!(got, "か".repeat(66));
    }

    proptest! {
        /// DEC-35: a suggestion is a valid path, never a taken one, and the
        /// same from its own text.
        #[test]
        fn dec35_suggest_is_always_valid(title in "\\PC{0,120}", n in 0usize..5) {
            let mut taken: Vec<String> = Vec::new();
            for _ in 0..n {
                let Some(p) = EntryPath::from_title(&title, |p| taken.contains(&p.as_str().to_owned()))
                else { break };
                prop_assert!(!taken.contains(&p.as_str().to_owned()));
                prop_assert!(p.as_str().len() <= MAX_ENTRY_PATH_BYTES);
                if taken.is_empty() {
                    prop_assert_eq!(slug(p.as_str()), Some(p.as_str().to_owned()));
                }
                taken.push(p.into());
            }
        }
    }
}
