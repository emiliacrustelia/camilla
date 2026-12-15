//! The gadget corpus (04 M6, T4.4, T4.5, T8.3, T8.7, M9; phase 09 task 6).
//!
//! Every gadget in [`corpus`] runs through all three profiles, and every
//! output is checked *structurally*: [`assert_neutralized`] reads the
//! output back with the profile's own parser (`outline`) and looks for
//! anything that runs script, loads from elsewhere, confuses namespaces or
//! carries the runtime vocabulary where the profile forbids it. Then the
//! output must be stable (`sanitize(output) == output`) and pass
//! `assert_policy`. Exact outputs pin the intent where it matters.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use render_core::annotate::E_BUDGET;
use render_core::sanitize::{E_SVG, MAX_DEPTH, MAX_INPUT_BYTES, assert_policy, outline, sanitize};

use crate::corpus::{self, Gadget, Kind, Svg};

/// HTML elements no profile may output: scripts, raw text and RCDATA,
/// template contents, embedded documents, document metadata and forms
/// (04 M6; phase 09 decision C).
const DROPPED_HTML: &[&str] = &[
    "applet",
    "base",
    "basefont",
    "bgsound",
    "embed",
    "form",
    "frame",
    "frameset",
    "iframe",
    "isindex",
    "link",
    "meta",
    "noembed",
    "noframes",
    "noscript",
    "object",
    "param",
    "plaintext",
    "script",
    "style",
    "template",
    "textarea",
    "title",
    "xmp",
];

/// SVG elements no profile may output: script, style, foreign content and
/// animation (T8.3; RUSTSEC-2026-0213).
fn dropped_svg(name: &str) -> bool {
    name.starts_with("animate")
        || matches!(
            name,
            "set" | "foreignObject" | "script" | "style" | "discard" | "handler" | "listener"
        )
}

/// Attributes no profile may output (04 M6).
const DROPPED_ATTRS: &[&str] = &["style", "srcdoc", "formaction", "action", "is", "ping"];

/// Attributes whose value a browser reads as a URL. (`to`, `from`,
/// `values` and `by` write URLs only on animation elements, which no
/// output may hold.)
const URL_ATTRS: &[&str] = &[
    "action",
    "archive",
    "background",
    "cite",
    "classid",
    "codebase",
    "data",
    "dynsrc",
    "formaction",
    "href",
    "icon",
    "longdesc",
    "lowsrc",
    "manifest",
    "poster",
    "profile",
    "src",
    "srcset",
    "usemap",
    "xlink:href",
    "xml:base",
];

/// The value as the URL parser reads it: C0 controls and spaces trimmed,
/// tabs and line breaks removed, lowercased.
fn url_view(value: &str) -> String {
    value
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect::<String>()
        .to_ascii_lowercase()
}

/// A raster `data:` image (`data:image/png;…`).
fn raster_data(url: &str) -> bool {
    ["png", "jpeg", "jpg", "gif", "webp", "avif"]
        .iter()
        .any(|t| {
            url.strip_prefix("data:image/")
                .and_then(|r| r.strip_prefix(t))
                .is_some_and(|r| r.starts_with([';', ',']))
        })
}

/// A URL that runs script or carries a document.
fn scripted(url: &str) -> bool {
    ["javascript:", "vbscript:", "data:"]
        .iter()
        .any(|s| url.starts_with(s))
}

/// The page runtime's reserved attributes (04 T4.5), spelled out here so
/// the test doesn't trust the constant it checks.
fn reserved_attr(name: &str) -> bool {
    name.starts_with("data-tx-")
        || name.starts_with("data-ann")
        || matches!(name, "data-requires-js" | "data-field")
}

/// The reserved classes (04 T4.5). Class names are case-sensitive in a
/// no-quirks page, which every published page is.
fn reserved_class(token: &str) -> bool {
    matches!(token, "tx" | "math") || token.starts_with("ann-")
}

/// Whether every `url(…)` in a value points into the document.
fn paint_local(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    // CSS image functions that take a URL as a string (phase 09 security
    // review).
    let loads = ["image-set(", "cross-fade(", "image(", "src(", "element("]
        .iter()
        .any(|f| lower.contains(f));
    !loads
        && lower.match_indices("url(").all(|(i, _)| {
            lower[i + 4..]
                .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'')
                .starts_with('#')
        })
}

