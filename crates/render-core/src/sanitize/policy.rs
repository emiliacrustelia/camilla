//! The allowlists and the walk that applies them (04 M6, T4.4, T4.5,
//! T8.3, T8.7; 01 §3.1; phase 09 decision C).
//!
//! One walk serves both [`sanitize`](super::sanitize), which writes what
//! the policy keeps, and [`assert_policy`](super::assert_policy), which
//! stops at the first thing the policy would change. Elements are keyed
//! by namespace and name, and every element is judged by where it lands
//! in the *output*: an element is kept only where a browser reparsing the
//! output would put it in the same namespace.

use std::collections::BTreeSet;

use html5ever::{Attribute, QualName, ns};

use super::tree::{Data, NodeId, Tree};
use super::url::{self, Rules, Use};
use super::{Profile, RESERVED_VOCABULARY};

/// What happens to an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Keep,
    /// The element goes; its children are judged in its place.
    Unwrap,
    /// The element goes with everything in it.
    Drop,
}

/// Where a node lands in the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ctx {
    /// Under an HTML element, or at the top of a fragment.
    Html,
    /// Under an SVG element other than `title` or `desc`.
    Svg,
    /// Under SVG `title` or `desc`, HTML integration points: text only.
    SvgText,
}

/// HTML elements every HTML profile allows.
const HTML_COMMON: &[&str] = &[
    "a",
    "abbr",
    "address",
    "article",
    "aside",
    "audio",
    "b",
    "bdi",
    "bdo",
    "blockquote",
    "br",
    "caption",
    "cite",
    "code",
    "col",
    "colgroup",
    "data",
    "dd",
    "del",
    "details",
    "dfn",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "mark",
    "nav",
    "ol",
    "p",
    "picture",
    "pre",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "search",
    "section",
    "small",
    "source",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "track",
    "u",
    "ul",
    "var",
    "video",
    "wbr",
];

/// Form controls, in `module` only. `form` itself is not among them: the
/// site's CSP has `form-action 'none'`, and nested forms are a classic
/// mXSS ingredient.
const HTML_MODULE_ONLY: &[&str] = &[
    "button", "fieldset", "input", "label", "legend", "meter", "output", "progress",
];

