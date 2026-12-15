//! The reparse differential's cases (04 M6, T4.4; phase 09 task 7,
//! decision F).
//!
//! `m6_differential_cases_are_written` writes
//! `target/sanitizer-differential/cases.json`: every gadget's output in
//! every profile, plus generated tag soup and SVG files, each with the
//! tree render-core's parser builds from that output (`outline`).
//! `tests/sanitizer-differential/run.mjs` parses the same outputs in
//! Chromium, Firefox and WebKit and compares the trees line by line: an
//! output that a browser reads differently is a parser differential, the
//! root of mutation XSS.
//!
//! The generated inputs come from a fixed-seed xorshift generator, so
//! every run writes the same file.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::PathBuf;

use render_core::sanitize::{outline, sanitize};
use serde_json::{Value, json};

use crate::corpus::{self, Kind};
use crate::gadgets::problems;

/// How many tag-soup inputs (each run as `module` and `excerpt`).
const HTML_INPUTS: usize = 1_600;
/// How many SVG files (each run as `svg` and, pasted, as `module`).
const SVG_INPUTS: usize = 600;

const SEED: u64 = 0x5EED_0009_C0DE_F00D;

/// xorshift64*, enough for a fixed corpus.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap()
    }

    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len())]
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// Tags for the soup: allowed and refused HTML, formatting elements (the
/// adoption agency), tables (foster parenting), lists and ruby (implied
/// end tags), raw text and RCDATA, `template`, forms, SVG and MathML with
/// their integration points, and custom elements.
const TAGS: &[&str] = &[
    "a",
    "abbr",
    "address",
    "annotation-xml",
    "article",
    "aside",
    "b",
    "big",
    "blockquote",
    "body",
    "br",
    "button",
    "caption",
    "center",
    "circle",
    "code",
    "col",
    "colgroup",
    "dd",
    "desc",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "em",
    "embed",
    "fieldset",
    "figcaption",
    "figure",
    "font",
    "foreignObject",
    "form",
    "frameset",
    "g",
    "h1",
    "h2",
    "h6",
    "head",
    "hgroup",
    "hr",
    "html",
    "i",
    "iframe",
    "image",
    "img",
    "input",
    "label",
    "li",
    "linearGradient",
    "listing",
    "main",
    "malignmark",
    "math",
    "menu",
    "mglyph",
    "mi",
    "mn",
    "mo",
    "ms",
    "mtext",
    "nav",
    "nobr",
    "noembed",
    "noframes",
    "noscript",
    "object",
    "ol",
    "optgroup",
    "option",
    "p",
    "path",
    "picture",
    "plaintext",
    "pre",
    "q",
    "rect",
    "rp",
    "rt",
    "ruby",
    "s",
    "script",
    "search",
    "section",
    "select",
    "set",
    "site-card",
    "site-slot",
    "small",
    "source",
    "span",
    "strike",
    "strong",
    "style",
    "sub",
    "summary",
    "svg",
    "table",
    "tbody",
    "td",
    "template",
    "text",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "tspan",
    "tt",
    "u",
    "ul",
    "use",
    "video",
    "wbr",
    "x-gallery",
    "x-other",
    "xmp",
];

/// Attribute names for the soup.
const ATTRS: &[&str] = &[
    "alt",
    "aria-label",
    "attributeName",
    "cite",
    "class",
    "color",
    "colspan",
    "data-ann",
    "data-field",
    "data-tx-src",
    "data-x",
    "definitionURL",
    "encoding",
    "face",
    "fill",
    "formaction",
    "href",
    "id",
    "is",
    "name",
    "onclick",
    "onerror",
    "poster",
    "rel",
    "shadowrootmode",
    "size",
    "src",
    "srcset",
    "style",
    "target",
    "title",
    "type",
    "value",
    "viewBox",
    "width",
    "xlink:href",
    "xml:lang",
    "xmlns",
    "xmlns:xlink",
];