/// One line of `outline`.
enum Line {
    Element {
        depth: usize,
        ns: String,
        name: String,
    },
    Attr {
        name: String,
        value: String,
    },
    Text {
        depth: usize,
    },
}

fn parse_line(line: &str) -> Line {
    fn bad(line: &str) -> ! {
        panic!("unexpected outline line {line:?}")
    }
    let (depth, rest) = line.split_once(' ').unwrap_or_else(|| bad(line));
    let depth: usize = depth.parse().unwrap_or_else(|_| bad(line));
    let (kind, rest) = rest.split_once(' ').unwrap_or_else(|| bad(line));
    match kind {
        "element" => {
            let (ns, name) = rest.split_once(' ').unwrap_or_else(|| bad(line));
            Line::Element {
                depth,
                ns: ns.to_owned(),
                name: name.to_owned(),
            }
        }
        "attr" => {
            let (name, json) = rest.split_once(' ').unwrap_or_else(|| bad(line));
            Line::Attr {
                name: name.to_owned(),
                value: serde_json::from_str(json).unwrap_or_else(|_| bad(line)),
            }
        }
        "text" => Line::Text { depth },
        _ => bad(line),
    }
}

/// What is wrong with `output` as `kind`'s output; empty when it is
/// neutralized (04 M6, T4.4, T4.5, T8.3, T8.7).
pub(crate) fn problems(kind: Kind, output: &str) -> Vec<String> {
    let profile = kind.profile();
    let lines = match outline(output, &profile) {
        Ok(l) => l,
        Err(d) => {
            return vec![format!(
                "the output doesn't parse: {} {}",
                d.code, d.message
            )];
        }
    };
    let mut found = Vec::new();
    // The open elements, by depth: (namespace, name).
    let mut open: Vec<(String, String)> = Vec::new();
    for line in &lines {
        match parse_line(line) {
            Line::Element { depth, ns, name } => {
                open.truncate(depth);
                let parent = open.last().map(|(n, e)| (n.as_str(), e.as_str()));
                element_problems(kind, depth, &ns, &name, parent, &mut found);
                open.push((ns, name));
            }
            Line::Attr { name, value } => {
                let (ns, el) = open.last().cloned().unwrap_or_default();
                attr_problems(kind, &ns, &el, &name, &value, &mut found);
            }
            Line::Text { depth } => open.truncate(depth),
        }
    }
    match sanitize(output, &profile) {
        Ok(again) if again == output => {}
        Ok(again) => found.push(format!("not stable: sanitizing again gives {again:?}")),
        Err(d) => found.push(format!("sanitizing again fails: {} {}", d.code, d.message)),
    }
    if let Err(d) = assert_policy(output, &profile) {
        found.push(format!("assert_policy: {} {}", d.code, d.message));
    }
    found
}

fn element_problems(
    kind: Kind,
    depth: usize,
    ns: &str,
    name: &str,
    parent: Option<(&str, &str)>,
    found: &mut Vec<String>,
) {
    let mut bad = |why: String| found.push(why);
    if matches!(parent, Some(("svg", "title" | "desc"))) {
        bad(format!("`<{name}>` inside SVG `title` or `desc`"));
    }
    match ns {
        "html" => {
            if DROPPED_HTML.contains(&name) {
                bad(format!("`<{name}>` kept"));
            }
            if kind == Kind::Svg {
                bad(format!("HTML `<{name}>` in an SVG file"));
            }
            if kind == Kind::Excerpt && name.contains('-') {
                bad(format!("custom element `<{name}>` in excerpt"));
            }
            if parent.is_some_and(|(n, _)| n == "svg") {
                bad(format!("HTML `<{name}>` under SVG"));
            }
        }
        "svg" => {
            if kind == Kind::Excerpt {
                bad(format!("SVG `<{name}>` in excerpt"));
            }
            if dropped_svg(name) {
                bad(format!("SVG `<{name}>` kept"));
            }
            if parent.is_none_or(|(n, _)| n != "svg") && name != "svg" {
                bad(format!("SVG `<{name}>` outside `<svg>`"));
            }
            if kind == Kind::Svg && depth == 0 && name != "svg" {
                bad(format!("the root is `<{name}>`"));
            }
        }
        "mathml" => bad(format!("MathML `<{name}>` kept")),
        other => bad(format!("`<{name}>` in namespace {other}")),
    }
}