/// HTML elements that go with their contents in every profile: raw text
/// and RCDATA elements (whose text would read differently elsewhere),
/// template contents, embedded documents and document metadata.
const HTML_DROP: &[&str] = &[
    "base",
    "basefont",
    "bgsound",
    "embed",
    "frame",
    "frameset",
    "iframe",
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

/// HTML void elements: no end tag.
const HTML_VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// The placeholder for an inner slot in a module's page (01 §3.2 step 1).
pub(crate) const SITE_SLOT: &str = "site-slot";

/// SVG elements every profile that allows SVG keeps.
const SVG_ELEMENTS: &[&str] = &[
    "circle",
    "clipPath",
    "defs",
    "desc",
    "ellipse",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "filter",
    "g",
    "image",
    "line",
    "linearGradient",
    "marker",
    "mask",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialGradient",
    "rect",
    "stop",
    "svg",
    "symbol",
    "text",
    "textPath",
    "title",
    "tspan",
    "use",
];

/// SVG elements whose children are kept when the element goes.
const SVG_UNWRAP: &[&str] = &["a", "switch"];

/// SVG elements that may carry a `#fragment` reference.
const SVG_REF_ELEMENTS: &[&str] = &[
    "image",
    "linearGradient",
    "pattern",
    "radialGradient",
    "textPath",
    "use",
];

/// SVG attributes: geometry, presentation and filter parameters. Nothing
/// here loads or runs anything; `url(…)` values must stay in the document
/// ([`url::svg_paint_local`]).
const SVG_ATTRS: &[&str] = &[
    "alignment-baseline",
    "amplitude",
    "azimuth",
    "baseFrequency",
    "baseline-shift",
    "bias",
    "clip-path",
    "clip-rule",
    "clipPathUnits",
    "color",
    "color-interpolation",
    "color-interpolation-filters",
    "cx",
    "cy",
    "d",
    "diffuseConstant",
    "direction",
    "display",
    "divisor",
    "dominant-baseline",
    "dx",
    "dy",
    "edgeMode",
    "elevation",
    "exponent",
    "fill",
    "fill-opacity",
    "fill-rule",
    "filter",
    "filterUnits",
    "flood-color",
    "flood-opacity",
    "font-family",
    "font-size",
    "font-size-adjust",
    "font-stretch",
    "font-style",
    "font-variant",
    "font-weight",
    "fr",
    "fx",
    "fy",
    "gradientTransform",
    "gradientUnits",
    "height",
    "image-rendering",
    "in",
    "in2",
    "intercept",
    "k1",
    "k2",
    "k3",
    "k4",
    "kernelMatrix",
    "kernelUnitLength",
    "lengthAdjust",
    "letter-spacing",
    "lighting-color",
    "limitingConeAngle",
    "marker-end",
    "marker-mid",
    "marker-start",
    "markerHeight",
    "markerUnits",
    "markerWidth",
    "mask",
    "maskContentUnits",
    "maskUnits",
    "method",
    "mode",
    "numOctaves",
    "offset",
    "opacity",
    "operator",
    "order",
    "orient",
    "overflow",
    "paint-order",
    "path",
    "pathLength",
    "patternContentUnits",
    "patternTransform",
    "patternUnits",
    "points",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "preserveAlpha",
    "preserveAspectRatio",
    "primitiveUnits",
    "r",
    "radius",
    "refX",
    "refY",
    "result",
    "rotate",
    "rx",
    "ry",
    "scale",
    "seed",
    "shape-rendering",
    "side",
    "slope",
    "spacing",
    "specularConstant",
    "specularExponent",
    "spreadMethod",
    "startOffset",
    "stdDeviation",
    "stitchTiles",
    "stop-color",
    "stop-opacity",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "surfaceScale",
    "tableValues",
    "targetX",
    "targetY",
    "text-anchor",
    "text-decoration",
    "text-rendering",
    "textLength",
    "transform",
    "type",
    "unicode-bidi",
    "values",
    "vector-effect",
    "version",
    "viewBox",
    "visibility",
    "width",
    "word-spacing",
    "writing-mode",
    "x",
    "x1",
    "x2",
    "xChannelSelector",
    "y",
    "y1",
    "y2",
    "yChannelSelector",
    "z",
];

/// Attributes any allowed HTML element may carry.
const HTML_GLOBAL: &[&str] = &[
    "class",
    "dir",
    "hidden",
    "lang",
    "role",
    "title",
    "translate",
];

/// Per-element HTML attributes (URL attributes are listed separately).
fn html_attrs(element: &str) -> &'static [&'static str] {
    match element {
        "a" => &["hreflang", "rel", "target", "type"],
        "img" => &["alt", "decoding", "height", "loading", "sizes", "width"],
        "source" => &["height", "media", "sizes", "type", "width"],
        "video" => &[
            "autoplay",
            "controls",
            "height",
            "loop",
            "muted",
            "playsinline",
            "preload",
            "width",
        ],
        "audio" => &["autoplay", "controls", "loop", "muted", "preload"],
        "track" => &["default", "kind", "label", "srclang"],
        "del" | "ins" => &["datetime"],
        "time" => &["datetime"],
        "data" => &["value"],
        "ol" => &["reversed", "start", "type"],
        "li" => &["value"],
        "td" => &["colspan", "headers", "rowspan"],
        "th" => &["abbr", "colspan", "headers", "rowspan", "scope"],
        "col" | "colgroup" => &["span"],
        "details" => &["open"],
        "button" => &["disabled", "name", "type", "value"],
        "input" => &[
            "checked",
            "disabled",
            "max",
            "maxlength",
            "min",
            "minlength",
            "name",
            "pattern",
            "placeholder",
            "readonly",
            "required",
            "size",
            "step",
            "type",
            "value",
        ],
        "label" => &["for"],
        "output" => &["for", "name"],
        "meter" => &["high", "low", "max", "min", "optimum", "value"],
        "progress" => &["max", "value"],
        "fieldset" => &["disabled", "name"],
        SITE_SLOT => &["name"],
        _ => &[],
    }
}

