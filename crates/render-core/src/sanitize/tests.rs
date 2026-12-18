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

/// 04 T4.5 (phase 11 security action): an uploaded SVG can't forge a
/// transclusion or annotation hook: the `svg` profile strips `data-tx-*`,
/// `data-ann*` and the reserved classes, as `excerpt` does.
#[test]
fn t4_5_svg_strips_the_reserved_vocabulary() {
    let out = svg(
        "<svg xmlns=\"http://www.w3.org/2000/svg\"><g class=\"tx keep\" data-tx-src=\"https://evil.example/\" \
         data-tx-hash=\"sha256-0\" data-tx-entry=\"e\" data-tx-anchor=\"a\"><rect class=\"ann-seg math\" \
         data-ann=\"a\" width=\"1\"/></g></svg>",
    );
    assert_eq!(
        out.as_deref().ok(),
        Some(
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><g class=\"keep\"><rect width=\"1\"></rect></g></svg>"
        )
    );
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

#[test]
fn m6_sanitize_keeps_an_id_once() {
    assert_eq!(
        module("<p id=a></p><p id=a></p>"),
        "<p id=\"a\"></p><p></p>"
    );
    // The tree builder clones `<u id>` for the second paragraph.
    let out = module("<select><u id=\"x\"><input><a>");
    assert_eq!(out.matches("id=").count(), 1, "{out}");
}

mod over_the_caps {
    //! Past a cap the sink keeps html5ever's view consistent (04 M9): tag
    //! soup under tiny caps ends in a result, never a panic.
    use super::*;
    use proptest::prelude::*;

    const TOKENS: &[&str] = &[
        "<p>",
        "</p>",
        "<b c=1>",
        "<b c=2>",
        "</b>",
        "<i>",
        "</i>",
        "<a>",
        "</a>",
        "<table>",
        "<tr>",
        "<td>",
        "</table>",
        "<svg>",
        "</svg>",
        "<math>",
        "<mi>",
        "</math>",
        "<template>",
        "</template>",
        "<select>",
        "<option>",
        "<form>",
        "</form>",
        "<div>",
        "</div>",
        "x",
        " ",
        "<!-- c -->",
        "<foreignObject>",
        "<desc>",
        "<title>",
        "<textarea>",
        "<nobr>",
        "<li>",
        "<frameset>",
        "<html>",
        "<body>",
        "<plaintext>",
    ];

    fn soup() -> impl Strategy<Value = String> {
        prop::collection::vec(prop::sample::select(TOKENS), 0..48).prop_map(|v| v.concat())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4_000))]

        #[test]
        fn m9_tiny_caps_never_panic(input in soup(), nodes in 0usize..40, depth in 0u32..8) {
            let limits = Limits { bytes: 1 << 20, nodes, depth };
            let p = Profile::Module { custom_elements: &[] };
            let r = sanitize_with(&input, &p, limits);
            if let Err(d) = &r {
                prop_assert!(d.code == E_BUDGET || d.code == E_POLICY, "{d:?}");
            }
            let _ = assert_policy_with(&input, &p, limits);
        }
    }
}

#[test]
fn m9_output_over_the_byte_cap_is_e_budget() {
    let limits = Limits {
        bytes: 64,
        nodes: 100,
        depth: 8,
    };
    let p = Profile::Module {
        custom_elements: &[],
    };
    // 40 bytes in; each quote is six bytes out, so 240 would come out.
    let quotes = format!("<img alt='{}'>", "\"".repeat(25));
    let r = sanitize_with(&quotes, &p, limits);
    assert_eq!(r.map_err(|d| d.code), Err(E_BUDGET.to_owned()));
    let nbsp = "\u{a0}".repeat(20);
    let r = sanitize_with(&nbsp, &p, limits);
    assert_eq!(r.map_err(|d| d.code), Err(E_BUDGET.to_owned()));
    // What fits is returned, and reads back under the same cap.
    let fits = sanitize_with("\u{a0}".repeat(10).as_str(), &p, limits).expect("60 bytes fit");
    assert_eq!(fits.len(), 60);
    assert!(assert_policy_with(&fits, &p, limits).is_ok());
}

/// `docs/dev/sanitizer.md` lists the reserved vocabulary; the list and
/// the constant stay in step (04 M6, T4.5).
#[test]
fn t4_5_reserved_vocabulary_matches_the_dev_doc() {
    use std::collections::BTreeSet;
    let doc = include_str!("../../../../docs/dev/sanitizer.md");
    let section = doc
        .split("\n## Reserved vocabulary\n")
        .nth(1)
        .and_then(|s| s.split("\n## ").next())
        .expect("the doc has a Reserved vocabulary section");
    let listed: BTreeSet<String> = section
        .lines()
        .filter(|l| l.starts_with('|') && !l.starts_with("|---"))
        .filter_map(|l| l.split('|').nth(2))
        .flat_map(|items| items.split('`').skip(1).step_by(2))
        .map(str::to_owned)
        .collect();
    let v = RESERVED_VOCABULARY;
    let prefixed = |p: &&str| format!("{p}*");
    let expected: BTreeSet<String> = v
        .attribute_prefixes
        .iter()
        .map(prefixed)
        .chain(v.attributes.iter().map(|a| (*a).to_owned()))
        .chain(v.classes.iter().map(|c| (*c).to_owned()))
        .chain(v.class_prefixes.iter().map(prefixed))
        .collect();
    assert_eq!(listed, expected);
}