fn attr_problems(kind: Kind, ns: &str, el: &str, name: &str, value: &str, found: &mut Vec<String>) {
    let mut bad = |why: String| found.push(format!("`{name}` on `<{el}>`: {why}"));
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("on") {
        bad("event handler".to_owned());
    }
    if DROPPED_ATTRS.contains(&lower.as_str()) {
        bad("refused attribute".to_owned());
    }
    if URL_ATTRS.contains(&lower.as_str()) {
        let raster_ok = match (ns, el, lower.as_str()) {
            ("html", "img", "src") => kind == Kind::Module,
            ("svg", "image", "href" | "xlink:href") => kind != Kind::Excerpt,
            _ => false,
        };
        let urls: Vec<String> = if lower == "srcset" {
            value.split(',').map(url_view).collect()
        } else {
            vec![url_view(value)]
        };
        for url in urls {
            if scripted(&url) && !(raster_ok && raster_data(&url)) {
                bad(format!("scripted URL {value:?}"));
            }
        }
    }
    if lower == "rel"
        && value
            .split_ascii_whitespace()
            .any(|t| t.eq_ignore_ascii_case("opener"))
    {
        bad("`rel=opener` (reverse tabnabbing, A7)".to_owned());
    }
    if ns == "svg" {
        if matches!(lower.as_str(), "href" | "xlink:href") {
            let url = url_view(value);
            if !url.starts_with('#') && !(el == "image" && raster_data(&url)) {
                bad(format!("SVG reference out of the document {value:?}"));
            }
        }
        // `data-*` and `aria-*` (module) are inert text, not CSS.
        let inert = lower.starts_with("data-") || lower.starts_with("aria-");
        if !inert && !paint_local(value) {
            bad(format!("a CSS value that loads something {value:?}"));
        }
    }
    match kind {
        Kind::Excerpt if matches!(lower.as_str(), "id" | "name") => {
            bad("DOM clobbering carrier in excerpt (T8.7)".to_owned());
        }
        Kind::Excerpt | Kind::Svg if lower.starts_with("data-") => {
            bad("`data-*` outside module".to_owned());
        }
        _ => {}
    }
    if kind != Kind::Module {
        if reserved_attr(&lower) {
            bad("reserved runtime attribute (T4.5)".to_owned());
        }
        if lower == "class" && value.split_ascii_whitespace().any(reserved_class) {
            bad(format!("reserved runtime class (T4.5) in {value:?}"));
        }
    }
}

/// Panics unless `output` is neutralized as `kind`'s output.
#[track_caller]
pub(crate) fn assert_neutralized(kind: Kind, output: &str) {
    let found = problems(kind, output);
    assert!(
        found.is_empty(),
        "{} output {output:?} isn't neutralized:\n  {}",
        kind.name(),
        found.join("\n  ")
    );
}

/// What is wrong with one gadget in every profile.
fn gadget_problems(g: &Gadget) -> Vec<String> {
    let mut found = Vec::new();
    for kind in Kind::ALL {
        let label = format!("{} [{}]", g.name, kind.name());
        match sanitize(g.input, &kind.profile()) {
            Ok(out) => {
                if kind == Kind::Svg && g.svg == Svg::Refuses {
                    found.push(format!("{label}: read, but should be refused with E-SVG"));
                }
                for p in problems(kind, &out) {
                    found.push(format!(
                        "{label}: {p}\n    input:  {:?}\n    output: {out:?}",
                        g.input
                    ));
                }
            }
            Err(d) => {
                let expected = kind == Kind::Svg && g.svg != Svg::Reads && d.code == E_SVG;
                if !expected {
                    found.push(format!("{label}: {} {}", d.code, d.message));
                }
            }
        }
    }
    found
}

#[track_caller]
fn assert_group(group: &[Gadget]) {
    let found: Vec<String> = group.iter().flat_map(gadget_problems).collect();
    assert!(
        found.is_empty(),
        "{} problem(s):\n{}",
        found.len(),
        found.join("\n")
    );
}

/// `sanitize(gadget, kind)`, which must succeed.
fn clean(name: &str, kind: Kind) -> String {
    let g = corpus::gadget(name);
    sanitize(g.input, &kind.profile())
        .unwrap_or_else(|d| panic!("{name} [{}]: {} {}", kind.name(), d.code, d.message))
}