/// Attribute values for the soup.
const VALUES: &[&str] = &[
    "",
    "x",
    "a b",
    "tx keep",
    "ann-seg math",
    "#g",
    "../a/",
    "https://example.org/",
    "//evil.example/",
    "javascript:alert(1)",
    " jav&#x09;ascript:alert(1)",
    "data:image/png;base64,AA",
    "data:text/html,<script>alert(1)</script>",
    "a.png 1x, b.png 2x",
    "url(#g)",
    "URL(https://evil.example/)",
    "text/html",
    "application/xhtml+xml",
    "open",
    "_blank",
    "red",
    "3",
    "</style><img src=x onerror=alert(1)>",
    "\"><svg onload=alert(1)>",
    "&amp;&lt;&gt;&quot;&#39;&nbsp;",
    "&notit;&amp",
    "\u{a0}\u{2028}",
    "x\u{0}y",
    "a\r\nb\tc",
    "`",
    "http://www.w3.org/2000/svg",
];

/// Text and stray markup for the soup.
const TEXTS: &[&str] = &[
    "x",
    "hello world",
    " ",
    "\n",
    "\n\n",
    "\t",
    "\r\n",
    "&amp;",
    "&lt;",
    "&gt;",
    "&nbsp;",
    "&#0;",
    "&#x80;",
    "&#x110000;",
    "&notin",
    "&notit;",
    "&amp",
    "&lt;script&gt;alert(1)&lt;/script&gt;",
    "\"",
    "'",
    "<",
    ">",
    "=",
    "`",
    "</",
    "<!--",
    "-->",
    "--!>",
    "<!-- c -->",
    "<![CDATA[x<y]]>",
    "]]>",
    "<?x?>",
    "<!DOCTYPE html>",
    "\u{0}",
    "\u{2028}",
    "\u{feff}",
    "\u{a0}",
    "é",
    "😀",
    "\\",
];

/// One soup attribute, quoted one of three ways.
fn soup_attr(rng: &mut Rng) -> String {
    let name = rng.pick(ATTRS);
    let value = rng.pick(VALUES);
    match rng.below(4) {
        0 => format!(" {name}=\"{}\"", value.replace('"', "&quot;")),
        1 => format!(" {name}='{}'", value.replace('\'', "&#39;")),
        2 => format!(
            " {name}={}",
            value.replace([' ', '>', '"', '\'', '\t', '\n', '\r'], "")
        ),
        _ => format!(" {name}"),
    }
}

/// Tag soup: start tags, end tags, text and comments.
fn soup(rng: &mut Rng) -> String {
    let mut out = String::new();
    for _ in 0..rng.below(28) + 1 {
        match rng.below(10) {
            0..=3 => {
                let tag = rng.pick(TAGS);
                out.push('<');
                if rng.one_in(8) {
                    out.push_str(&tag.to_ascii_uppercase());
                } else {
                    out.push_str(tag);
                }
                for _ in 0..rng.below(4) {
                    out.push_str(&soup_attr(rng));
                }
                out.push_str(if rng.one_in(6) { "/>" } else { ">" });
            }
            4..=5 => {
                out.push_str("</");
                out.push_str(rng.pick(TAGS));
                out.push('>');
            }
            _ => out.push_str(rng.pick(TEXTS)),
        }
    }
    out
}

/// Elements for the SVG files: the allowed subset, what is refused, and
/// other namespaces (by prefix).
const SVG_TAGS: &[&str] = &[
    "a",
    "animate",
    "animateTransform",
    "circle",
    "clipPath",
    "defs",
    "desc",
    "ellipse",
    "feGaussianBlur",
    "feImage",
    "filter",
    "foreignObject",
    "g",
    "image",
    "linearGradient",
    "marker",
    "mask",
    "metadata",
    "path",
    "pattern",
    "polygon",
    "radialGradient",
    "rect",
    "script",
    "set",
    "stop",
    "style",
    "switch",
    "symbol",
    "text",
    "textPath",
    "title",
    "tspan",
    "use",
    "html:div",
    "html:img",
    "html:style",
    "math:mi",
    "math:mtext",
    "inkscape:layer",
];