/// The URL attributes of an HTML element and what each is for.
/// Whether attribute `attr` of HTML element `element` (a custom element
/// when its name has a `-`) holds a URL the policy checks: what the
/// preview profile may rewrite (phase 15; 01 §7.5).
pub(crate) fn carries_url(element: &str, attr: &str) -> bool {
    if element.contains('-') {
        custom_url_attr(attr).is_some()
    } else {
        html_url_attr(element, attr).is_some()
    }
}

fn html_url_attr(element: &str, attr: &str) -> Option<Use> {
    Some(match (element, attr) {
        ("a", "href") => Use::Link,
        ("blockquote" | "q" | "del" | "ins", "cite") => Use::Link,
        ("img", "src") => Use::Image,
        ("source" | "video" | "audio" | "track", "src") | ("video", "poster") => Use::Media,
        _ => return None,
    })
}

/// Attribute names a custom element can never carry: event handlers and
/// the rest of what loads, runs or styles.
fn custom_attr_refused(name: &str) -> bool {
    name.starts_with("on")
        || matches!(
            name,
            "style" | "is" | "srcdoc" | "action" | "formaction" | "ping"
        )
}

/// How a custom element's attribute is checked when its name says it
/// holds a URL.
fn custom_url_attr(name: &str) -> Option<Use> {
    match name {
        "href" | "cite" => Some(Use::Link),
        "src" | "poster" | "background" => Some(Use::Media),
        _ => None,
    }
}

/// `input type` values that stay; anything else falls back to text.
const INPUT_TYPES: &[&str] = &[
    "button",
    "checkbox",
    "color",
    "date",
    "datetime-local",
    "email",
    "hidden",
    "month",
    "number",
    "radio",
    "range",
    "reset",
    "search",
    "tel",
    "text",
    "time",
    "url",
    "week",
];

/// `target` values that stay.
const TARGETS: &[&str] = &["_blank", "_parent", "_self", "_top"];

/// An attribute name made only of characters that serialize and reparse
/// unchanged.
fn plain_attr_name(name: &str) -> bool {
    let mut b = name.bytes();
    b.next().is_some_and(|c| c.is_ascii_lowercase())
        && b.all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_' | b'.')
        })
}

/// A reserved runtime attribute (04 M6, T4.5).
fn reserved_attr(name: &str) -> bool {
    RESERVED_VOCABULARY.attributes.contains(&name)
        || RESERVED_VOCABULARY
            .attribute_prefixes
            .iter()
            .any(|p| name.starts_with(p))
}

/// A reserved runtime class (04 M6, T4.5).
fn reserved_class(token: &str) -> bool {
    RESERVED_VOCABULARY.classes.contains(&token)
        || RESERVED_VOCABULARY
            .class_prefixes
            .iter()
            .any(|p| token.starts_with(p))
}

/// A `rel` value without the `opener` token; `None` when nothing is left.
fn rel_without_opener(value: &str) -> Option<String> {
    let opener = |t: &&str| t.eq_ignore_ascii_case("opener");
    if !value.split_ascii_whitespace().any(|t| opener(&t)) {
        return Some(value.to_owned());
    }
    let kept: Vec<&str> = value
        .split_ascii_whitespace()
        .filter(|t| !opener(t))
        .collect();
    (!kept.is_empty()).then(|| kept.join(" "))
}

/// The first thing the policy would change, for E-POLICY.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Violation {
    pub what: String,
    pub line: u64,
}

/// Whether the walk writes output or only checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Clean,
    Check,
}

/// How the output is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Syntax {
    Html,
    Xml,
}

