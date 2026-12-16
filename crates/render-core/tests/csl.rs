#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! CSL golden tests (phase 10 decision B: our own inputs, not the CSL test
//! suite; spec §5.8, §7.3, §7.4; B4–B6; DEC-15, DEC-16): the exact text
//! Hayagriva 0.10.1 gives with the archived APA 7 and CMOS 18
//! notes-bibliography styles, through render-core's HTML walk.
//!
//! A golden `NAME` in `tests/golden/csl/` has:
//!
//! - `NAME.refs.toml`: a `references` part (spec §7.4 TOML);
//! - `NAME.apa.cites` and/or `NAME.chicago.cites`: the clusters sent to
//!   that style, one per line, in the citation syntax (spec §7.3), e.g.
//!   `![p. 45](cite:smith2020) ![](cite:doe2021)`. Locators are normalized
//!   as in an entry. In Chicago, cluster k is note k. `#` lines are notes
//!   for the reader and are copied to the output;
//! - `NAME.apa.out.txt` and/or `NAME.chicago.out.txt`: each cluster's HTML
//!   and its pieces (glue and members), then the bibliography in the
//!   style's order. `UPDATE_GOLDEN=1` rewrites them; review the diff, and
//!   check every string by hand against APA 7 or CMOS 18.
//!
//! Where Hayagriva departs from the manual, the golden pins what it does
//! and says so in a `# QUIRK: …` line: in the `.cites` file above a
//! cluster, or in `NAME.refs.toml` above an item as `# QUIRK (APA): …` or
//! `# QUIRK (Chicago): …`, which the output copies above that item's
//! bibliography entry. render-core doesn't patch Hayagriva's text.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use render_core::CitationStyle;
use render_core::cite::{FormatOutput, Piece, format_toml, normalized_locator};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/csl")
}

/// The styles a golden may have, by their file-name tag.
const STYLES: [(&str, CitationStyle); 2] = [
    ("apa", CitationStyle::Apa),
    ("chicago", CitationStyle::Chicago),
];

/// The `# QUIRK` tag of each style in `NAME.refs.toml`.
fn quirk_tag(style: CitationStyle) -> &'static str {
    match style {
        CitationStyle::Apa => "# QUIRK (APA): ",
        CitationStyle::Chicago => "# QUIRK (Chicago): ",
    }
}

/// One line of a `.cites` file.
enum Line {
    /// A note for the reader, copied to the output.
    Comment(String),
    /// A cluster: the line as written, and its (key, locator) pairs.
    Cluster(String, Vec<(String, String)>),
}

/// Reads a `.cites` file: citation atoms separated by whitespace, one
/// cluster per line.
fn read_cites(name: &str, text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            lines.push(Line::Comment(line.to_owned()));
            continue;
        }
        let mut members = Vec::new();
        let mut rest = line;
        while !rest.is_empty() {
            let atom = rest
                .strip_prefix("![")
                .unwrap_or_else(|| panic!("{name}.cites:{}: expected `![`", n + 1));
            let (alt, after) = atom
                .split_once("](cite:")
                .unwrap_or_else(|| panic!("{name}.cites:{}: expected `](cite:`", n + 1));
            let (key, after) = after
                .split_once(')')
                .unwrap_or_else(|| panic!("{name}.cites:{}: expected `)`", n + 1));
            members.push((key.to_owned(), normalized_locator(alt)));
            rest = after.trim_start();
        }
        lines.push(Line::Cluster(line.to_owned(), members));
    }
    lines
}

/// The `# QUIRK (STYLE): …` comments, with their continuation lines, in
/// the comment block directly above `[key]` in a `references` part, as
/// `# QUIRK: …` lines.
fn item_quirks(refs: &str, key: &str, style: CitationStyle) -> Vec<String> {
    let header = format!("[{key}]");
    let lines: Vec<&str> = refs.lines().map(str::trim).collect();
    let Some(at) = lines.iter().position(|l| *l == header) else {
        return Vec::new();
    };
    let start = lines[..at]
        .iter()
        .rposition(|l| !l.starts_with('#'))
        .map_or(0, |i| i + 1);
    let tag = quirk_tag(style);
    let mut out = Vec::new();
    let mut inside = false;
    for line in &lines[start..at] {
        if let Some(q) = line.strip_prefix(tag) {
            out.push(format!("# QUIRK: {q}"));
            inside = true;
        } else if line.starts_with("# QUIRK") {
            inside = false;
        } else if inside {
            out.push((*line).to_owned());
        }
    }
    out
}

