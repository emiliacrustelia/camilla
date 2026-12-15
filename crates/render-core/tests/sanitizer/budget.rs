//! The sanitizer's budgets (04 M9; phase 09 decision D): the input and
//! output byte cap, the depth cap, the node cap (attributes count as
//! nodes) and the per-tag attribute cap. Each worst case below ends in a
//! result, never a trap; their memory in render-core.wasm at 256 MiB was
//! measured with `spikes/09-sanitizer-memory/` and is summarized in
//! `docs/dev/sanitizer.md`.

use render_core::annotate::E_BUDGET;
use render_core::sanitize::{
    MAX_ATTRS_PER_TAG, MAX_DEPTH, MAX_INPUT_BYTES, MAX_NODES, Profile, sanitize,
};

fn module() -> Profile<'static> {
    Profile::Module {
        custom_elements: &[],
    }
}

/// The code of a call's error, or `"ok"`.
fn code(r: &Result<String, Box<render_core::Diagnostic>>) -> String {
    match r {
        Ok(_) => "ok".to_owned(),
        Err(d) => d.code.clone(),
    }
}

/// `unit` repeated to fill at most `bytes`.
fn fill(unit: &str, bytes: usize) -> String {
    unit.repeat(bytes / unit.len())
}

fn svg_file(body: &str) -> String {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{body}</svg>")
}

#[test]
fn m9_input_over_the_cap_is_refused() {
    let at = "a".repeat(MAX_INPUT_BYTES);
    assert_eq!(code(&sanitize(&at, &module())), "ok");
    let over = "a".repeat(MAX_INPUT_BYTES + 1);
    assert_eq!(code(&sanitize(&over, &module())), E_BUDGET);
}

#[test]
fn m9_depth_cap_is_exact() {
    let depth = MAX_DEPTH as usize;
    assert_eq!(code(&sanitize(&"<div>".repeat(depth), &module())), "ok");
    assert_eq!(
        code(&sanitize(&"<div>".repeat(depth + 1), &module())),
        E_BUDGET
    );
    // Unwrapped elements count too: the depth is the input's.
    assert_eq!(
        code(&sanitize(&"<x-y>".repeat(depth + 1), &module())),
        E_BUDGET
    );
    let nested = |n: usize| svg_file(&format!("{}{}", "<g>".repeat(n), "</g>".repeat(n)));
    // The root `<svg>` is one level.
    assert_eq!(code(&sanitize(&nested(depth - 1), &Profile::Svg)), "ok");
    assert_eq!(code(&sanitize(&nested(depth), &Profile::Svg)), E_BUDGET);
}

#[test]
fn m9_node_cap_counts_elements_text_and_attributes() {
    // `<b>x</b>` is two nodes.
    let pairs = MAX_NODES / 2;
    assert_eq!(code(&sanitize(&"<b>x</b>".repeat(pairs), &module())), "ok");
    assert_eq!(
        code(&sanitize(&"<b>x</b>".repeat(pairs + 1), &module())),
        E_BUDGET
    );
    // `<b c></b>` is two: the element and its attribute.
    assert_eq!(code(&sanitize(&"<b c></b>".repeat(pairs), &module())), "ok");
    assert_eq!(
        code(&sanitize(&"<b c></b>".repeat(pairs + 1), &module())),
        E_BUDGET
    );
    // The root `<svg>` is one more, and the pre-scan counts its `xmlns`
    // as an attribute (it overcounts, never undercounts).
    let svg = |n: usize| svg_file(&"<g/>".repeat(n));
    assert_eq!(code(&sanitize(&svg(MAX_NODES - 2), &Profile::Svg)), "ok");
    assert_eq!(
        code(&sanitize(&svg(MAX_NODES - 1), &Profile::Svg)),
        E_BUDGET
    );
}

#[test]
fn m9_attributes_per_tag_are_capped() {
    let attrs = |n: usize| (0..n).map(|i| format!(" a{i}")).collect::<String>();
    let at = format!("<b{}>x</b>", attrs(MAX_ATTRS_PER_TAG));
    assert_eq!(code(&sanitize(&at, &module())), "ok");
    let over = format!("<b{}>x</b>", attrs(MAX_ATTRS_PER_TAG + 1));
    assert_eq!(code(&sanitize(&over, &module())), E_BUDGET);
    let xml_attrs = |n: usize| (0..n).map(|i| format!(" a{i}=\"\"")).collect::<String>();
    let svg_at = svg_file(&format!("<g{}/>", xml_attrs(MAX_ATTRS_PER_TAG)));
    assert_eq!(code(&sanitize(&svg_at, &Profile::Svg)), "ok");
    let svg_over = svg_file(&format!("<g{}/>", xml_attrs(MAX_ATTRS_PER_TAG + 1)));
    assert_eq!(code(&sanitize(&svg_over, &Profile::Svg)), E_BUDGET);
}