/// The walk's result.
#[derive(Debug, Default)]
pub(crate) struct Walked {
    pub out: String,
    /// The deepest element nesting seen in the input (04 M9).
    pub max_depth: u32,
    pub violation: Option<Violation>,
    /// Whether a kept attribute is in the XLink namespace (the XML writer
    /// declares the prefix).
    pub uses_xlink: bool,
    /// Whether the output passed the byte cap, so the walk stopped (04 M9:
    /// escaping can make output six times its input, and the next pass
    /// reads it back).
    pub over_bytes: bool,
}

enum Step {
    Enter {
        id: NodeId,
        ctx: Ctx,
        depth: u32,
    },
    Close(String),
    /// A node inside a dropped subtree: nothing is written, but its depth
    /// counts, because the depth cap is the input's (04 M9).
    Measure {
        id: NodeId,
        depth: u32,
    },
}

/// The steps that measure a dropped element's children and template
/// contents.
fn measure(tree: &Tree, node: &super::tree::Node, depth: u32) -> Vec<Step> {
    let template = match &node.data {
        Data::Element {
            template: Some(t), ..
        } => tree.nodes.get(*t).map(|t| t.children.as_slice()),
        _ => None,
    };
    node.children
        .iter()
        .chain(template.unwrap_or_default())
        .map(|&id| Step::Measure {
            id,
            depth: depth + 1,
        })
        .collect()
}

/// The walk over one tree under one profile.
pub(crate) struct Walk<'a> {
    profile: &'a Profile<'a>,
    mode: Mode,
    syntax: Syntax,
    /// The most output bytes the walk writes.
    max_out: usize,
    ids: BTreeSet<String>,
    walked: Walked,
}

impl<'a> Walk<'a> {
    pub(crate) fn new(
        profile: &'a Profile<'a>,
        mode: Mode,
        syntax: Syntax,
        max_out: usize,
    ) -> Self {
        Walk {
            profile,
            mode,
            syntax,
            max_out,
            ids: BTreeSet::new(),
            walked: Walked::default(),
        }
    }

    fn rules(&self) -> Rules {
        match self.profile {
            Profile::Excerpt => Rules::Excerpt,
            Profile::Module { .. } | Profile::Svg => Rules::Module,
        }
    }

    fn allows_svg(&self) -> bool {
        !matches!(self.profile, Profile::Excerpt)
    }

    fn allows_data_attrs(&self) -> bool {
        matches!(self.profile, Profile::Module { .. })
    }

    fn strips_reserved(&self) -> bool {
        !matches!(self.profile, Profile::Module { .. })
    }