/// The golden text of one style's output.
fn render(
    name: &str,
    tag: &str,
    style: CitationStyle,
    refs: &str,
    lines: &[Line],
    out: &FormatOutput,
) -> String {
    let (manual, unit) = match style {
        CitationStyle::Apa => ("APA 7", "cluster"),
        CitationStyle::Chicago => ("CMOS 18 notes-bibliography", "note"),
    };
    let mut s = String::new();
    let _ = writeln!(
        s,
        "# {name}: {manual}, from {name}.refs.toml and {name}.{tag}.cites.\n\
         # Written by `UPDATE_GOLDEN=1 cargo test -p render-core --test csl`.\n\
         # Pieces are Rust string literals, so invisible characters show."
    );
    let _ = writeln!(s, "\n## Citations");
    let mut k = 0;
    let mut after_comment = false;
    for line in lines {
        match line {
            Line::Comment(c) => {
                let gap = if after_comment { "" } else { "\n" };
                let _ = writeln!(s, "{gap}{c}");
                after_comment = true;
            }
            Line::Cluster(text, _) => {
                let cluster = &out.clusters[k];
                k += 1;
                let gap = if after_comment { "" } else { "\n" };
                after_comment = false;
                let _ = writeln!(s, "{gap}{unit} {k}: {text}");
                let _ = writeln!(s, "  html: {}", cluster.html);
                for p in &cluster.pieces {
                    match p {
                        Piece::Glue(g) => {
                            let _ = writeln!(s, "  glue: {g:?}");
                        }
                        Piece::Member(i, h) => {
                            let _ = writeln!(s, "  member {i}: {h:?}");
                        }
                    }
                }
            }
        }
    }
    let _ = writeln!(s, "\n## Bibliography");
    for (key, html) in &out.bibliography {
        let _ = writeln!(s);
        for q in item_quirks(refs, key, style) {
            let _ = writeln!(s, "{q}");
        }
        let _ = writeln!(s, "{key}:\n  {html}");
    }
    s
}