/// The worst cases at the caps end in a result (the memory each needs in
/// render-core.wasm is measured in `spikes/09-sanitizer-memory/`).
#[test]
fn m9_worst_cases_end_in_a_result() {
    let m = module();
    let cases: Vec<(&str, String, &Profile<'_>, &str)> = vec![
        ("text, 16 MiB", fill("a", MAX_INPUT_BYTES), &m, "ok"),
        ("entities, 16 MiB", fill("&amp;", MAX_INPUT_BYTES), &m, "ok"),
        ("<p> to 16 MiB", fill("<p>", MAX_INPUT_BYTES), &m, E_BUDGET),
        // Escaping makes these longer than the cap on the way out.
        (
            "quotes in one attribute (6x)",
            format!("<img alt='{}'>", fill("\"", MAX_INPUT_BYTES - 16)),
            &m,
            E_BUDGET,
        ),
        (
            "no-break spaces (3x)",
            fill("\u{a0}", MAX_INPUT_BYTES),
            &m,
            E_BUDGET,
        ),
        (
            "one tag, distinct attributes",
            format!(
                "<b{}>",
                (0..2_000_000).map(|i| format!(" a{i}")).collect::<String>()
            ),
            &m,
            E_BUDGET,
        ),
        (
            "tags with 8 attributes",
            fill("<b a=1 b=2 c=3 d=4 e=5 f=6 g=7 h=8>", MAX_INPUT_BYTES),
            &m,
            E_BUDGET,
        ),
        (
            "formatting reconstruction",
            format!(
                "<p>{}{}",
                (0..100).map(|i| format!("<b c={i}>")).collect::<String>(),
                fill("</p>x", MAX_INPUT_BYTES / 2)
            ),
            &m,
            E_BUDGET,
        ),
        (
            "svg: <g/> to 16 MiB",
            svg_file(&fill("<g/>", MAX_INPUT_BYTES - 64)),
            &Profile::Svg,
            E_BUDGET,
        ),
    ];
    for (name, input, profile, expect) in cases {
        assert_eq!(code(&sanitize(&input, profile)), expect, "{name}");
    }
}

/// A quote the tokenizer reads as text can't hide the tags after it from
/// the pre-scan: these were the security review's inputs, which ran into
/// quadratic duplicate checks in html5ever and roxmltree (04 M9).
#[test]
fn m9_quotes_in_text_hide_no_attributes() {
    let attrs = |n: usize| (0..n).map(|i| format!(" a{i}")).collect::<String>();
    let html = format!("<style><x a=\"</style><b{}>", attrs(1_900_000 / 8));
    assert_eq!(code(&sanitize(&html, &module())), E_BUDGET);
    let xml_attrs = (0..65_534)
        .map(|i| format!(" a{i}=\"\""))
        .collect::<String>();
    let svg = svg_file(&format!("<!-- <x a=' --><g{xml_attrs}/>"));
    assert_eq!(code(&sanitize(&svg, &Profile::Svg)), E_BUDGET);
}

/// roxmltree copies the namespaces in scope into each element that
/// declares one, so declarations are capped; and its comment and
/// processing-instruction nodes count toward the node cap (04 M9).
#[test]
fn m9_svg_namespace_and_node_floods_are_e_budget() {
    let root: String = (0..998).map(|i| format!(" xmlns:p{i}=\"u{i}\"")).collect();
    let flood = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\"{root}>{}</svg>",
        "<g xmlns:z=\"u\"/>".repeat(70_000)
    );
    assert_eq!(code(&sanitize(&flood, &Profile::Svg)), E_BUDGET);
    let pis = svg_file(&"<?a?>".repeat(2_000_000));
    assert_eq!(code(&sanitize(&pis, &Profile::Svg)), E_BUDGET);
}

/// Attribute names longer than 256 bytes are E-BUDGET before a parser
/// runs: the duplicate checks compare names, so long names with a shared
/// prefix made roxmltree's check cost about 8 billion byte comparisons
/// on this input (04 M9; phase 09 security re-review).
#[test]
fn m9_long_attribute_names_are_e_budget() {
    let names = |n: usize| {
        (0..999)
            .map(|i| format!(" {}{i:03}=\"\"", "a".repeat(n)))
            .collect::<String>()
    };
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\"{}/>",
        names(16_000)
    );
    assert!(svg.len() <= 16 << 20);
    assert_eq!(code(&sanitize(&svg, &Profile::Svg)), E_BUDGET);
    let html = format!("<b{}>", names(16_000));
    assert_eq!(code(&sanitize(&html, &module())), E_BUDGET);
    let just = format!("<b {}=\"\">", "a".repeat(256));
    assert!(sanitize(&just, &module()).is_ok());
    let over = format!("<b {}=\"\">", "a".repeat(257));
    assert_eq!(code(&sanitize(&over, &module())), E_BUDGET);
}