    fn profile_name(&self) -> &'static str {
        match self.profile {
            Profile::Module { .. } => "module",
            Profile::Excerpt => "excerpt",
            Profile::Svg => "svg",
        }
    }

    /// Records the first violation in check mode; returns whether the
    /// walk should stop.
    fn violate(&mut self, line: u64, what: impl FnOnce() -> String) -> bool {
        if self.mode == Mode::Check {
            if self.walked.violation.is_none() {
                self.walked.violation = Some(Violation { what: what(), line });
            }
            return true;
        }
        false
    }

    fn custom_element(&self, name: &str) -> bool {
        match self.profile {
            Profile::Module { custom_elements } => {
                name == SITE_SLOT || custom_elements.iter().any(|c| c == name)
            }
            _ => false,
        }
    }

    fn verdict(&self, name: &QualName, ctx: Ctx) -> (Verdict, Ctx) {
        let local: &str = &name.local;
        match (&name.ns, ctx) {
            (&ns!(html), _) if HTML_DROP.contains(&local) => (Verdict::Drop, ctx),
            (&ns!(html), Ctx::Html) => {
                let allowed = HTML_COMMON.contains(&local)
                    || (matches!(self.profile, Profile::Module { .. })
                        && HTML_MODULE_ONLY.contains(&local))
                    || self.custom_element(local);
                if allowed && !matches!(self.profile, Profile::Svg) {
                    (Verdict::Keep, Ctx::Html)
                } else {
                    (Verdict::Unwrap, Ctx::Html)
                }
            }
            // An HTML element under SVG would land elsewhere on a reparse.
            (&ns!(html), _) => (Verdict::Unwrap, ctx),
            (&ns!(svg), Ctx::Html) if local == "svg" && self.allows_svg() => {
                (Verdict::Keep, Ctx::Svg)
            }
            (&ns!(svg), Ctx::Svg) if SVG_ELEMENTS.contains(&local) => {
                let inner = if matches!(local, "title" | "desc") {
                    Ctx::SvgText
                } else {
                    Ctx::Svg
                };
                (Verdict::Keep, inner)
            }
            (&ns!(svg), Ctx::Svg) if SVG_UNWRAP.contains(&local) => (Verdict::Unwrap, ctx),
            // MathML, SVG out of place, and any other namespace.
            _ => (Verdict::Drop, ctx),
        }
    }

    /// The attribute value to keep, if any.
    fn attr(&mut self, element: &QualName, a: &Attribute) -> Option<String> {
        let el: &str = &element.local;
        let name: &str = &a.name.local;
        let value: &str = &a.value;
        let rules = self.rules();
        if a.name.ns == ns!(xlink) {
            let ok = element.ns == ns!(svg)
                && name == "href"
                && SVG_REF_ELEMENTS.contains(&el)
                && url::allowed(
                    rules,
                    Use::SvgRef {
                        image: el == "image",
                    },
                    value,
                );
            if ok {
                self.walked.uses_xlink = true;
            }
            return ok.then(|| value.to_owned());
        }
        if a.name.ns != ns!() || !plain_attr_name_any(name, element.ns == ns!(svg)) {
            return None;
        }
        if name.starts_with("data-") {
            return (self.allows_data_attrs() && plain_attr_name(name))
                .then(|| value.to_owned())
                .filter(|_| !(self.strips_reserved() && reserved_attr(name)));
        }
        if name.starts_with("aria-") {
            return Some(value.to_owned());
        }
        if name == "class" {
            return self.class(value);
        }
        if name == "id" {
            return (!matches!(self.profile, Profile::Excerpt)).then(|| value.to_owned());
        }
        if element.ns == ns!(svg) {
            return self.svg_attr(el, name, value);
        }
        if name == "tabindex" {
            return matches!(self.profile, Profile::Module { .. }).then(|| value.to_owned());
        }
        if let Some(use_) = html_url_attr(el, name) {
            return url::allowed(rules, use_, value).then(|| value.to_owned());
        }
        if name == "srcset" && matches!(el, "img" | "source") {
            return url::srcset_allowed(rules, value).then(|| value.to_owned());
        }
        if HTML_GLOBAL.contains(&name) || html_attrs(el).contains(&name) {
            let ok = match (el, name) {
                (_, "name") => !matches!(self.profile, Profile::Excerpt),
                ("a", "target") => TARGETS.contains(&value),
                // `rel=opener` hands the opened page `window.opener`
                // (reverse tabnabbing, A7); the rest of the value stays.
                ("a", "rel") => {
                    return rel_without_opener(value);
                }
                ("input", "type") => INPUT_TYPES.contains(&value.to_ascii_lowercase().as_str()),
                _ => true,
            };
            return ok.then(|| value.to_owned());
        }
        if self.custom_element(el) && el != SITE_SLOT && !custom_attr_refused(name) {
            return match custom_url_attr(name) {
                Some(use_) => url::allowed(rules, use_, value).then(|| value.to_owned()),
                None if name == "srcset" => {
                    url::srcset_allowed(rules, value).then(|| value.to_owned())
                }
                None => Some(value.to_owned()),
            };
        }
        None
    }

    fn svg_attr(&self, el: &str, name: &str, value: &str) -> Option<String> {
        if name == "href" {
            let ok = SVG_REF_ELEMENTS.contains(&el)
                && url::allowed(
                    self.rules(),
                    Use::SvgRef {
                        image: el == "image",
                    },
                    value,
                );
            return ok.then(|| value.to_owned());
        }
        if matches!(name, "lang" | "role" | "tabindex") {
            return (name != "tabindex" || matches!(self.profile, Profile::Module { .. }))
                .then(|| value.to_owned());
        }
        (SVG_ATTRS.contains(&name) && url::svg_paint_local(value)).then(|| value.to_owned())
    }

    /// A `class` value without reserved tokens where the profile strips
    /// them; `None` when nothing is left.
    fn class(&self, value: &str) -> Option<String> {
        if !self.strips_reserved() || !value.split_ascii_whitespace().any(reserved_class) {
            return Some(value.to_owned());
        }
        let kept: Vec<&str> = value
            .split_ascii_whitespace()
            .filter(|t| !reserved_class(t))
            .collect();
        (!kept.is_empty()).then(|| kept.join(" "))
    }

    /// Walks the children of `root`, placed in `ctx`.
    pub(crate) fn run(mut self, tree: &Tree, root: NodeId, ctx: Ctx) -> Walked {
        let mut stack: Vec<Step> = tree
            .nodes
            .get(root)
            .map(|n| {
                n.children
                    .iter()
                    .rev()
                    .map(|&id| Step::Enter { id, ctx, depth: 1 })
                    .collect()
            })
            .unwrap_or_default();
        while let Some(step) = stack.pop() {
            let (id, ctx, depth) = match step {
                Step::Close(tag) => {
                    self.walked.out.push_str(&tag);
                    continue;
                }
                Step::Measure { id, depth } => {
                    if let Some(node) = tree.nodes.get(id)
                        && matches!(node.data, Data::Element { .. })
                    {
                        self.walked.max_depth = self.walked.max_depth.max(depth);
                        stack.extend(measure(tree, node, depth));
                    }
                    continue;
                }
                Step::Enter { id, ctx, depth } => (id, ctx, depth),
            };
            let Some(node) = tree.nodes.get(id) else {
                continue;
            };
            match &node.data {
                Data::Text(t) => {
                    if !self.text(t, ctx) {
                        break;
                    }
                }
                Data::Document | Data::Other => {
                    if self.violate(0, || "a comment or other non-element node".to_owned()) {
                        break;
                    }
                }
                Data::Element {
                    name, attrs, line, ..
                } => {
                    self.walked.max_depth = self.walked.max_depth.max(depth);
                    let (verdict, inner) = self.verdict(name, ctx);
                    let children = node.children.iter().rev();
                    match verdict {
                        Verdict::Drop | Verdict::Unwrap => {
                            let profile = self.profile_name();
                            let stop = self.violate(*line, || {
                                format!("`<{}>` isn't allowed in the {profile} profile", name.local)
                            });
                            if stop {
                                break;
                            }
                            if verdict == Verdict::Unwrap {
                                stack.extend(children.map(|&c| Step::Enter {
                                    id: c,
                                    ctx: inner,
                                    depth: depth + 1,
                                }));
                            } else {
                                stack.extend(measure(tree, node, depth));
                            }
                        }
                        Verdict::Keep => {
                            if !self.open(name, attrs, *line) {
                                break;
                            }
                            let void = name.ns == ns!(html) && HTML_VOID.contains(&&*name.local);
                            if !void {
                                stack.push(Step::Close(format!("</{}>", name.local)));
                                if pre_like(name) && starts_with_newline(tree, &node.children) {
                                    // The parser drops one newline right after
                                    // `<pre>`, so a leading one is written twice.
                                    self.walked.out.push('\n');
                                }
                                stack.extend(children.map(|&c| Step::Enter {
                                    id: c,
                                    ctx: inner,
                                    depth: depth + 1,
                                }));
                            }
                        }
                    }
                }
            }
        }
        self.walked
    }

    /// Writes a kept element's start tag; returns false when check mode
    /// should stop.
    fn open(&mut self, name: &QualName, attrs: &[Attribute], line: u64) -> bool {
        let mut kept: Vec<(String, String)> = Vec::with_capacity(attrs.len());
        for a in attrs {
            let value = self.attr(name, a);
            let changed = value.as_deref() != Some(&*a.value);
            if changed {
                let el = name.local.to_string();
                let attr = attr_name(&a.name);
                let profile = self.profile_name();
                if self.violate(line, || {
                    format!("the attribute `{attr}` on `<{el}>` isn't allowed as written in the {profile} profile")
                }) {
                    return false;
                }
            }
            if let Some(v) = value {
                kept.push((attr_name(&a.name), v));
            }
        }
        // An `id` is kept once (01 §3.2 step 7). The tree builder clones
        // formatting elements with their attributes, so even input with
        // unique ids can come out with two.
        if let Some(i) = kept.iter().position(|(n, _)| n == "id")
            && let Some((_, id)) = kept.get(i)
            && !self.ids.insert(id.clone())
        {
            let id = id.clone();
            if self.violate(line, || format!("the id `{id}` is used twice")) {
                return false;
            }
            kept.remove(i);
        }
        if self.mode == Mode::Check {
            return true;
        }
        let out = &mut self.walked.out;
        out.push('<');
        out.push_str(&name.local);
        for (n, v) in &kept {
            out.push(' ');
            out.push_str(n);
            out.push_str("=\"");
            if !fits(out, v, true, self.syntax, self.max_out) {
                self.walked.over_bytes = true;
                return false;
            }
            escape(out, v, true, self.syntax);
            out.push('"');
        }
        out.push('>');
        true
    }

    /// Writes text; returns false when the output would pass the byte cap.
    fn text(&mut self, t: &str, ctx: Ctx) -> bool {
        let _ = ctx;
        if self.mode == Mode::Clean {
            if !fits(&self.walked.out, t, false, self.syntax, self.max_out) {
                self.walked.over_bytes = true;
                return false;
            }
            escape(&mut self.walked.out, t, false, self.syntax);
        }
        true
    }
}