/// Exact outputs, `(gadget, profile, output)`.
#[track_caller]
fn assert_outputs(cases: &[(&str, Kind, &str)]) {
    for &(name, kind, expected) in cases {
        assert_eq!(clean(name, kind), expected, "{name} [{}]", kind.name());
    }
}

const M: Kind = Kind::Module;
const E: Kind = Kind::Excerpt;
const S: Kind = Kind::Svg;

#[test]
fn m6_every_gadget_is_neutralized_in_every_profile() {
    let all: Vec<Gadget> = corpus::all().copied().collect();
    assert!(all.len() >= 150, "the corpus shrank to {}", all.len());
    assert_group(&all);
}

#[test]
fn t4_4_ammonia_advisory_inputs_are_neutralized() {
    assert_group(corpus::ADVISORIES);
    assert_outputs(&[
        // RUSTSEC-2025-0071: `<p>` leaves the SVG, so `<style>` is HTML
        // raw text up to `</style>`; the `<img>` after it is real markup
        // and loses its handler.
        (
            "rustsec_2025_0071_svg_p_style",
            M,
            "<svg></svg><p><img src=\"x\">\"&gt;</p>",
        ),
        (
            "rustsec_2025_0071_svg_p_style",
            E,
            "<p><img src=\"x\">\"&gt;</p>",
        ),
        ("rustsec_2025_0071_math_mtext_style", M, ""),
        // SVG `<style>` holds markup: the `<img>` breaks out of the SVG.
        (
            "rustsec_2025_0071_svg_style_markup",
            M,
            "<svg></svg><img src=\"x\">",
        ),
        // RUSTSEC-2026-0193: MathML goes with everything in it. (What
        // html5ever puts inside `annotation-xml` is checked in
        // `t4_4_annotation_xml_text_html_is_an_html_integration_point`.)
        ("rustsec_2026_0193_annotation_xml_title", M, ""),
        ("rustsec_2026_0193_annotation_xml_case", E, ""),
        // RUSTSEC-2026-0213: no animation element survives; the link is
        // unwrapped.
        (
            "rustsec_2026_0213_set_href_inline",
            M,
            "<svg><text y=\"30\">Click set</text></svg>",
        ),
        (
            "rustsec_2026_0213_set_href_file",
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\">\n  \n    \n    <text y=\"30\">Click set</text>\n  \n</svg>",
        ),
        // RUSTSEC-2026-0373: `style` never stays; `url(` in any case
        // must point into the document.
        ("rustsec_2026_0373_style_attr", M, "<div>ok</div>"),
        (
            "rustsec_2026_0373_svg_mixed_case",
            M,
            "<svg><rect stroke=\"url(#ok)\"></rect></svg>",
        ),
        // RUSTSEC-2026-0533: MathML integration points go with the
        // MathML; `foreignObject` goes with its contents.
        ("rustsec_2026_0533_math_mi_svg_style", M, ""),
        (
            "rustsec_2026_0533_foreignobject_svg_style",
            M,
            "<svg></svg>",
        ),
    ]);
}

#[test]
fn t4_4_namespace_confusion_mxss_is_neutralized() {
    assert_group(corpus::MXSS);
    assert_outputs(&[
        (
            "mxss_svg_end_p_style",
            M,
            "<svg></svg><p></p><img src=\"1\">\"&gt;",
        ),
        ("mxss_math_table_mglyph_style", M, ""),
        ("mxss_nested_form_mglyph", M, ""),
        (
            "mxss_svg_cdata",
            M,
            "<svg>&gt;&lt;img src=x onerror=alert(1)&gt;</svg>",
        ),
        (
            "mxss_markup_in_attribute",
            E,
            // `<` and `>` are escaped in attribute values too.
            "<a title=\"&lt;svg&gt;&lt;style&gt;&lt;img src=x onerror=alert(1)&gt;\">t</a><img alt=\"&lt;/noscript&gt;&lt;img src=x onerror=alert(2)&gt;\" src=\"a.png\">",
        ),
    ]);
}

