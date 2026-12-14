//! The stable proptest that runs the fuzz target's check on every CI run
//! (04 T4.6; phase 08 decision F).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use proptest::prelude::*;

use super::check;

/// Pieces of entry bodies: prose, every Markdown delimiter the profile
/// knows, block starters, math, escapes and entities (spec §1).
const PIECES: &[&str] = &[
    "word",
    "two words",
    "x",
    "é",
    "\u{a0}",
    "\u{2014}",
    " ",
    "  ",
    "\n",
    "\n\n",
    "\n\n",
    "*",
    "**",
    "_",
    "__",
    "~~",
    "`",
    "``",
    "$",
    "$$",
    "\\",
    "\\*",
    "\\\n",
    "  \n",
    "[",
    "]",
    "(",
    ")",
    "![",
    "](https://example.org)",
    "[a link](https://example.org \"t\")",
    "<https://example.org>",
    "<",
    ">",
    "&",
    "&amp;",
    "&#42;",
    "#",
    "# ",
    "## ",
    "> ",
    "- ",
    "* ",
    "1. ",
    "2) ",
    "|",
    "| a | b |\n|---|---|\n| c | d |\n",
    "```\n",
    "    ",
    "---\n",
    "===\n",
    "$x^2$",
    "$$\nx\n$$\n",
    "[^a]",
    "[]{ann-esc}",
];

/// L2 tokens placed in a body (spec §1.4, §7.1), at piece positions.
#[derive(Debug, Clone)]
struct Tokens {
    /// Annotations `a`, `b`, `c`: their start and end positions.
    spans: Vec<(prop::sample::Index, prop::sample::Index)>,
    /// The range anchor `r`, if any.
    range: Option<(prop::sample::Index, prop::sample::Index)>,
    /// The block anchor `k`: at the body's start, or anywhere.
    block: Option<(bool, prop::sample::Index)>,
}

fn tokens() -> impl Strategy<Value = Tokens> {
    let pos = || any::<prop::sample::Index>();
    (
        prop::collection::vec((pos(), pos()), 0..=3),
        prop::option::of((pos(), pos())),
        prop::option::of((any::<bool>(), pos())),
    )
        .prop_map(|(spans, range, block)| Tokens {
            spans,
            range,
            block,
        })
}

/// An entry whose body is these pieces with these tokens, and a note for
/// each annotation, so that most bodies are valid.
fn entry_from(pieces: &[&str], t: &Tokens, title_mark: bool) -> String {
    let n = pieces.len();
    // (position, rank, token): at one position, ends, then the block
    // anchor, then starts (spec §1.9 rule 3).
    let mut at: Vec<(usize, u8, String)> = Vec::new();
    let mut span = |s: &prop::sample::Index, e: &prop::sample::Index, open: &str, close: &str| {
        let (a, b) = (s.index(n + 1), e.index(n + 1));
        let (a, b) = (a.min(b), a.max(b).max(a.min(b) + 1).min(n));
        let a = a.min(b.saturating_sub(1));
        at.push((a, 2, open.to_owned()));
        at.push((b, 0, close.to_owned()));
    };
    let ids = ["a", "b", "c"];
    for ((s, e), id) in t.spans.iter().zip(ids) {
        span(
            s,
            e,
            &format!("[]{{ann-start={id}}}"),
            &format!("[]{{ann-end={id}}}"),
        );
    }
    if let Some((s, e)) = &t.range {
        span(s, e, "[]{anchor-start=r}", "[]{anchor-end=r}");
    }
    if let Some((first, i)) = &t.block {
        let p = if *first { 0 } else { i.index(n + 1) };
        at.push((p, 1, "[]{anchor-block=k}".to_owned()));
    }
    at.sort();
    let mut body = String::new();
    let mut toks = at.iter().peekable();
    for (i, piece) in pieces.iter().enumerate().chain([(n, &"")]) {
        while let Some((_, _, tok)) = toks.next_if(|(p, _, _)| *p == i) {
            body.push_str(tok);
        }
        body.push_str(piece);
    }
    let notes: String = ids
        .iter()
        .take(t.spans.len())
        .map(|id| format!("[^{id}]: Note *{id}*.\n"))
        .collect();
    let notes = if notes.is_empty() {
        String::new()
    } else {
        format!("::: notes\n{notes}:::\n")
    };
    let title = if title_mark { "A *title*" } else { "T" };
    format!(
        "+++\nformat = \"blog-entry/1\"\n+++\n::: title\n{title}\n:::\n::: body\n{body}\n:::\n{notes}"
    )
}

fn entry() -> impl Strategy<Value = String> {
    (
        prop::collection::vec(prop::sample::select(PIECES), 1..40),
        tokens(),
        any::<bool>(),
    )
        .prop_map(|(pieces, t, title_mark)| entry_from(&pieces, &t, title_mark))
}