/// Attributes for the SVG files, with the values each may take.
const SVG_ATTRS: &[(&str, &[&str])] = &[
    ("class", &["tx", "keep", "ann-x math", "a b"]),
    ("d", &["M0 0L1 1", "M 1,2 C 3,4 5,6 7,8"]),
    (
        "data-tx-src",
        &["https://evil.example/", "../a/fragments.json"],
    ),
    ("data-x", &["1"]),
    (
        "fill",
        &[
            "red",
            "url(#g)",
            "URL(#g)",
            "url(https://evil.example/x)",
            "Url('//evil.example/y')",
        ],
    ),
    (
        "href",
        &[
            "#a",
            "https://evil.example/",
            "javascript:alert(1)",
            "data:image/png;base64,AA",
            "other.svg#x",
        ],
    ),
    ("id", &["a", "g", "m"]),
    ("onload", &["alert(1)"]),
    ("onclick", &["alert(1)"]),
    ("style", &["fill:red", "fill:url(https://evil.example/)"]),
    ("transform", &["rotate(45)", "translate(1 2)"]),
    ("viewBox", &["0 0 10 10"]),
    ("width", &["10", "1&#13;", "a&#9;b&#10;c"]),
    (
        "xlink:href",
        &[
            "#a",
            "javascript:alert(1)",
            "data:image/gif;base64,R0lGOD",
            "https://evil.example/x.svg#y",
        ],
    ),
    ("attributeName", &["href", "xlink:href", "onload"]),
    ("to", &["javascript:alert(1)"]),
    ("values", &["javascript:alert(1);#a"]),
    ("xml:space", &["preserve"]),
    ("inkscape:label", &["Layer 1"]),
    ("stroke-width", &["2"]),
];

/// Text for the SVG files, already written as XML.
const SVG_TEXTS: &[&str] = &[
    "t",
    "\n  ",
    " ",
    "&amp;",
    "&lt;script&gt;alert(1)&lt;/script&gt;",
    "&#x3C;img src=x onerror=alert(1)&#x3E;",
    "&#13;",
    "&#9;",
    "&quot;&apos;",
    "<![CDATA[<img src=x onerror=alert(1)>]]>",
    "<![CDATA[]]>",
    "<!-- c -->",
    "<?pi x?>",
    "é😀",
    "\u{a0}\u{2028}",
];

fn svg_element(rng: &mut Rng, depth: usize, out: &mut String) {
    let tag = rng.pick(SVG_TAGS);
    out.push('<');
    out.push_str(tag);
    let mut seen: Vec<&str> = Vec::new();
    for _ in 0..rng.below(4) {
        let (name, values) = rng.pick(SVG_ATTRS);
        if !seen.contains(&name) {
            seen.push(name);
            out.push_str(&format!(" {name}=\"{}\"", rng.pick(values)));
        }
    }
    let children = if depth >= 5 { 0 } else { rng.below(5) };
    if children == 0 && rng.one_in(2) {
        out.push_str("/>");
        return;
    }
    out.push('>');
    for _ in 0..children {
        if rng.one_in(3) {
            out.push_str(rng.pick(SVG_TEXTS));
        } else {
            svg_element(rng, depth + 1, out);
        }
    }
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

/// A well-formed SVG file with namespaced, refused and allowed content.
fn svg_file(rng: &mut Rng) -> String {
    let mut out = String::new();
    if rng.one_in(3) {
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    }
    if rng.one_in(4) {
        out.push_str("<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">\n");
    }
    out.push_str(concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\"",
        " xmlns:xlink=\"http://www.w3.org/1999/xlink\"",
        " xmlns:html=\"http://www.w3.org/1999/xhtml\"",
        " xmlns:math=\"http://www.w3.org/1998/Math/MathML\"",
        " xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\"",
    ));
    if rng.one_in(2) {
        out.push_str(" viewBox=\"0 0 10 10\"");
    }
    out.push('>');
    for _ in 0..rng.below(6) {
        if rng.one_in(4) {
            out.push_str(rng.pick(SVG_TEXTS));
        } else {
            svg_element(rng, 1, &mut out);
        }
    }
    out.push_str("</svg>");
    out
}

/// A generated input and the profiles it runs in.
pub(crate) struct Generated {
    pub name: String,
    pub input: String,
    pub kinds: &'static [Kind],
}

/// The generated inputs: tag soup, SVG files and the depth cases (04 M9:
/// 127 and 128 levels, the most a call takes).
pub(crate) fn generated() -> Vec<Generated> {
    let mut rng = Rng(SEED);
    let mut all = Vec::new();
    for i in 0..HTML_INPUTS {
        all.push(Generated {
            name: format!("soup_{i:04}"),
            input: soup(&mut rng),
            kinds: &[Kind::Module, Kind::Excerpt],
        });
    }
    for i in 0..SVG_INPUTS {
        all.push(Generated {
            name: format!("svg_file_{i:04}"),
            input: svg_file(&mut rng),
            kinds: &[Kind::Svg, Kind::Module],
        });
    }
    for n in [127, 128] {
        let deep = [
            ("div", "<div>".repeat(n), &[Kind::Module, Kind::Excerpt][..]),
            ("b", "<b>".repeat(n), &[Kind::Module, Kind::Excerpt][..]),
            (
                "inline_svg",
                format!("<svg>{}", "<g>".repeat(n - 1)),
                &[Kind::Module][..],
            ),
            (
                "svg_file",
                format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\">{}{}</svg>",
                    "<g>".repeat(n - 1),
                    "</g>".repeat(n - 1)
                ),
                &[Kind::Svg][..],
            ),
            (
                "table",
                format!(
                    "{}{}x",
                    "<div>".repeat(n % 4),
                    "<table><tr><td>".repeat(n / 4)
                ),
                &[Kind::Module, Kind::Excerpt][..],
            ),
        ];
        for (what, input, kinds) in deep {
            all.push(Generated {
                name: format!("depth_{what}_{n}"),
                input,
                kinds,
            });
        }
    }
    all
}