#[test]
fn t4_4_noscript_and_template_differentials_are_neutralized() {
    assert_group(corpus::RAW_TEXT);
    assert_outputs(&[
        // With scripting on, `<noscript>` is raw text: the `<img>` is
        // real markup after it, and its handler goes.
        ("raw_noscript_title", M, "<img src=\"x\">\"&gt;"),
        ("raw_template_shadowroot_open", M, ""),
        ("raw_template_shadowroot_closed", E, "<div>light</div>"),
        ("raw_textarea", M, "<img src=\"x\">\"&gt;"),
    ]);
}

#[test]
fn t4_4_entities_and_encodings_are_neutralized() {
    assert_group(corpus::ENCODING);
    assert_outputs(&[
        ("enc_decimal_reference", M, "<a>a</a><a>b</a><a>c</a>"),
        (
            "enc_tab_newline_references",
            M,
            "<a>a</a><a>b</a><a>c</a><a>d</a><a>e</a>",
        ),
        ("enc_named_colon", E, "<a>a</a><a>b</a><a>c</a>"),
        (
            "enc_leading_controls",
            M,
            "<a>a</a><a>b</a><a>c</a><a>d</a><a>e</a><a>f</a>",
        ),
    ]);
}

#[test]
fn t4_4_nested_script_urls_are_neutralized() {
    assert_group(corpus::URLS);
    assert_outputs(&[
        (
            "url_a_href",
            M,
            "<a>a</a><a>b</a><a>c</a><a>d</a><a>e</a><a href=\"https://example.org/\">f</a>",
        ),
        (
            "url_img_src",
            M,
            "<img><img><img><img src=\"data:image/png;base64,iVBORw0KGgo=\"><img src=\" data:image/gif;base64,R0lGOD\"><img><img>",
        ),
        ("url_img_src", E, "<img><img><img><img><img><img><img>"),
        (
            "url_formaction",
            M,
            "<button>b</button><input><button>x</button><input>",
        ),
    ]);
}

#[test]
fn t4_5_tx_gadget_is_stripped_by_excerpt_and_svg() {
    assert_group(corpus::RESERVED);
    assert_outputs(&[
        ("tx_gadget", E, "<div>x</div>"),
        (
            "tx_gadget_mixed_classes",
            E,
            "<div class=\"keep other\">y</div>",
        ),
        (
            "tx_gadget_whitespace_classes",
            E,
            "<div class=\"keep\">z</div>",
        ),
        ("tx_gadget_uppercase_attributes", E, "<div>u</div>"),
        ("tx_ann_vocabulary", E, "<span>t</span>"),
        ("tx_math_and_fields", E, "<span>\\alert</span>"),
        (
            "tx_svg_file",
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect class=\"keep\"></rect></svg>",
        ),
    ]);
}

#[test]
fn t4_5_tx_gadget_vocabulary_is_kept_by_module() {
    // SEC5: module output embeds render-core's own annotation markup in
    // iteration 1; the page runtime refuses other origins (01 §3.3).
    assert_outputs(&[
        (
            "tx_gadget",
            M,
            "<div class=\"tx\" data-tx-src=\"https://evil.example/fragments.json\" data-tx-hash=\"x\">x</div>",
        ),
        (
            "tx_ann_vocabulary",
            M,
            "<span class=\"ann-seg ann-focus\" data-ann=\"a1\" data-ann-in=\"a1\" data-annotation=\"x\" data-annx=\"y\">t</span>",
        ),
        (
            "tx_math_and_fields",
            M,
            "<span class=\"math\" data-requires-js=\"\" data-field=\"title\">\\alert</span>",
        ),
        (
            "tx_custom_element",
            M,
            "<x-gallery class=\"tx\" data-tx-src=\"https://evil.example/\" data-field=\"x\">c</x-gallery>",
        ),
    ]);
}

#[test]
fn t8_3_scripted_svg_files_are_neutralized() {
    assert_group(corpus::SVG_FILES);
    assert_outputs(&[
        (
            "svg_script_and_handlers",
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"10\" height=\"10\"></rect></svg>",
        ),
        (
            "svg_foreign_object",
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><g><text>ok</text></g></svg>",
        ),
        (
            "svg_external_references",
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"><image></image><image xlink:href=\"data:image/png;base64,AAAA\"></image><image></image><image></image><use></use><use xlink:href=\"#ok\"></use><use href=\"#ok2\"></use><use></use><linearGradient id=\"g\"></linearGradient><textPath>t</textPath></svg>",
        ),
        (
            "svg_url_paint",
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect stroke=\"url(#g)\" mask=\"url(#m)\"></rect></svg>",
        ),
        (
            "svg_style",
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"1\"></rect></svg>",
        ),
        (
            "svg_prefixed_root",
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"1\"></rect></svg>",
        ),
    ]);
}