/// An attribute name: lowercase letters, digits and `-_.`; SVG's
/// camel-case names also allow capitals after the first letter.
fn plain_attr_name_any(name: &str, svg: bool) -> bool {
    if !svg {
        return plain_attr_name(name);
    }
    let mut b = name.bytes();
    b.next().is_some_and(|c| c.is_ascii_alphabetic())
        && b.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

/// The attribute's name as written.
fn attr_name(name: &QualName) -> String {
    if name.ns == ns!(xlink) {
        format!("xlink:{}", name.local)
    } else {
        name.local.to_string()
    }
}

fn pre_like(name: &QualName) -> bool {
    name.ns == ns!(html) && &*name.local == "pre"
}

fn starts_with_newline(tree: &Tree, children: &[NodeId]) -> bool {
    children
        .first()
        .and_then(|&c| tree.nodes.get(c))
        .is_some_and(|n| matches!(&n.data, Data::Text(t) if t.starts_with('\n')))
}

/// Whether `s`, escaped, still fits in `max_out` bytes after `out`.
fn fits(out: &str, s: &str, attr: bool, syntax: Syntax, max_out: usize) -> bool {
    let escaped = s
        .chars()
        .map(|c| escaped(c, attr, syntax).map_or(c.len_utf8(), str::len))
        .fold(0usize, usize::saturating_add);
    out.len().saturating_add(escaped) <= max_out
}

/// The entity `c` is written as, if any.
fn escaped(c: char, attr: bool, syntax: Syntax) -> Option<&'static str> {
    match c {
        '&' => Some("&amp;"),
        '<' => Some("&lt;"),
        '>' => Some("&gt;"),
        '"' if attr => Some("&quot;"),
        '\u{a0}' if syntax == Syntax::Html => Some("&nbsp;"),
        '\t' if attr && syntax == Syntax::Xml => Some("&#9;"),
        '\n' if attr && syntax == Syntax::Xml => Some("&#10;"),
        // A raw CR would read back as LF, in HTML too.
        '\r' => Some("&#13;"),
        _ => None,
    }
}

/// Escapes text or an attribute value for the output syntax.
pub(crate) fn escape(out: &mut String, s: &str, attr: bool, syntax: Syntax) {
    for c in s.chars() {
        match escaped(c, attr, syntax) {
            Some(e) => out.push_str(e),
            None => out.push(c),
        }
    }
}