/// Checks one golden in every style it has a `.cites` file for.
fn check(name: &str) {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let refs = std::fs::read_to_string(dir().join(format!("{name}.refs.toml")))
        .unwrap_or_else(|e| panic!("{name}.refs.toml: {e}"));
    let keys: BTreeSet<String> = toml::from_str::<toml::Table>(&refs)
        .unwrap_or_else(|e| panic!("{name}.refs.toml: {e}"))
        .keys()
        .cloned()
        .collect();
    let mut styles = 0;
    let mut failures = Vec::new();
    for (tag, style) in STYLES {
        let cites = dir().join(format!("{name}.{tag}.cites"));
        let Ok(cites) = std::fs::read_to_string(&cites) else {
            continue;
        };
        styles += 1;
        let lines = read_cites(name, &cites);
        let clusters: Vec<Vec<(&str, &str)>> = lines
            .iter()
            .filter_map(|l| match l {
                Line::Cluster(_, m) => {
                    Some(m.iter().map(|(k, l)| (k.as_str(), l.as_str())).collect())
                }
                Line::Comment(_) => None,
            })
            .collect();
        let out = format_toml(style, &refs, &clusters)
            .unwrap_or_else(|d| panic!("{name} ({tag}): {d:?}"));

        // What the entry markup relies on (spec §7.3, §7.4): one cluster
        // per request; a cluster's pieces make its HTML, each member once;
        // every item in the bibliography, once.
        assert_eq!(out.clusters.len(), clusters.len(), "{name} ({tag})");
        for (k, (c, want)) in out.clusters.iter().zip(&clusters).enumerate() {
            let joined: String = c
                .pieces
                .iter()
                .map(|p| match p {
                    Piece::Glue(g) | Piece::Member(_, g) => g.as_str(),
                })
                .collect();
            assert_eq!(joined, c.html, "{name} ({tag}) cluster {}", k + 1);
            let mut members: Vec<usize> = c
                .pieces
                .iter()
                .filter_map(|p| match p {
                    Piece::Member(i, _) => Some(*i),
                    Piece::Glue(_) => None,
                })
                .collect();
            members.sort_unstable();
            let all: Vec<usize> = (0..want.len()).collect();
            assert_eq!(members, all, "{name} ({tag}) cluster {}", k + 1);
        }
        let bib: Vec<&String> = out.bibliography.iter().map(|(k, _)| k).collect();
        let bib_set: BTreeSet<String> = bib.iter().map(|k| (*k).clone()).collect();
        assert_eq!(bib.len(), bib_set.len(), "{name} ({tag}): a key twice");
        assert_eq!(bib_set, keys, "{name} ({tag}): spec §7.4, every item");

        let text = render(name, tag, style, &refs, &lines, &out);
        let path = dir().join(format!("{name}.{tag}.out.txt"));
        if update {
            std::fs::write(&path, &text).unwrap();
            continue;
        }
        match std::fs::read_to_string(&path) {
            Ok(want) if want == text => {}
            Ok(_) => failures.push(format!("{name}.{tag}.out.txt differs:\n{text}")),
            Err(e) => failures.push(format!(
                "{name}.{tag}.out.txt: {e}; write it with UPDATE_GOLDEN=1 and review it"
            )),
        }
    }
    assert!(styles > 0, "{name}: no .apa.cites or .chicago.cites file");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// One `#[test]` per golden, and the list the orphan check reads.
macro_rules! goldens {
    ($($(#[$doc:meta])* $test:ident => $name:literal;)*) => {
        const GOLDENS: &[&str] = &[$($name),*];
        $(
            $(#[$doc])*
            #[test]
            fn $test() {
                check($name);
            }
        )*
    };
}

goldens! {
    /// B4, spec §7.4: book, chapter (container and editors),
    /// article-journal (volume, issue, pages, DOI), webpage (URL,
    /// accessed), report and thesis, first and later citations.
    b4_csl_item_types => "types";
    /// B4: one, two, three and many authors (APA's 21+ rule, CMOS's et
    /// al.), an organization (`literal`) and no author.
    b4_csl_author_names => "names";
    /// B4: no date (with and without an access date), a year, a year and
    /// month, and a full date.
    b4_csl_dates => "dates";
    /// B6: the same author and year (APA year suffixes, "n.d.-a"), a
    /// group of one author's works, and repeated authors in the
    /// bibliography.
    b6_csl_same_author_same_year => "same-author";
    /// B6: two authors with one family name in one year (APA 7 8.20).
    b6_csl_same_surname_same_year => "same-surname";
    /// B6: the same, plus the first author with a co-author in that year.
    b6_csl_same_surname_with_coauthor => "same-surname-coauthor";
    /// DEC-16, plan D3: every locator label render-core maps, and an
    /// unlabelled locator.
    dec16_csl_locator_labels => "locators";
    /// B5, N-CITE: CMOS 18 first and later notes, and repeated consecutive
    /// notes without "Ibid.".
    b5_csl_chicago_first_and_later_notes => "chicago-notes";
    /// B6, DEC-15, N-CITE-GROUP (v34, v40–v43): APA groups of several
    /// members, collapsed repeated authors, a locator in a group.
    b6_csl_apa_groups => "apa-groups";
    /// Plan D2: escaped text, CSL-JSON rich-text tags (kept as text) and
    /// URLs.
    d2_csl_markup => "markup";
}

/// Every file in `tests/golden/csl/` belongs to a golden with a test, and
/// each output has its `.cites` file (no orphans).
#[test]
fn spec_5_8_csl_goldens_have_tests() {
    let mut orphans = Vec::new();
    for e in std::fs::read_dir(dir()).unwrap() {
        let file = e.unwrap().file_name().to_string_lossy().into_owned();
        let owned = GOLDENS.iter().any(|name| {
            let Some(rest) = file.strip_prefix(name).and_then(|r| r.strip_prefix('.')) else {
                return false;
            };
            if rest == "refs.toml" {
                return true;
            }
            STYLES.iter().any(|(tag, _)| {
                rest == format!("{tag}.cites")
                    || (rest == format!("{tag}.out.txt")
                        && dir().join(format!("{name}.{tag}.cites")).is_file())
            })
        });
        if !owned {
            orphans.push(file);
        }
    }
    assert!(
        orphans.is_empty(),
        "files no CSL golden test reads: {orphans:?}"
    );
    let names: BTreeSet<&str> = GOLDENS.iter().copied().collect();
    assert_eq!(names.len(), GOLDENS.len(), "a golden name twice");
}