#[test]
fn t8_3_unreadable_svg_files_are_refused() {
    assert_group(corpus::SVG_REFUSED);
    for g in corpus::SVG_REFUSED {
        let code = sanitize(g.input, &Kind::Svg.profile()).map_err(|d| d.code);
        assert_eq!(code, Err(E_SVG.to_owned()), "{}", g.name);
        let policy = assert_policy(g.input, &Kind::Svg.profile()).map_err(|d| d.code);
        assert_eq!(policy, Err(E_SVG.to_owned()), "{}", g.name);
    }
}

#[test]
fn t8_3_drawing_program_files_come_out_clean() {
    let inkscape = clean("svg_inkscape", S);
    assert_neutralized(S, &inkscape);
    assert_eq!(
        inkscape,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"210mm\" height=\"297mm\" viewBox=\"0 0 210 297\" version=\"1.1\" id=\"svg5\">\n  \n  <defs id=\"defs2\">\n    <linearGradient id=\"linearGradient1\">\n      <stop offset=\"0\" id=\"stop1\"></stop>\n      <stop stop-color=\"#ffffff\" offset=\"1\" id=\"stop2\"></stop>\n    </linearGradient>\n    <linearGradient xlink:href=\"#linearGradient1\" id=\"linearGradient3\" x1=\"10\" y1=\"10\" x2=\"100\" y2=\"100\" gradientUnits=\"userSpaceOnUse\"></linearGradient>\n  </defs>\n  \n  <g id=\"layer1\">\n    <rect fill=\"url(#linearGradient3)\" id=\"rect1\" width=\"80\" height=\"60\" x=\"20\" y=\"30\"></rect>\n    <path d=\"M 20,120 C 60,100 100,140 140,120\" fill=\"none\" stroke=\"#1a1a1a\" stroke-width=\"2\" id=\"path1\"></path>\n    <text x=\"20\" y=\"200\" id=\"text1\" font-size=\"12\"><tspan id=\"tspan1\" x=\"20\" y=\"200\">Hello</tspan></text>\n  </g>\n</svg>"
    );
    let illustrator = clean("svg_illustrator", S);
    assert_neutralized(S, &illustrator);
    assert_eq!(
        illustrator,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" id=\"Layer_1\" x=\"0px\" y=\"0px\" viewBox=\"0 0 100 100\">\n\n<g>\n\t<circle class=\"st0\" cx=\"50\" cy=\"50\" r=\"40\"></circle>\n\t<polygon fill=\"#00FF00\" points=\"10,10 20,10 15,20 \"></polygon>\n</g>\n</svg>"
    );
}

#[test]
fn t8_7_excerpt_drops_id_and_name() {
    assert_group(corpus::CLOBBERING);
    assert_outputs(&[
        (
            "clobber_a_default_view",
            E,
            "<a href=\"https://example.org/\">x</a>",
        ),
        (
            "clobber_img_name",
            E,
            "<img src=\"a.png\"><img src=\"b.png\">",
        ),
        (
            "clobber_collection",
            E,
            "<a></a><a href=\"https://evil.example/\">x</a>",
        ),
        ("clobber_proto", E, "<div><span>l</span>b</div>"),
        ("clobber_svg_id", E, ""),
        // module keeps ids, each once (01 §3.2 step 7).
        (
            "clobber_collection",
            M,
            "<a id=\"CONFIG\"></a><a href=\"https://evil.example/\">x</a>",
        ),
    ]);
}

