//! Idempotence (04 M6; phase 09 decision E): for every profile,
//! `sanitize(sanitize(x)) == sanitize(x)`, and `assert_policy` accepts what
//! `sanitize` returns. At least 10,000 generated cases per profile.
//!
//! HTML input is tag soup from a vocabulary that mixes allowed and refused
//! elements, raw-text elements, SVG and MathML integration points, tables
//! and formatting elements, so the tree builder's repairs (foster
//! parenting, reconstruction, adoption) all run. SVG input is a generated
//! element tree written as XML, so most of it is well-formed.

use proptest::prelude::*;
use render_core::sanitize::{Profile, assert_policy, outline, sanitize};

const CASES: u32 = 10_000;

const TAGS: &[&str] = &[
    "a",
    "annotation-xml",
    "b",
    "blockquote",
    "br",
    "button",
    "caption",
    "code",
    "col",
    "desc",
    "details",
    "div",
    "em",
    "embed",
    "font",
    "foreignObject",
    "form",
    "g",
    "i",
    "iframe",
    "image",
    "img",
    "input",
    "li",
    "listing",
    "malignmark",
    "math",
    "mglyph",
    "mi",
    "mo",
    "mtext",
    "noembed",
    "noscript",
    "object",
    "ol",
    "option",
    "p",
    "path",
    "plaintext",
    "pre",
    "rect",
    "ruby",
    "rt",
    "script",
    "select",
    "set",
    "site-slot",
    "span",
    "style",
    "summary",
    "svg",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "th",
    "title",
    "tr",
    "u",
    "ul",
    "use",
    "x-gallery",
    "xmp",
];

const ATTRS: &[&str] = &[
    "class",
    "data-ann",
    "data-field",
    "data-tx-src",
    "data-x",
    "encoding",
    "fill",
    "height",
    "href",
    "id",
    "is",
    "name",
    "onclick",
    "onerror",
    "shadowrootmode",
    "src",
    "srcset",
    "style",
    "target",
    "type",
    "value",
    "viewBox",
    "width",
    "xlink:href",
];

const VALUES: &[&str] = &[
    "",
    "\"",
    "'",
    "#a",
    "&#106;avascript:x",
    "../a/",
    "</style><img src=x onerror=y>",
    "<",
    "a b",
    "ann-seg math",
    "data:image/png;base64,AA",
    "https://e.example/",
    "java\tscript:x",
    "javascript:alert(1)",
    "open",
    "text/html",
    "tx",
    "url(#a)",
    "url(x.svg)",
    "x",
];

const TEXTS: &[&str] = &[
    "x",
    " ",
    "\n",
    "&amp;",
    "&lt;",
    "&nbsp;",
    "\u{a0}",
    "&#0;",
    "]]>",
    "</",
    "<!--",
    "-->",
    "\0",
    "<![CDATA[x]]>",
    "&",
    "<!DOCTYPE html>",
    "<?x?>",
    "\r\n",
];

fn attr() -> impl Strategy<Value = String> {
    (
        prop::sample::select(ATTRS),
        prop::sample::select(VALUES),
        0..3u8,
    )
        .prop_map(|(n, v, q)| match q {
            0 => format!(" {n}=\"{}\"", v.replace('"', "&quot;")),
            1 => format!(" {n}='{}'", v.replace('\'', "&#39;")),
            _ => format!(" {n}={}", v.replace([' ', '>', '"', '\''], "")),
        })
}

fn token() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => (prop::sample::select(TAGS), prop::collection::vec(attr(), 0..3), any::<bool>())
            .prop_map(|(t, a, close)| format!("<{t}{}{}>", a.concat(), if close { "/" } else { "" })),
        2 => prop::sample::select(TAGS).prop_map(|t| format!("</{t}>")),
        3 => prop::sample::select(TEXTS).prop_map(str::to_owned),
        1 => Just("<!-- c -->".to_owned()),
    ]
}

fn soup() -> impl Strategy<Value = String> {
    prop::collection::vec(token(), 0..24).prop_map(|v| v.concat())
}

const SVG_TAGS: &[&str] = &[
    "a",
    "animate",
    "circle",
    "clipPath",
    "defs",
    "desc",
    "foreignObject",
    "g",
    "image",
    "linearGradient",
    "metadata",
    "path",
    "rect",
    "script",
    "set",
    "stop",
    "style",
    "switch",
    "text",
    "title",
    "tspan",
    "use",
    "html:p",
    "x:y",
];