/// The workspace's `target/sanitizer-differential/cases.json`.
fn cases_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/sanitizer-differential")
        .join("cases.json")
}

fn case(kind: Kind, name: &str, output: &str) -> Value {
    let tree = outline(output, &kind.profile())
        .unwrap_or_else(|d| panic!("{name} [{}]: outline: {}", kind.name(), d.code));
    json!({
        "profile": kind.name(),
        "name": name,
        "output": output,
        "outline": tree,
    })
}

#[test]
fn m6_differential_cases_are_written() {
    let mut cases = Vec::new();
    for g in corpus::all() {
        for kind in Kind::ALL {
            if let Ok(out) = sanitize(g.input, &kind.profile()) {
                cases.push(case(kind, g.name, &out));
            }
        }
    }
    let gadget_cases = cases.len();
    let inputs = generated();
    assert!(inputs.len() >= 2_000, "{} generated inputs", inputs.len());
    for g in &inputs {
        for &kind in g.kinds {
            if let Ok(out) = sanitize(&g.input, &kind.profile()) {
                cases.push(case(kind, &g.name, &out));
            }
        }
    }
    // Most generated input must reach the browsers: a generator that
    // only made errors would compare nothing.
    let svg_cases = cases
        .iter()
        .skip(gadget_cases)
        .filter(|c| c["profile"] == "svg")
        .count();
    assert!(svg_cases >= SVG_INPUTS * 9 / 10, "{svg_cases} svg cases");
    assert!(
        cases.len() >= 2 * HTML_INPUTS + SVG_INPUTS,
        "{} cases",
        cases.len()
    );
    for n in [127, 128] {
        for what in ["div", "inline_svg", "svg_file"] {
            let name = format!("depth_{what}_{n}");
            assert!(
                cases.iter().any(|c| c["name"] == name.as_str()),
                "{name} has no case"
            );
        }
    }

    let lines: Vec<String> = cases.iter().map(Value::to_string).collect();
    let path = cases_path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, format!("[\n{}\n]\n", lines.join(",\n"))).unwrap();
}

#[test]
fn m6_generated_inputs_are_neutralized() {
    let mut found = Vec::new();
    for g in generated() {
        for &kind in g.kinds {
            if let Ok(out) = sanitize(&g.input, &kind.profile()) {
                for p in problems(kind, &out) {
                    found.push(format!(
                        "{} [{}]: {p}\n    input:  {:?}\n    output: {out:?}",
                        g.name,
                        kind.name(),
                        g.input
                    ));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "{} problem(s):\n{}",
        found.len(),
        found.join("\n")
    );
}
