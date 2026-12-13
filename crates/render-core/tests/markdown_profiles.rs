#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Markdown profiles and content atoms (01 §3.1; spec §1.7; phase 06
//! decisions 3, 4, 5, 7).

use proptest::prelude::*;
use render_core::Profile;
use render_core::markdown::{AtomKind, BlockKind, Markdown, parse};

fn atoms(s: &str, profile: Profile) -> Vec<(AtomKind, &str)> {
    parse(s, profile)
        .atoms
        .iter()
        .map(|a| (a.kind, &s[a.start..a.end]))
        .collect()
}

fn chars(s: &str) -> Vec<(AtomKind, &str)> {
    s.char_indices()
        .map(|(i, c)| (AtomKind::Char, &s[i..i + c.len_utf8()]))
        .collect()
}

#[test]
fn decision4_title_block_syntax_is_literal() {
    for line in ["# x", "- x", "> q", "1. x", "```", "---", "| a | b |"] {
        let src = format!("{line}\n");
        assert_eq!(atoms(&src, Profile::Inline), chars(line), "{line:?}");
    }
    // `<div>` is raw inline HTML, never an HTML block.
    assert_eq!(
        atoms("<div>\n", Profile::Inline),
        [(AtomKind::InlineHtml, "<div>")]
    );
    // Indentation is trimmed, not a code block.
    assert_eq!(atoms("    code\n", Profile::Inline), chars("code"));
    // A setext underline is literal too.
    let got = atoms("T\n===\n", Profile::Inline);
    assert_eq!(got[1], (AtomKind::SoftBreak, "\n"));
    assert_eq!(&got[2..], chars("==="));
}

#[test]
fn decision4_inline_still_has_inline_syntax() {
    let s = "*a* `b` $c$\n";
    let got = atoms(s, Profile::Inline);
    assert_eq!(
        got,
        [
            (AtomKind::Char, "a"),
            (AtomKind::Char, " "),
            (AtomKind::CodeSpan, "`b`"),
            (AtomKind::Char, " "),
            (AtomKind::InlineMath, "$c$"),
        ]
    );
}

#[test]
fn spec_1_3_inline_inner_blank_line() {
    let md = parse("a\n  \nb\n", Profile::Inline);
    assert_eq!(md.blank_lines.len(), 1);
    assert_eq!(md.blank_lines[0], 2..4);
    // Leading and trailing blank lines are not inner.
    assert!(parse("\na\n\n", Profile::Inline).blank_lines.is_empty());
    // The note profile has no part-level rule.
    assert!(parse("a\n\nb\n", Profile::Note).blank_lines.is_empty());
}

#[test]
fn decision5_caret_definition_is_literal() {
    let s = "[^a]: x\n";
    assert_eq!(atoms(s, Profile::Block), chars("[^a]: x"));
    // And `[^a]` does not resolve to it as a link.
    let s = "[^a] y\n\n[^a]: https://example.org/\n";
    let got = atoms(s, Profile::Block);
    assert!(
        got.iter()
            .all(|(k, _)| *k == AtomKind::Char || *k == AtomKind::SoftBreak)
    );
    assert_eq!(
        got.len(),
        "[^a] y".len() + "[^a]: https://example.org/".len()
    );
    // Several, and duplicates, are all literal.
    let s = "[^a]: x\n\n[^a]: y\n\n[^b]: z\n";
    assert_eq!(atoms(s, Profile::Block).len(), 21);
    // An ordinary definition stays a definition.
    assert!(atoms("[b]: https://example.org/\n", Profile::Block).is_empty());
}

#[test]
fn decision3_hard_breaks() {
    // `\`+LF: a text atom `\` and a soft break.
    let got = atoms("a\\\nb\n", Profile::Block);
    assert_eq!(
        got,
        [
            (AtomKind::Char, "a"),
            (AtomKind::Char, "\\"),
            (AtomKind::SoftBreak, "\n"),
            (AtomKind::Char, "b"),
        ]
    );
    // Two spaces: a soft break; the spaces are syntax.
    let got = atoms("a  \nb\n", Profile::Block);
    assert_eq!(
        got,
        [
            (AtomKind::Char, "a"),
            (AtomKind::SoftBreak, "\n"),
            (AtomKind::Char, "b"),
        ]
    );
    // The same in a title.
    assert_eq!(
        atoms("a\\\nb\n", Profile::Inline)[1],
        (AtomKind::Char, "\\")
    );
}