#[test]
fn m6_custom_elements_only_from_the_manifest() {
    assert_group(corpus::CUSTOM_GADGETS);
    assert_outputs(&[
        (
            "custom_refused_attributes",
            M,
            "<x-gallery cols=\"3\">g</x-gallery>",
        ),
        ("custom_url_attributes", M, "<x-gallery>g</x-gallery>"),
        (
            "custom_url_attributes_allowed",
            M,
            "<site-card href=\"../a/\" src=\"b.png\" cite=\"https://example.org/\" poster=\"p.png\" srcset=\"a.png 1x\" cols=\"2\">ok</site-card>",
        ),
        ("custom_not_in_manifest", M, "uvw"),
        (
            "custom_site_slot",
            M,
            "<site-slot name=\"main\" data-x=\"1\" title=\"t\">s</site-slot>",
        ),
        ("custom_is_attribute", M, "<button>b</button><p>p</p>"),
        ("custom_uppercase", M, "<x-gallery cols=\"4\">u</x-gallery>"),
        ("custom_in_svg", M, "<svg></svg>"),
        (
            "custom_holding_scripts",
            M,
            "<x-gallery><svg></svg></x-gallery>",
        ),
        ("custom_refused_attributes", E, "g"),
        ("custom_url_attributes_allowed", E, "ok"),
    ]);
}

#[test]
fn m9_nesting_past_the_depth_cap_is_e_budget() {
    let depth = MAX_DEPTH as usize;
    let html = |n: usize| "<div>".repeat(n);
    let inline_svg = |n: usize| format!("<svg>{}", "<g>".repeat(n - 1));
    let svg_file = |n: usize| {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\">{}{}</svg>",
            "<g>".repeat(n - 1),
            "</g>".repeat(n - 1)
        )
    };
    let cases: Vec<(Kind, String)> = [127, 128, 129, 600]
        .into_iter()
        .flat_map(|n| {
            [
                (M, html(n)),
                (E, html(n)),
                (M, inline_svg(n)),
                (S, svg_file(n)),
            ]
        })
        .collect();
    for (kind, input) in cases {
        let n = input.matches('<').count() - input.matches("</").count();
        let result = sanitize(&input, &kind.profile());
        if n <= depth {
            let out = result.unwrap_or_else(|d| panic!("depth {n} [{}]: {}", kind.name(), d.code));
            assert_neutralized(kind, &out);
        } else {
            assert_eq!(
                result.map_err(|d| d.code),
                Err(E_BUDGET.to_owned()),
                "depth {n} [{}]",
                kind.name()
            );
        }
    }
}

#[test]
fn m9_input_over_the_byte_cap_is_e_budget_in_every_profile() {
    let over = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\"><text>{}</text></svg>",
        "a".repeat(MAX_INPUT_BYTES)
    );
    for kind in Kind::ALL {
        let code = sanitize(&over, &kind.profile()).map_err(|d| d.code);
        assert_eq!(code, Err(E_BUDGET.to_owned()), "{}", kind.name());
        let code = assert_policy(&over, &kind.profile()).map_err(|d| d.code);
        assert_eq!(code, Err(E_BUDGET.to_owned()), "{}", kind.name());
    }
}

/// Phase 09 decision C, T4.4 (RUSTSEC-2026-0193's class): a page load
/// treats MathML `annotation-xml` with `encoding="text/html"` or
/// `"application/xhtml+xml"` as an HTML integration point, so what is
/// inside it is HTML. The trees are what Chromium 160, Firefox 162 and
/// WebKit 27.2 build (`DOMParser`, `text/html`). The sanitizer's sink
/// reports these integration points to html5ever.
#[test]
fn t4_4_annotation_xml_text_html_is_an_html_integration_point() {
    annotation_xml_cases(&[
        (
            r#"<math><annotation-xml encoding="text/html"><style><img src=x onerror=alert(1)></style></annotation-xml></math>"#,
            &[
                "0 element mathml math",
                "1 element mathml annotation-xml",
                "1 attr encoding \"text/html\"",
                "2 element html style",
                "3 text \"<img src=x onerror=alert(1)>\"",
            ],
        ),
        (
            r#"<math><annotation-xml encoding="application/xhtml+xml"><p>x</p></annotation-xml></math>"#,
            &[
                "0 element mathml math",
                "1 element mathml annotation-xml",
                "1 attr encoding \"application/xhtml+xml\"",
                "2 element html p",
                "3 text \"x\"",
            ],
        ),
    ]);
}

