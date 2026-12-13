#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Dollar math as content atoms (spec §1.8, AN8; S13; phase 06 decisions
//! 1, 2, 8, 9). Expected formulas come from the reference checker
//! (`annref.py`, `load_parts` on a body part), computed once and written
//! here; the S13 corpus inputs are m01–m36 of the spike.

use std::time::{Duration, Instant};

use render_core::Profile;
use render_core::markdown::{Atom, AtomKind, gap, parse};

/// The formula atoms of a body part: (text, display).
fn formulas(body: &str) -> Vec<(&str, bool)> {
    parse(body, Profile::Block)
        .atoms
        .iter()
        .filter(|a| a.kind.is_formula())
        .map(|a| (&body[a.start..a.end], a.kind == AtomKind::DisplayMath))
        .collect()
}

/// S13 math inputs (m01–m36) and the oracle's formulas for them. m28, m32
/// and m33 sit outside the oracle's Markdown subset (S13 "Mask"): the
/// expectation there is the container-aware result both parsers agree on.
const S13: &[(&str, &[(&str, bool)])] = &[
    ("See $x$ and $y$.\n", &[("$x$", false), ("$y$", false)]),
    ("$20 and $30\n", &[]),
    ("Costs $30.\n", &[]),
    ("$x_1$ and $y_2$\n", &[("$x_1$", false), ("$y_2$", false)]),
    ("$a*b*c$ and *d*\n", &[("$a*b*c$", false)]),
    ("$$x$$\n", &[("$$x$$", true)]),
    ("$$\nx^2\n$$\n", &[("$$\nx^2\n$$", true)]),
    ("$$$$\n", &[]),
    ("$ x$\n", &[]),
    ("$x $\n", &[]),
    ("$x$1\n", &[]),
    ("\\$x$\n", &[]),
    ("$a\\$b$\n", &[("$a\\$b$", false)]),
    ("`$x$`\n", &[]),
    ("$a `b$ c`\n", &[("$a `b$", false)]),
    ("[a $x](u) b$\n", &[]),
    ("[$x$](u)\n", &[("$x$", false)]),
    ("![$x$](u)\n", &[]),
    ("<http://a.example/$x$>\n", &[]),
    ("$x$y$\n", &[("$x$", false)]),
    ("a$b$c\n", &[("$b$", false)]),
    ("$x\n\ny$\n", &[]),
    ("$x\ny$\n", &[("$x\ny$", false)]),
    ("$$a$b$$\n", &[("$$a$b$$", true)]),
    ("$$ a $$\n", &[("$$ a $$", true)]),
    ("$\\alpha$\n", &[("$\\alpha$", false)]),
    ("*$x$*\n", &[("$x$", false)]),
    ("| $a|b$ | c |\n|---|---|\n| 1 | 2 |\n", &[("$a|b$", false)]),
    ("$[a](b)$\n", &[("$[a](b)$", false)]),
    ("$x$$y$\n", &[("$x$", false), ("$y$", false)]),
    ("price $5 and $x$\n", &[("$5 and $x$", false)]),
    ("> $x\n> y$\n", &[("$x\n> y$", false)]),
    ("- $a\n  b$\n", &[("$a\n  b$", false)]),
    ("$<b>$\n", &[("$<b>$", false)]),
    ("$a_b_c$\n", &[("$a_b_c$", false)]),
    (
        "$x$, $y$; $$z$$.\n",
        &[("$x$", false), ("$y$", false), ("$$z$$", true)],
    ),
];

#[test]
fn s13_math_inputs_match_the_oracle() {
    for (input, want) in S13 {
        assert_eq!(formulas(input), *want, "{input:?}");
    }
}

/// Phase 06 decisions and §1.8 inputs the serializer never writes, as the
/// checker reads them.
#[test]
fn an8_decided_edge_cases() {
    // Decision 2: Python's isdigit and isspace.
    assert_eq!(formulas("$y$\u{b2}\n"), []);
    assert_eq!(
        formulas("$y\u{a0}$ and $\u{a0}y$\n"),
        [("$y\u{a0}$ and $\u{a0}y$", false)]
    );
    // Decision 8.
    assert_eq!(formulas("$$ $$\n"), [("$$ $$", true)]);
    // Decision 9: no math in a link destination.
    assert_eq!(formulas("[a](u$x$)\n"), []);
    assert_eq!(formulas("$20 and $30\n"), []);
}