const SVG_ATTRS: &[&str] = &[
    "class",
    "d",
    "data-ann",
    "fill",
    "href",
    "id",
    "onload",
    "style",
    "transform",
    "viewBox",
    "width",
    "xlink:href",
    "x:z",
];

#[derive(Debug, Clone)]
enum Node {
    Text(String),
    Element(&'static str, Vec<(&'static str, &'static str)>, Vec<Node>),
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn write(n: &Node, out: &mut String) {
    match n {
        Node::Text(t) => out.push_str(&xml_escape(t)),
        Node::Element(name, attrs, children) => {
            out.push('<');
            out.push_str(name);
            let mut seen: Vec<&str> = Vec::new();
            for (a, v) in attrs {
                if !seen.contains(a) {
                    seen.push(a);
                    out.push_str(&format!(" {a}=\"{}\"", xml_escape(v)));
                }
            }
            out.push('>');
            for c in children {
                write(c, out);
            }
            out.push_str(&format!("</{name}>"));
        }
    }
}

fn svg_node() -> impl Strategy<Value = Node> {
    let leaf = prop::sample::select(TEXTS)
        .prop_map(|t| Node::Text(t.replace(['\0', '\r'], "")))
        .boxed();
    leaf.prop_recursive(4, 32, 4, |inner| {
        (
            prop::sample::select(SVG_TAGS),
            prop::collection::vec(
                (
                    prop::sample::select(SVG_ATTRS),
                    prop::sample::select(VALUES),
                ),
                0..3,
            ),
            prop::collection::vec(inner, 0..4),
        )
            .prop_map(|(t, a, c)| Node::Element(t, a, c))
    })
}

fn svg_file() -> impl Strategy<Value = String> {
    prop::collection::vec(svg_node(), 0..4).prop_map(|children| {
        let mut out = String::from(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:html=\"http://www.w3.org/1999/xhtml\" xmlns:x=\"urn:x\" viewBox=\"0 0 1 1\">",
        );
        for c in &children {
            write(c, &mut out);
        }
        out.push_str("</svg>");
        out
    })
}

/// The property, for one input and profile. Also: what `assert_policy`
/// accepts, sanitizing leaves as the same tree (05 S6).
fn holds(input: &str, profile: &Profile<'_>) -> Result<(), TestCaseError> {
    if assert_policy(input, profile).is_ok() {
        let fail = |d: Box<render_core::Diagnostic>| TestCaseError::fail(format!("{d:?}"));
        let out = sanitize(input, profile).map_err(fail)?;
        prop_assert_eq!(
            outline(input, profile).map_err(fail)?,
            outline(&out, profile).map_err(fail)?,
            "assert_policy accepted {:?}, sanitized to {:?}",
            input,
            out
        );
    }
    let Ok(once) = sanitize(input, profile) else {
        // E-BUDGET, E-SVG or an unstable output (E-POLICY): refused, so
        // nothing to repeat.
        return Ok(());
    };
    let twice = sanitize(&once, profile).map_err(|d| TestCaseError::fail(format!("{d:?}")))?;
    prop_assert_eq!(&twice, &once, "input {:?}", input);
    let policy = assert_policy(&once, profile);
    prop_assert!(
        policy.is_ok(),
        "input {:?} output {:?}: {:?}",
        input,
        once,
        policy
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(CASES))]

    #[test]
    fn m6_idempotent_module(input in soup()) {
        let custom = ["x-gallery".to_owned()];
        holds(&input, &Profile::Module { custom_elements: &custom })?;
    }

    #[test]
    fn m6_idempotent_excerpt(input in soup()) {
        holds(&input, &Profile::Excerpt)?;
    }

    #[test]
    fn m6_idempotent_svg(input in svg_file()) {
        holds(&input, &Profile::Svg)?;
    }
}

/// Most generated SVG files are well-formed, so the property is tested on
/// real output, not only on refusals.
#[test]
fn m6_generated_svg_is_mostly_accepted() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let strategy = svg_file();
    let mut ok = 0;
    for _ in 0..500 {
        let Ok(tree) = strategy.new_tree(&mut runner) else {
            continue;
        };
        if sanitize(&tree.current(), &Profile::Svg).is_ok() {
            ok += 1;
        }
    }
    assert!(ok > 400, "only {ok} of 500 generated files were accepted");
}