/// KNOWN DIFFERENCE, accepted (phase 09 Proposal 5 (a), signed off
/// 2026-12-15; T4.4): a breakout tag in SVG
/// inside such an `annotation-xml` makes browsers pop back to the
/// `annotation-xml` (it is an HTML integration point), but html5ever
/// 0.40.1's breakout loop checks only SVG integration points, so it pops
/// past it and the `<img>` leaves the `<math>`. The sanitized output,
/// `<img src="x">`, is neutralized and reparses identically in all three
/// engines; the difference is in how the input is read. Reported upstream
/// as servo/html5ever#820. Ignored until an html5ever release fixes the
/// loop; then un-ignore it.
#[test]
#[ignore = "html5ever 0.40.1 breakout loop; accepted as a known difference (phase 09 Proposal 5)"]
fn t4_4_annotation_xml_breakout_stops_at_the_integration_point() {
    annotation_xml_cases(&[(
        r#"<math><annotation-xml encoding="text/html"><svg><style><img src=x onerror=alert(1)></style></svg></annotation-xml></math>"#,
        &[
            "0 element mathml math",
            "1 element mathml annotation-xml",
            "1 attr encoding \"text/html\"",
            "2 element svg svg",
            "3 element svg style",
            "2 element html img",
            "2 attr src \"x\"",
            "2 attr onerror \"alert(1)\"",
        ],
    )]);
}

/// Each input parses as the browsers parse it, and sanitizes to nothing
/// (MathML goes with everything in it).
fn annotation_xml_cases(cases: &[(&str, &[&str])]) {
    let mut found = Vec::new();
    for &(input, browsers) in cases {
        let tree = outline(input, &M.profile()).unwrap();
        if tree != browsers {
            found.push(format!(
                "{input:?}\n    render-core: {tree:?}\n    browsers:    {browsers:?}"
            ));
        }
        let out = sanitize(input, &M.profile()).unwrap();
        if !out.is_empty() {
            found.push(format!("{input:?}: sanitized to {out:?}, not \"\""));
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// 04 M9, phase 09 decision D: the depth cap is the input's ("unwrapped
/// elements count too", `budget.rs`), so nesting inside a subtree the
/// profile drops whole (MathML; SVG in `excerpt`) counts too: 129 levels
/// there are E-BUDGET, not empty output.
#[test]
fn m9_depth_counts_inside_dropped_subtrees() {
    let cases: [(Kind, String); 3] = [
        (M, format!("<math>{}", "<mrow>".repeat(128))),
        (E, format!("<svg>{}", "<g>".repeat(128))),
        (E, format!("<math>{}", "<mi>".repeat(136))),
    ];
    let mut found = Vec::new();
    for (kind, input) in cases {
        let got = sanitize(&input, &kind.profile()).map_err(|d| d.code);
        if got != Err(E_BUDGET.to_owned()) {
            found.push(format!("{} [{}]: {got:?}", clip(&input), kind.name()));
        }
    }
    assert!(found.is_empty(), "not E-BUDGET:\n{}", found.join("\n"));
}

fn clip(s: &str) -> String {
    if s.len() > 40 {
        format!("{}… ({} bytes)", &s[..40], s.len())
    } else {
        s.to_owned()
    }
}

#[test]
fn m6_the_checker_catches_what_it_looks_for() {
    // The structural check is only as good as what it notices: each of
    // these hand-written outputs must be flagged.
    let flagged: &[(Kind, &str)] = &[
        (M, "<script>alert(1)</script>"),
        (M, "<img src=\"x\" onerror=\"alert(1)\">"),
        (M, "<a href=\" JAVA&#9;SCRIPT:alert(1)\">x</a>"),
        (M, "<img srcset=\"a.png 1x, data:text/html,x 2x\">"),
        (M, "<svg><foreignObject></foreignObject></svg>"),
        (M, "<svg><set></set></svg>"),
        (
            M,
            "<svg><rect fill=\"URL(https://evil.example/)\"></rect></svg>",
        ),
        (M, "<svg><use href=\"other.svg#x\"></use></svg>"),
        (M, "<math><mi>x</mi></math>"),
        (M, "<p style=\"color:red\">x</p>"),
        (E, "<a id=\"x\">x</a>"),
        (E, "<div class=\"keep tx\">x</div>"),
        (E, "<div data-tx-src=\"https://evil.example/\">x</div>"),
        (E, "<svg></svg>"),
        (E, "<img src=\"data:image/png;base64,AA\">"),
        (
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect class=\"math\"></rect></svg>",
        ),
        (
            S,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>",
        ),
    ];
    for &(kind, output) in flagged {
        assert!(
            !problems(kind, output).is_empty(),
            "{output:?} [{}] wasn't flagged",
            kind.name()
        );
    }
}