#[test]
fn decision1_delimiters_stay_so_emphasis_stays_literal() {
    let s = "a*$x$*b\n";
    let md = parse(s, Profile::Block);
    let kinds: Vec<(AtomKind, &str)> = md
        .atoms
        .iter()
        .map(|a| (a.kind, &s[a.start..a.end]))
        .collect();
    assert_eq!(
        kinds,
        [
            (AtomKind::Char, "a"),
            (AtomKind::Char, "*"),
            (AtomKind::InlineMath, "$x$"),
            (AtomKind::Char, "*"),
            (AtomKind::Char, "b"),
        ]
    );
}

/// The marker positions of a case, after stripping its markers by hand.
fn gaps(atoms: &[Atom], offsets: &[usize]) -> Vec<Result<usize, usize>> {
    offsets.iter().map(|&o| gap(atoms, o)).collect()
}

/// v19_dollar_not_math: `Prices: $20 and []{ann-start=a}$30[]{ann-end=a}
/// today.` A boundary next to a dollar that isn't math is fine.
#[test]
fn case_v19_dollar_not_math_atoms() {
    let s = "Prices: $20 and $30 today.\n";
    let md = parse(s, Profile::Block);
    assert!(md.atoms.iter().all(|a| a.kind == AtomKind::Char));
    assert_eq!(gaps(&md.atoms, &[16, 19]), [Ok(16), Ok(19)]);
}

/// v21_formula_edges: `See []{ann-start=a}$x$[]{ann-end=a}[]{ann-start=b}
/// and $y$[]{ann-end=b}.` Boundaries exactly at a formula's edges.
#[test]
fn case_v21_formula_edges_atoms() {
    let s = "See $x$ and $y$.\n";
    let md = parse(s, Profile::Block);
    assert_eq!(formulas(s), [("$x$", false), ("$y$", false)]);
    // a: 4..7, b: 7..15. Every boundary maps to a gap.
    assert!(gaps(&md.atoms, &[4, 7, 15]).iter().all(Result::is_ok));
    // One past the opening dollar is inside the formula.
    let inside = gap(&md.atoms, 5).unwrap_err();
    assert_eq!(md.atoms[inside].kind, AtomKind::InlineMath);
}

/// e20_marker_splits_dollar_delimiter: `[]{ann-start=a}$[]{ann-end=a}$x$$`.
/// The end marker sits between the two dollars of `$$`: E-MATH.
#[test]
fn case_e20_marker_splits_dollar_delimiter_atoms() {
    let s = "$$x$$\n";
    let md = parse(s, Profile::Block);
    assert_eq!(gap(&md.atoms, 0), Ok(0));
    let inside = gap(&md.atoms, 1).unwrap_err();
    assert_eq!(md.atoms[inside].kind, AtomKind::DisplayMath);
}

/// S13: the tokenizer must be linear; a direct port of the checker's scan
/// took 1.7 s on 60 KB. Each input here is about 60 KB of a pattern that
/// makes a naive scan quadratic. The bound is generous, so only a
/// super-linear path fails it.
#[test]
fn s13_linear_time_on_60_kb() {
    let n = 60 * 1024;
    let inputs = [
        "$a ".repeat(n / 3),
        "$".repeat(n),
        "$$a ".repeat(n / 4),
        "[$a](".repeat(n / 5),
        "`$a ".repeat(n / 4),
        "$a\\".repeat(n / 3),
        "$1".repeat(n / 2),
        "``$a ".repeat(n / 5),
        "[a]($ ".repeat(n / 6),
        "[a](u $x$) ".repeat(n / 11),
        "![$x$](".repeat(n / 7),
        format!("{}x$", "$ ".repeat(n / 2)),
    ];
    for s in &inputs {
        let started = Instant::now();
        let md = parse(s, Profile::Block);
        let took = started.elapsed();
        assert!(
            took < Duration::from_secs(10),
            "{} bytes starting {:?} took {took:?}",
            s.len(),
            &s[..12]
        );
        assert!(md.atoms.windows(2).all(|w| w[0].end <= w[1].start));
    }
}

/// Security review finding 3 (04 M9): images and entities are checked
/// against formulas with a binary search. About 1 MiB of alternating
/// formulas, entities and images was ~10^10 comparisons with the old scan.
#[test]
fn m9_many_formulas_entities_and_images_stay_fast() {
    let s = "$x$&amp;![a](b.png)".repeat(1024 * 1024 / 20);
    let started = Instant::now();
    let md = parse(&s, Profile::Block);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(10), "took {took:?}");
    assert!(md.atoms.windows(2).all(|w| w[0].end <= w[1].start));
    assert_eq!(md.images.len(), 1024 * 1024 / 20);
}
