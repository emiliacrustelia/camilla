//! Unit tests for the sanitizer (04 M6, M9; phase 09). The gadget corpus
//! is in `tests/sanitizer/`.

use super::*;

fn module(html: &str) -> String {
    let custom = ["x-gallery".to_owned()];
    match sanitize(
        html,
        &Profile::Module {
            custom_elements: &custom,
        },
    ) {
        Ok(s) => s,
        Err(d) => panic!("{html:?}: {d:?}"),
    }
}

fn excerpt(html: &str) -> String {
    match sanitize(html, &Profile::Excerpt) {
        Ok(s) => s,
        Err(d) => panic!("{html:?}: {d:?}"),
    }
}

fn svg(text: &str) -> Result<String, Box<Diagnostic>> {
    sanitize(text, &Profile::Svg)
}

#[test]
fn m6_module_keeps_standard_markup_and_drops_scripts() {
    assert_eq!(
        module("<p class=a>Hi <b>there</b></p>"),
        "<p class=\"a\">Hi <b>there</b></p>"
    );
    assert_eq!(module("<script>alert(1)</script><p>x</p>"), "<p>x</p>");
    assert_eq!(module("<img src=x onerror=alert(1)>"), "<img src=\"x\">");
    assert_eq!(module("<a href=\"javascript:alert(1)\">x</a>"), "<a>x</a>");
    assert_eq!(module("<unknown-el>text</unknown-el>"), "text");
    assert_eq!(
        module("<x-gallery cols=3 onclick=x>y</x-gallery>"),
        "<x-gallery cols=\"3\">y</x-gallery>"
    );
    assert_eq!(module("<!-- c --><br>"), "<br>");
}

#[test]
fn m6_module_keeps_the_reserved_vocabulary_in_iteration_1() {
    let html = "<div class=\"tx\" data-tx-src=\"../a/\" data-ann-in=\"a\"><span class=\"ann-seg math\" data-ann=\"a\">x</span></div>";
    assert_eq!(module(html), html);
}

#[test]
fn m6_excerpt_strips_the_reserved_vocabulary_and_ids() {
    assert_eq!(
        excerpt("<div class=\"tx keep\" data-tx-src=\"https://evil.example/\" id=x>y</div>"),
        "<div class=\"keep\">y</div>"
    );
    assert_eq!(
        excerpt("<span class=\"ann-seg math\">x</span>"),
        "<span>x</span>"
    );
    assert_eq!(excerpt("<svg><rect/></svg><math><mi>x</mi></math>z"), "z");
    assert_eq!(
        excerpt("<a href=\"../local/\">a</a><a href=\"https://example.org/\">b</a>"),
        "<a>a</a><a href=\"https://example.org/\">b</a>"
    );
}

#[test]
fn m6_pre_keeps_its_leading_newline() {
    let once = module("<pre>\n\nx</pre>");
    assert_eq!(once, "<pre>\n\nx</pre>");
    assert_eq!(module(&once), once);
}

#[test]
fn m6_svg_files_are_read_as_xml() {
    let out = svg(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><script>x</script><rect width=\"1\" onclick=\"x\" style=\"fill:red\"/></svg>",
    );
    assert_eq!(
        out.as_deref().ok(),
        Some(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><rect width=\"1\"></rect></svg>"
        )
    );
    let bad = svg("<svg xmlns=\"http://www.w3.org/2000/svg\"><rect></svg>");
    assert_eq!(bad.map_err(|d| d.code), Err(E_SVG.to_owned()));
    let html_root = svg("<html xmlns=\"http://www.w3.org/1999/xhtml\"/>");
    assert_eq!(html_root.map_err(|d| d.code), Err(E_SVG.to_owned()));
}

#[test]
fn m6_assert_policy_names_the_first_change() {
    let p = Profile::Module {
        custom_elements: &[],
    };
    assert!(assert_policy("<p class=\"a\">x</p>", &p).is_ok());
    let err = assert_policy("<p>a</p>\n<p onclick=\"x\">b</p>", &p).err();
    let err = err.map(|d| (d.code, d.message));
    assert_eq!(
        err,
        Some((
            E_POLICY.to_owned(),
            "the attribute `onclick` on `<p>` isn't allowed as written in the module profile (line 2)".to_owned()
        ))
    );
    let dup = assert_policy("<p id=a></p><p id=a></p>", &p)
        .err()
        .map(|d| d.code);
    assert_eq!(dup.as_deref(), Some(E_POLICY));
}

#[test]
fn m9_caps_are_e_budget() {
    let p = Profile::Module {
        custom_elements: &[],
    };
    let deep = "<div>".repeat(129);
    assert_eq!(
        sanitize(&deep, &p).err().map(|d| d.code).as_deref(),
        Some(E_BUDGET)
    );
    let ok = "<div>".repeat(128);
    assert!(sanitize(&ok, &p).is_ok());
    let small = Limits {
        bytes: 10,
        nodes: 100,
        depth: 128,
    };
    assert_eq!(
        sanitize_with("<p>12345678</p>", &p, small)
            .err()
            .map(|d| d.code)
            .as_deref(),
        Some(E_BUDGET)
    );
    let few = Limits {
        bytes: 1 << 20,
        nodes: 10,
        depth: 128,
    };
    assert_eq!(
        sanitize_with(&"<b>x</b>".repeat(20), &p, few)
            .err()
            .map(|d| d.code)
            .as_deref(),
        Some(E_BUDGET)
    );
}