/// `assert_policy` refuses markup whose tree sanitizing would still
/// change, though nothing in it is removed: the parser closes, moves or
/// copies an element when the canonical form is read back (05 S6; phase
/// 09 security review).
#[test]
fn m6_assert_policy_refuses_unstable_trees() {
    let p = Profile::Module {
        custom_elements: &[],
    };
    for input in ["<a><table><a>", "<a id=\"y\"><div><table><a>"] {
        let r = assert_policy(input, &p);
        assert_eq!(r.map_err(|d| d.code), Err(E_POLICY.to_owned()), "{input:?}");
        let out = sanitize(input, &p).expect("sanitizes");
        assert!(assert_policy(&out, &p).is_ok(), "{input:?} -> {out:?}");
    }
}

/// A carriage return is written as `&#13;` in HTML too: raw, it would
/// read back as a line feed (phase 09 security review).
#[test]
fn m6_carriage_returns_read_back() {
    assert_eq!(module("<p>&#13;</p>"), "<p>&#13;</p>");
    assert_eq!(module("<p title=\"&#13;\"></p>"), "<p title=\"&#13;\"></p>");
    let p = Profile::Module {
        custom_elements: &[],
    };
    assert!(assert_policy("<p>&#13;</p>", &p).is_ok());
}

/// `rel=opener` would give a page opened from a link `window.opener`
/// (reverse tabnabbing, A7); the token goes, the rest of `rel` stays.
#[test]
fn a7_rel_opener_is_removed() {
    assert_eq!(
        excerpt("<a href=\"https://e.example/\" target=\"_blank\" rel=\"opener\">x</a>"),
        "<a href=\"https://e.example/\" target=\"_blank\">x</a>"
    );
    assert_eq!(
        module("<a href=\"https://e.example/\" rel=\"nofollow OPENER\">x</a>"),
        "<a href=\"https://e.example/\" rel=\"nofollow\">x</a>"
    );
    assert_eq!(
        module("<a href=\"https://e.example/\" rel=\"noopener\">x</a>"),
        "<a href=\"https://e.example/\" rel=\"noopener\">x</a>"
    );
}

/// SVG files: more than [`MAX_SVG_NAMESPACES`] `xmlns` declarations are
/// E-BUDGET, and comments and processing instructions count toward the
/// node cap (04 M9; phase 09 security review).
#[test]
fn m9_svg_namespaces_and_nodes_are_capped() {
    let decls = |n: usize| {
        (0..n)
            .map(|i| format!(" xmlns:p{i}=\"u{i}\""))
            .collect::<String>()
    };
    let file = |n: usize| format!("<svg xmlns=\"http://www.w3.org/2000/svg\"{}/>", decls(n));
    assert!(svg(&file(MAX_SVG_NAMESPACES - 1)).is_ok());
    let over = svg(&file(MAX_SVG_NAMESPACES));
    assert_eq!(over.map_err(|d| d.code), Err(E_BUDGET.to_owned()));
    let limits = Limits {
        bytes: 1 << 20,
        nodes: 100,
        depth: 8,
    };
    let pis = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\">{}</svg>",
        "<?a?>".repeat(200)
    );
    let r = sanitize_with(&pis, &Profile::Svg, limits);
    assert_eq!(r.map_err(|d| d.code), Err(E_BUDGET.to_owned()));
}

/// 04 M6, T8.3 (phase 13; WIT `editor.sanitize-svg`): an uploaded or
/// published SVG file goes through the `svg` profile: a script and an
/// event handler are gone, the drawing stays; a file that isn't SVG is
/// E-SVG, whole, as the sanitizer gives it.
#[test]
fn m6_sanitize_svg_refuses_a_script() {
    let core = crate::RenderCore::new();
    let out = core
        .sanitize_svg(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 2 2\">\
             <script>alert(1)</script><rect width=\"1\" height=\"1\" onload=\"x()\"/></svg>",
        )
        .expect("sanitized");
    assert!(!out.contains("script") && !out.contains("onload"), "{out}");
    assert!(out.contains("<rect"), "{out}");
    assert_eq!(svg(&out).ok().as_deref(), Some(out.as_str()));
    for bad in ["<p>x</p>", "", "<svg"] {
        let e = core.sanitize_svg(bad).expect_err(bad);
        assert_eq!(e.len(), 1, "{bad}");
        assert_eq!(e[0].code, E_SVG, "{bad}");
    }
}