#[test]
fn spec_1_7_derived_blocks() {
    let blocks = |s: &str| -> Vec<BlockKind> {
        parse(s, Profile::Block)
            .blocks
            .iter()
            .map(|b| b.kind)
            .collect()
    };
    assert_eq!(blocks("![A cat](cat.png)\n"), [BlockKind::Picture]);
    assert_eq!(blocks("$$x^2$$\n"), [BlockKind::DisplayMath]);
    assert_eq!(blocks("![](tx:e1#a)\n"), [BlockKind::Embed]);
    assert_eq!(blocks("![](ex:e1#a)\n"), [BlockKind::Embed]);
    // Not alone in its paragraph: no derived block.
    assert_eq!(blocks("See ![A](cat.png)\n"), []);
    // A citation is always inline.
    assert_eq!(blocks("![p. 3](cite:smith2020)\n"), []);
    // The inline profile derives nothing.
    assert!(parse("![A](cat.png)\n", Profile::Inline).blocks.is_empty());
}

#[test]
fn decision7_reserved_schemes_on_the_raw_destination() {
    let kind = |s: &str| parse(s, Profile::Block).atoms[0].kind;
    assert_eq!(kind("![p. 3](cite:smith2020)\n"), AtomKind::Cite);
    assert_eq!(kind("![](tx:e1#a)\n"), AtomKind::Embed);
    assert_eq!(kind("![](ex:e1#a)\n"), AtomKind::Embed);
    // Case-sensitive.
    assert_eq!(kind("![](TX:e1)\n"), AtomKind::Image);
    assert_eq!(kind("![](Cite:x)\n"), AtomKind::Image);
    // Up to the first `)`, stripped.
    let md = parse("![a]( cite:k \"t\")\n", Profile::Block);
    assert_eq!(md.atoms[0].kind, AtomKind::Cite);
    assert_eq!(md.images[0].raw_dest.as_deref(), Some("cite:k \"t\""));
    // The decoded destination is kept for media.
    let md = parse("![a](my%20pic.png)\n", Profile::Block);
    assert_eq!(md.images[0].dest, "my%20pic.png");
}

#[test]
fn spec_1_7_plain_text() {
    let s = "The *shape* of $x^2$ and ![a cat](c.png) &amp; `co de` <b>!</b>\n";
    let md = parse(s, Profile::Inline);
    assert_eq!(md.plain_text(s), "The shape of x^2 and a cat & co de !");
}

fn check(md: &Markdown, s: &str) -> Result<(), TestCaseError> {
    let mut prev = 0;
    for a in &md.atoms {
        prop_assert!(a.start < a.end, "empty atom {a:?}");
        prop_assert!(a.start >= prev, "unsorted or overlapping {a:?}");
        prop_assert!(a.end <= s.len(), "out of bounds {a:?}");
        prop_assert!(s.is_char_boundary(a.start) && s.is_char_boundary(a.end));
        prev = a.end;
    }
    for b in &md.blocks {
        prop_assert!(b.atom < md.atoms.len());
    }
    for i in &md.images {
        prop_assert!(i.atom < md.atoms.len());
        prop_assert!(i.alt.end <= s.len());
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Spec §1.7: atoms are in bounds, sorted, non-overlapping and on
    /// character boundaries, for every profile and any input.
    #[test]
    fn spec_1_7_atoms_in_bounds_sorted_disjoint(
        s in proptest::collection::vec(
            prop::sample::select(vec![
                "a", "b", " ", "  ", "\n", "\n\n", "\r", "\t", "$", "$$", "\\", "`", "*", "_",
                "[", "]", "(", ")", "!", "<", ">", "&amp;", "&", ";", "#", "-", "|", ":", "^",
                "é", "\u{a0}", "²", "cite:", "tx:", "http://x", "    ", "```", "~~", "1.",
            ]),
            0..60,
        ).prop_map(|v| v.concat())
    ) {
        for profile in [Profile::Block, Profile::Inline, Profile::Note, Profile::Fragment] {
            let md = parse(&s, profile);
            check(&md, &s)?;
        }
    }
}