/// 2048 cases from a fixed seed, so a CI run is repeatable: a new random
/// seed on every run would make CI fail at random on whatever case is still
/// to be found. Soak with other seeds by setting `PROPTEST_RNG_SEED` (and
/// `PROPTEST_CASES`); random search is the fuzz target's job (`fuzz/`).
fn config() -> ProptestConfig {
    let base = ProptestConfig::default();
    let rng_seed = match base.rng_seed {
        proptest::test_runner::RngSeed::Random => proptest::test_runner::RngSeed::Fixed(8),
        seed => seed,
    };
    let cases = if std::env::var_os("PROPTEST_CASES").is_some() {
        base.cases
    } else {
        2048
    };
    ProptestConfig {
        cases,
        rng_seed,
        ..base
    }
}

proptest! {
    #![proptest_config(config())]

    /// T4.6: no panic, AN12, RT2 and RT3 on generated entries.
    #[test]
    fn t4_6_generated_entries_keep_an12_rt2_rt3(src in entry()) {
        check(&src).map_err(TestCaseError::fail)?;
    }

    /// T4.6: no panic on arbitrary text, entry-shaped or not.
    #[test]
    fn t4_6_arbitrary_text_never_panics(src in "\\PC{0,200}") {
        check(&src).map_err(TestCaseError::fail)?;
    }
}

#[test]
fn t4_6_check_holds_on_the_worked_examples() {
    for src in [
        include_str!("../../../../planning/design/annotation_ref/examples/ex1-on-margins.md"),
        include_str!("../../../../planning/design/annotation_ref/examples/ex2-illegal-boundary.md"),
        include_str!(
            "../../../../planning/design/annotation_ref/examples/ex3-margins-and-sources.md"
        ),
    ] {
        check(src).unwrap();
    }
}

/// The generator is worth running: a fixed-seed sample holds valid
/// entries, with annotations, range anchors and block anchors among them.
#[test]
fn t4_6_generator_makes_valid_annotated_entries() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let (mut valid, mut annotated, mut ranges, mut blocks) = (0, 0, 0, 0);
    for _ in 0..1000 {
        let src = entry().new_tree(&mut runner).unwrap().current();
        let doc = crate::annotate::analyse(&src);
        if doc.has_errors() {
            continue;
        }
        valid += 1;
        annotated += usize::from(!doc.ann.is_empty());
        ranges += usize::from(src.contains("anchor-start"));
        blocks += usize::from(src.contains("anchor-block"));
    }
    println!("valid {valid}, annotated {annotated}, ranges {ranges}, blocks {blocks}");
    assert!(valid >= 400, "{valid} valid entries of 1000");
    assert!(annotated >= 250 && ranges >= 150 && blocks >= 100);
}

#[test]
fn an_empty_link_after_a_line_break_is_refused_with_e_model() {
    // Without the link the paragraph ends in a line break, which Markdown
    // can't write; parse-entry refuses rather than open what it can't save.
    let src = "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n**\n[](https://example.org)\n:::\n";
    let refused = crate::editor::parse_entry(src).expect_err("E-MODEL");
    assert_eq!(
        refused.first().map(|d| d.code.as_str()),
        Some(crate::entry::E_MODEL)
    );
    assert_eq!(check(src), Ok(()));
}

#[test]
fn spans_ending_inside_one_hard_break_are_refused_with_e_model() {
    // `b` ends after the `\`, `a` after the line ending: once both enclose
    // the whole break their numbering order would flip.
    let src = "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n**[]{ann-start=b}\\[]{ann-end=b}[]{ann-start=a}\n[]{ann-end=a}word_\n:::\n::: notes\n[^a]: Note *a*.\n[^b]: Note *b*.\n:::\n";
    let refused = crate::editor::parse_entry(src).expect_err("E-MODEL");
    assert_eq!(
        refused.first().map(|d| d.code.as_str()),
        Some(crate::entry::E_MODEL)
    );
    assert_eq!(check(src), Ok(()));
}

#[test]
fn an_empty_link_alone_in_a_quote_keeps_rt3() {
    let src = "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\nword*\n> [](https://example.org)\n:::\n";
    assert_eq!(check(src), Ok(()));
}

#[test]
fn an_empty_link_after_a_paragraph_keeps_rt3() {
    let src = "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\nword\\\n  \n[](https://example.org)\n:::\n";
    assert_eq!(check(src), Ok(()));
}

#[test]
fn t4_6_check_holds_on_the_markdown_goldens() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/markdown");
    let mut ran = 0;
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.to_string_lossy().ends_with(".in.md") {
            let src = std::fs::read_to_string(&p).unwrap();
            assert_eq!(check(&src), Ok(()), "{}", p.display());
            ran += 1;
        }
    }
    assert!(ran >= 6, "the Markdown goldens are missing");
}
