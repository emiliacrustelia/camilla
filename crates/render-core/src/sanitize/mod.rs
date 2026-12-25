//! The sanitizer: one function with three profiles, applied where bytes
//! enter (04 M6; 01 §3.1 "Sanitizer", §3.2 steps 1 and 7, §3.4; 05 S6;
//! DEC-14 technical choice; phase 09).
//!
//! - [`sanitize`] keeps what the profile allows and writes it back out:
//!   HTML for `module` and `excerpt`, XML for `svg`.
//! - [`assert_policy`] is the final pass over render-core's own output: it
//!   fails with `E-POLICY` if sanitizing would change anything, so a
//!   template bug becomes an error instead of being patched silently
//!   (05 S6). It also refuses duplicate `id`s (01 §3.2 step 7).
//!
//! HTML is parsed with html5ever as a fragment in a `<body>` context with
//! scripting on, the way a page load parses it. SVG files are parsed as
//! XML ([`svg`]). Both build render-core's own small tree ([`tree`]), and
//! one walk ([`policy`]) applies the allowlists to it.
//!
//! **Idempotence (phase 09 decision E).** The output is written
//! canonically and cleaned once more. If that pass changes it (the
//! serialization didn't reparse to the same tree), one more pass runs; if
//! the result is still unstable, the call fails closed with `E-POLICY`.
//! So `sanitize(sanitize(x)) == sanitize(x)` holds by construction.
//!
//! **Budgets (04 M9, phase 09 decision D).** At most [`MAX_INPUT_BYTES`]
//! in and out, [`MAX_DEPTH`] levels of elements, [`MAX_NODES`] nodes and
//! attributes, and [`MAX_ATTRS_PER_TAG`]; over a cap, `E-BUDGET` and no
//! output. A pre-scan ([`scan`]) counts tags and attributes before a
//! parser runs.
//!
//! **Pre-3P (04 M6, RR6).** In iteration 1 the `module` profile keeps the
//! [`RESERVED_VOCABULARY`], because module output embeds render-core's own
//! annotation markup (SEC5, 05 B10). Before third-party modules, host
//! markup moves to placeholders (`<site-frag>`, like `<site-slot>`) and
//! `module` strips the vocabulary too.

pub(crate) mod media;
mod policy;
mod scan;
mod svg;
mod tree;
mod url;
mod xml;

use std::rc::Rc;

use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{ParseOpts, QualName, local_name, ns};
use model::Diagnostic;

use crate::annotate::E_BUDGET;
use crate::diag::rc_error;
use policy::{Ctx, Mode, Syntax, Walk, Walked};
use tree::{Caps, DOCUMENT, NodeId, Sink, State, Tree};
pub use xml::E_AUX_CONTENT;
pub(crate) use xml::check_xml_aux;

/// Sanitizing would change render-core's own output, or the sanitized
/// output doesn't reparse to itself (01 §3.2 step 7; 05 S6).
pub const E_POLICY: &str = "E-POLICY";

/// An uploaded SVG file the `svg` profile can't read: not well-formed
/// XML, a DOCTYPE with an internal subset, or a root that isn't `<svg>`
/// (01 §3.4; phase 09 decision H).
pub const E_SVG: &str = "E-SVG";

/// The most bytes one call takes, and the most it returns: the `main` cap
/// (01 §4.3; DEC-24). Escaping can make output longer than its input, so
/// output over the cap is `E-BUDGET` too, and `assert_policy` can always
/// read what [`sanitize`] returns.
pub const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;

/// The deepest element nesting a call takes (04 M9). Chromium's parser
/// flattens trees deeper than 512, so a deeper tree would parse
/// differently there than here (phase 09 decision D).
pub const MAX_DEPTH: u32 = 128;

/// The most nodes one parse builds, counting each attribute as a node
/// (04 M9; phase 09 decision D). Measured in wasm32 at 256 MiB: the worst
/// case peaks at 114 MiB (`spikes/09-sanitizer-memory/`,
/// `docs/dev/sanitizer.md`).
pub const MAX_NODES: usize = 500_000;

/// The longest attribute name, in bytes (04 M9). The parsers' duplicate
/// checks compare names, so their cost grows with name length; no HTML,
/// SVG or custom-element attribute comes near it.
pub const MAX_ATTR_NAME_BYTES: usize = 256;

/// The most `xmlns` declarations an SVG file may carry (04 M9). roxmltree
/// copies every namespace in scope into each element that declares one,
/// so its memory grows with declarations times declaring elements; the
/// text `xmlns` is counted wherever it appears.
pub const MAX_SVG_NAMESPACES: usize = 256;

/// The most attributes one tag may carry (04 M9): the tokenizers check
/// each new attribute against the earlier ones, so more cost quadratic
/// time.
pub const MAX_ATTRS_PER_TAG: usize = 1_000;

/// Extra parse-time depth before parsing stops early: the tree builder
/// can deepen a tree transiently, and the final walk checks
/// [`MAX_DEPTH`] exactly.
const DEPTH_SLACK: u32 = 8;

/// The input is fed to the parser in pieces this big, so a parse that
/// passes a cap stops soon after.
const CHUNK_BYTES: usize = 4 * 1024;

/// The most passes [`sanitize`] runs to reach a stable output.
const MAX_PASSES: usize = 3;

/// The runtime vocabulary that render-core's page scripts act on (04 M6,
/// T4.5; 01 §3.1). `excerpt` and `svg` strip it; `module` keeps it in
/// iteration 1 (SEC5). One constant, listed in `docs/dev/sanitizer.md`
/// (a test keeps the two in step).
#[derive(Debug, Clone, Copy)]
pub struct ReservedVocabulary {
    /// Attributes with these prefixes (`data-tx-*`, `data-ann*`).
    pub attribute_prefixes: &'static [&'static str],
    /// These attributes.
    pub attributes: &'static [&'static str],
    /// These classes.
    pub classes: &'static [&'static str],
    /// Classes with these prefixes (`ann-*`).
    pub class_prefixes: &'static [&'static str],
}

/// See [`ReservedVocabulary`].
pub const RESERVED_VOCABULARY: ReservedVocabulary = ReservedVocabulary {
    attribute_prefixes: &["data-tx-", "data-ann"],
    attributes: &["data-requires-js", "data-field"],
    classes: &["tx", "math"],
    class_prefixes: &["ann-"],
};

/// The three profiles (04 M6).
#[derive(Debug, Clone, Copy)]
pub enum Profile<'a> {
    /// Module output at the host boundary (01 §3.2 step 1): standard
    /// HTML, inline SVG with the `svg` subset, the manifest's
    /// `custom-elements`, `<site-slot name>`, `data-*` and, in iteration
    /// 1, the reserved vocabulary.
    Module {
        /// The custom element names the manifest declares (already
        /// checked at install, DEC-20 D8).
        custom_elements: &'a [String],
    },
    /// Captured and pasted HTML (iteration 2, EX4): no custom elements,
    /// `svg`, `math`, forms, `id`/`name` or `data-*`; media only from
    /// local copies; links http(s) or mailto only.
    Excerpt,
    /// An uploaded SVG file (01 §3.4): a safe SVG subset, references only
    /// inside the document.
    Svg,
}

/// The caps one call runs under.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub bytes: usize,
    pub nodes: usize,
    pub depth: u32,
}

pub(crate) const LIMITS: Limits = Limits {
    bytes: MAX_INPUT_BYTES,
    nodes: MAX_NODES,
    depth: MAX_DEPTH,
};

fn budget(message: impl Into<String>) -> Box<Diagnostic> {
    Box::new(rc_error(E_BUDGET, message))
}

fn policy(message: impl Into<String>) -> Box<Diagnostic> {
    Box::new(rc_error(E_POLICY, message))
}

fn too_many_nodes(limits: Limits) -> Box<Diagnostic> {
    budget(format!(
        "the markup is too large to sanitize: more than {} nodes, or nested deeper than {} elements",
        limits.nodes, limits.depth
    ))
}

fn svg_error(e: svg::ReadError, limits: Limits) -> Box<Diagnostic> {
    match e {
        svg::ReadError::Refused(why) => Box::new(rc_error(E_SVG, why)),
        svg::ReadError::Budget | svg::ReadError::ParserNodes => too_many_nodes(limits),
        svg::ReadError::Namespaces => budget(format!(
            "the SVG file declares more than {MAX_SVG_NAMESPACES} namespaces (`xmlns`)"
        )),
    }
}

/// Parses HTML as a `<body>` fragment; returns the tree and the node
/// that holds the fragment.
fn parse_html(input: &str, limits: Limits) -> Result<(Tree, NodeId), Box<Diagnostic>> {
    let state = Rc::new(State::default());
    let caps = Caps {
        // The fragment's context `<body>` and its `<html>` root are made
        // through the sink too, and don't count.
        nodes: limits.nodes.saturating_add(2),
        // The document and the fragment's `<html>` sit above the top level.
        depth: limits.depth.saturating_add(DEPTH_SLACK + 2),
    };
    let sink = Sink::new(caps, Rc::clone(&state));
    let opts = ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: true,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    };
    let context = QualName::new(None, ns!(html), local_name!("body"));
    let mut parser = html5ever::parse_fragment(sink, opts, context, Vec::new(), true);
    let mut start = 0;
    while start < input.len() {
        let mut end = (start + CHUNK_BYTES).min(input.len());
        while !input.is_char_boundary(end) {
            end += 1;
        }
        parser.process(StrTendril::from_slice(input.get(start..end).unwrap_or("")));
        if state.over.get() {
            return Err(too_many_nodes(limits));
        }
        start = end;
    }
    let tree = parser.finish();
    if state.over.get() {
        return Err(too_many_nodes(limits));
    }
    let root = tree
        .nodes
        .get(DOCUMENT)
        .and_then(|d| d.children.first().copied())
        .filter(|&r| tree.name(r).is_some_and(|n| &*n.local == "html"))
        .unwrap_or(DOCUMENT);
    Ok((tree, root))
}

/// One parse and walk. The input and the output both fit the byte cap, so
/// whatever `sanitize` returns, `assert_policy` can read (04 M9).
fn pass(
    input: &str,
    profile: &Profile<'_>,
    limits: Limits,
    mode: Mode,
) -> Result<Walked, Box<Diagnostic>> {
    check_size(input, limits)?;
    let walked = match profile {
        Profile::Svg => {
            let caps = Caps {
                nodes: limits.nodes,
                depth: limits.depth.saturating_add(1),
            };
            let tree = svg::read(input, caps).map_err(|e| svg_error(e, limits))?;
            let mut walked =
                Walk::new(profile, mode, Syntax::Xml, limits.bytes).run(&tree, DOCUMENT, Ctx::Html);
            if mode == Mode::Clean {
                // The root is always kept: `svg::read` checked it.
                if let Some(rest) = walked.out.strip_prefix("<svg") {
                    walked.out = format!("<svg{}{rest}", svg::root_declarations(walked.uses_xlink));
                }
            }
            walked
        }
        Profile::Module { .. } | Profile::Excerpt => {
            let (tree, root) = parse_html(input, limits)?;
            Walk::new(profile, mode, Syntax::Html, limits.bytes).run(&tree, root, Ctx::Html)
        }
    };
    if walked.max_depth > limits.depth {
        return Err(too_many_nodes(limits));
    }
    if walked.over_bytes || walked.out.len() > limits.bytes {
        return Err(budget(format!(
            "the sanitized markup would be more than {} bytes (escaping makes it longer)",
            limits.bytes
        )));
    }
    Ok(walked)
}

/// The caps a parser can't enforce itself: input bytes, and tags and
/// attributes counted before parsing ([`scan`]).
fn check_size(input: &str, limits: Limits) -> Result<(), Box<Diagnostic>> {
    if input.len() > limits.bytes {
        return Err(budget(format!(
            "the markup is {} bytes; at most {} can be sanitized",
            input.len(),
            limits.bytes
        )));
    }
    let counts = scan::count(input, limits.nodes);
    if counts.max_attrs > MAX_ATTRS_PER_TAG {
        return Err(budget(format!(
            "an element has more than {MAX_ATTRS_PER_TAG} attributes"
        )));
    }
    if counts.max_name > MAX_ATTR_NAME_BYTES {
        return Err(budget(format!(
            "an attribute name is longer than {MAX_ATTR_NAME_BYTES} bytes"
        )));
    }
    if counts.units > limits.nodes {
        return Err(too_many_nodes(limits));
    }
    Ok(())
}

pub(crate) fn sanitize_with(
    input: &str,
    profile: &Profile<'_>,
    limits: Limits,
) -> Result<String, Box<Diagnostic>> {
    let mut current = pass(input, profile, limits, Mode::Clean)?.out;
    // A pass is deterministic, so output equal to its input is already
    // its own fixed point: no second pass needed.
    if current == input {
        return Ok(current);
    }
    for _ in 1..MAX_PASSES {
        let next = pass(&current, profile, limits, Mode::Clean)?.out;
        if next == current {
            return Ok(current);
        }
        current = next;
    }
    Err(policy(
        "the sanitized markup doesn't read back as itself, so it can't be trusted; the input is refused",
    ))
}

/// Sanitizes `input` with `profile` (04 M6). Returns the cleaned markup,
/// `E-BUDGET` over a cap, `E-SVG` for an SVG file the `svg` profile can't
/// read, or `E-POLICY` if the cleaned markup doesn't read back as itself.
pub fn sanitize(input: &str, profile: &Profile<'_>) -> Result<String, Box<Diagnostic>> {
    sanitize_with(input, profile, LIMITS)
}

pub(crate) fn assert_policy_with(
    input: &str,
    profile: &Profile<'_>,
    limits: Limits,
) -> Result<(), Box<Diagnostic>> {
    let walked = pass(input, profile, limits, Mode::Check)?;
    if let Some(v) = walked.violation {
        let at = if v.line > 0 {
            format!(" (line {})", v.line)
        } else {
            String::new()
        };
        return Err(policy(format!("{}{at}", v.what)));
    }
    // Nothing would be removed; the tree must also read back as itself
    // when written out, or sanitizing would still change it (an element
    // the parser closes, moves or copies on a reparse; 05 S6).
    let once = pass(input, profile, limits, Mode::Clean)?.out;
    if once != input && pass(&once, profile, limits, Mode::Clean)?.out != once {
        return Err(policy(
            "the markup doesn't read back as itself: written out and parsed again, its tree changes (an element the parser closes, moves or copies)",
        ));
    }
    Ok(())
}

/// Checks that `input` already meets `profile`: `E-POLICY` names the first
/// element, attribute or other node that sanitizing would change, or a
/// duplicate `id` (01 §3.2 step 7; 05 S6). Also `E-BUDGET` and `E-SVG` as
/// [`sanitize`] reports them.
pub fn assert_policy(input: &str, profile: &Profile<'_>) -> Result<(), Box<Diagnostic>> {
    assert_policy_with(input, profile, LIMITS)
}

/// The attribute that hides a page's content when JavaScript is off (spec
/// §3.9, requirement M7).
const REQUIRES_JS: &str = "data-requires-js";

/// The parts of render-core's own vocabulary a page part uses, which
/// decide the runtime files the page loads (phase 12 decision C; 01 §1.1
/// page runtime).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Uses {
    /// An element with `data-ann-entry` or class `ann-entry`: `ann-focus.js`.
    pub annotations: bool,
    /// A citation marker, class `cite`: `cite-popup.js` (spec §7.3).
    pub citations: bool,
    /// A copy with `data-tx-src`: `tx-refresh.js` (01 §3.3).
    pub transclusions: bool,
    /// Pre-rendered math, class `math`: KaTeX's CSS (DEC-17).
    pub math: bool,
}

impl Uses {
    fn note(&mut self, attrs: &[html5ever::Attribute]) {
        for a in attrs.iter().filter(|a| a.name.ns == ns!()) {
            match &*a.name.local {
                "data-ann-entry" => self.annotations = true,
                "data-tx-src" => self.transclusions = true,
                "class" => {
                    for c in a.value.split_ascii_whitespace() {
                        match c {
                            "ann-entry" => self.annotations = true,
                            "cite" => self.citations = true,
                            "math" => self.math = true,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// What step 1 does beyond sanitizing, by output profile (phase 15; 01
/// §7.5).
pub(crate) enum PartView<'a> {
    /// The site: `data-field` attributes, which only the preview's
    /// click-to-edit reads, are removed.
    Publish,
    /// The browser preview: `data-field` stays, and each URL attribute the
    /// function maps (a medium or a module asset) takes the URL it gives,
    /// after the pictures are sized.
    Preview(&'a dyn Fn(&str) -> Option<String>),
}

impl std::fmt::Debug for PartView<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Publish => "Publish",
            Self::Preview(_) => "Preview",
        })
    }
}

/// The attribute the preview's click-to-edit reads (01 §7.4).
const DATA_FIELD: &str = "data-field";

/// Step 1 of page assembly (01 §3.2; 04 M6; spec §3.9; phase 12 decision
/// I): sanitizes a module's page part with the `module` profile, then sets
/// the noscript hook. With `requires_js`, the part's single root element
/// gets `data-requires-js`, or the part is wrapped in a
/// `<div data-requires-js="">` when it has several roots or bare text.
/// Without it, every `data-requires-js` is removed, so a page that works
/// without JavaScript hides nothing. Each inner-slot placeholder is
/// written exactly as `<site-slot name="NAME"></site-slot>` (its other
/// attributes and its content dropped), the form step 2 replaces (phase
/// 12 decision D). Pictures get lazy loading and, when `size` knows
/// their file, `width` and `height` ([`media`]; R7, DEC-15). `view`
/// removes `data-field` (publish) or rewrites media URLs (preview, phase
/// 15). Also returns the vocabulary the part uses and the pictures and
/// videos left unsized, read from the same parse. Errors as [`sanitize`].
pub(crate) fn sanitize_page_part(
    input: &str,
    custom_elements: &[String],
    requires_js: bool,
    size: &dyn Fn(&str) -> Option<(u32, u32)>,
    view: &PartView<'_>,
) -> Result<PagePart, Box<Diagnostic>> {
    let profile = Profile::Module { custom_elements };
    let clean = sanitize_with(input, &profile, LIMITS)?;
    let (mut tree, root) = parse_html(&clean, LIMITS)?;
    let is_hook = |a: &html5ever::Attribute| a.name.ns == ns!() && &*a.name.local == REQUIRES_JS;
    let roots: Vec<NodeId> = tree
        .nodes
        .get(root)
        .map(|n| n.children.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|&c| match tree.nodes.get(c).map(|n| &n.data) {
            Some(tree::Data::Element { .. }) => true,
            Some(tree::Data::Text(t)) => !t.trim_ascii().is_empty(),
            _ => false,
        })
        .collect();
    let mut wrap = false;
    let mut uses = Uses::default();
    for node in &mut tree.nodes {
        let tree::Node { data, children, .. } = node;
        if let tree::Data::Element { name, attrs, .. } = data {
            uses.note(attrs);
            if !requires_js {
                attrs.retain(|a| !is_hook(a));
            }
            if matches!(view, PartView::Publish) {
                attrs.retain(|a| !(a.name.ns == ns!() && &*a.name.local == DATA_FIELD));
            }
            if name.ns == ns!(html) && &*name.local == policy::SITE_SLOT {
                attrs.retain(|a| a.name.ns == ns!() && &*a.name.local == "name");
                children.clear();
            }
        }
    }
    if requires_js {
        match roots.as_slice() {
            [] => {}
            // A lone `<site-slot>` is wrapped instead: the placeholder keeps
            // only its name, so step 2 finds it (phase 12 security review).
            [only] => match tree.nodes.get_mut(*only).map(|n| &mut n.data) {
                Some(tree::Data::Element { name, attrs, .. })
                    if !(name.ns == ns!(html) && &*name.local == policy::SITE_SLOT) =>
                {
                    if !attrs.iter().any(is_hook) {
                        attrs.push(html5ever::Attribute {
                            name: QualName::new(
                                None,
                                ns!(),
                                html5ever::LocalName::from(REQUIRES_JS),
                            ),
                            value: StrTendril::new(),
                        });
                    }
                }
                _ => wrap = true,
            },
            _ => wrap = true,
        }
    }
    let unsized_media = media::pass(&mut tree, root, size);
    if let PartView::Preview(rewrite) = view {
        for node in &mut tree.nodes {
            let tree::Data::Element { name, attrs, .. } = &mut node.data else {
                continue;
            };
            if name.ns != ns!(html) {
                continue;
            }
            for a in attrs.iter_mut() {
                if a.name.ns == ns!()
                    && policy::carries_url(&name.local, &a.name.local)
                    && let Some(url) = rewrite(&a.value)
                {
                    a.value = StrTendril::from(url);
                }
            }
        }
    }
    // The clean walk checks the policy again, rewritten URLs included.
    let walked =
        Walk::new(&profile, Mode::Clean, Syntax::Html, LIMITS.bytes).run(&tree, root, Ctx::Html);
    if walked.over_bytes || walked.out.len() > LIMITS.bytes {
        return Err(budget(format!(
            "the page part would be more than {} bytes",
            LIMITS.bytes
        )));
    }
    let html = if wrap {
        format!("<div {REQUIRES_JS}=\"\">{}</div>", walked.out)
    } else {
        walked.out
    };
    Ok(PagePart {
        html,
        uses,
        unsized_media,
    })
}

/// What step 1 makes of a module's page part ([`sanitize_page_part`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PagePart {
    /// The sanitized part.
    pub html: String,
    /// The runtime vocabulary it uses.
    pub uses: Uses,
    /// Its pictures and videos without both `width` and `height`.
    pub unsized_media: media::Unsized,
}

/// [`sanitize`] with the `module` profile and no custom elements, then
/// every `id` and `name` attribute removed: a transclusion copy that holds
/// raw HTML is shown inside other pages, where its IDs could repeat
/// theirs, which step 7 refuses (04 T8.7; phase 12 decision J). The
/// fragment profile writes no IDs of its own (spec §7.1).
///
/// The runtime vocabulary a copy's own markup never carries goes too
/// (04 T4.5; phase 12 security review): `data-tx-src` and `data-tx-hash`
/// (a copy's transclusions are inert `p.tx-ref`, one level, no cycles),
/// `data-ann*`, `data-requires-js`, `data-field`, and the classes `tx`
/// and `ann-*`. `math`, `tx-ref`, `data-tx-entry` and `data-tx-anchor`,
/// which the fragment profile writes, stay.
pub(crate) fn sanitize_copy(input: &str) -> Result<String, Box<Diagnostic>> {
    let profile = Profile::Module {
        custom_elements: &[],
    };
    let clean = sanitize_with(input, &profile, LIMITS)?;
    let (mut tree, root) = parse_html(&clean, LIMITS)?;
    let dropped = |name: &str| {
        matches!(
            name,
            "id" | "name" | "data-tx-src" | "data-tx-hash" | "data-requires-js" | "data-field"
        ) || name.starts_with("data-ann")
    };
    let runtime_class = |t: &str| t == "tx" || t.starts_with("ann-");
    let mut changed = false;
    for node in &mut tree.nodes {
        if let tree::Data::Element { attrs, .. } = &mut node.data {
            let before = attrs.len();
            attrs.retain(|a| !(a.name.ns == ns!() && dropped(&a.name.local)));
            changed |= attrs.len() != before;
            for a in attrs.iter_mut() {
                if a.name.ns == ns!()
                    && &*a.name.local == "class"
                    && a.value.split_ascii_whitespace().any(runtime_class)
                {
                    let kept: Vec<&str> = a
                        .value
                        .split_ascii_whitespace()
                        .filter(|t| !runtime_class(t))
                        .collect();
                    a.value = kept.join(" ").into();
                    changed = true;
                }
            }
            attrs.retain(|a| {
                !(a.name.ns == ns!() && &*a.name.local == "class" && a.value.is_empty())
            });
        }
    }
    if !changed {
        return Ok(clean);
    }
    let walked =
        Walk::new(&profile, Mode::Clean, Syntax::Html, LIMITS.bytes).run(&tree, root, Ctx::Html);
    if walked.over_bytes || walked.out.len() > LIMITS.bytes {
        return Err(budget(format!(
            "the copy would be more than {} bytes",
            LIMITS.bytes
        )));
    }
    Ok(walked.out)
}

/// A transclusion copy's pictures and links, made right for the embedding
/// page (phase 13 decision E; spec §7.1 as amended, §7.9; 04 M12(a)). A copy's
/// relative picture `src` is relative to the source page; on the
/// embedding page it becomes `base` (the source page from the embedding
/// page, as `data-tx-src` gives it) followed by the `src`, so it names the
/// file the source page publishes, never one in the embedding entry's
/// folder. A picture with neither `width` nor `height` gets the size
/// `size` gives for its original `src` (R7). URLs, absolute paths and
/// fragment-only `src` stay as they are. A link's relative `href` gets the
/// same `base` when `page` says that it leads to a page of the site (spec
/// §7.9); phase 28 settles the other links in copies. `fragments.json` keeps the copy
/// as the source page has it. `copy` is render-core's own copy markup,
/// which meets the `module` profile; `E-BUDGET` if the result would pass
/// the byte cap.
pub(crate) fn rebase_copy(
    copy: &str,
    base: &str,
    size: &dyn Fn(&str) -> Option<(u32, u32)>,
    page: &dyn Fn(&str) -> bool,
) -> Result<String, Box<Diagnostic>> {
    let profile = Profile::Module {
        custom_elements: &[],
    };
    let (mut tree, root) = parse_html(copy, LIMITS)?;
    for (id, _) in media::elements(&tree, root) {
        let Some(tree::Data::Element { name, attrs, .. }) =
            tree.nodes.get_mut(id).map(|n| &mut n.data)
        else {
            continue;
        };
        if name.ns != ns!(html) {
            continue;
        }
        if &*name.local == "a" {
            if let Some(href) = media::attr(attrs, "href").map(str::to_owned)
                && page(&href)
            {
                media::set(attrs, "href", &format!("{base}{href}"));
            }
            continue;
        }
        if &*name.local != "img" {
            continue;
        }
        let Some(src) = media::attr(attrs, "src").map(str::to_owned) else {
            continue;
        };
        if crate::publish::is_external(&src) {
            continue;
        }
        let unsized_picture =
            media::attr(attrs, "width").is_none() && media::attr(attrs, "height").is_none();
        if unsized_picture && let Some((w, h)) = size(&src) {
            media::set(attrs, "width", &w.to_string());
            media::set(attrs, "height", &h.to_string());
        }
        media::set(attrs, "src", &format!("{base}{src}"));
    }
    let walked =
        Walk::new(&profile, Mode::Clean, Syntax::Html, LIMITS.bytes).run(&tree, root, Ctx::Html);
    if walked.over_bytes || walked.out.len() > LIMITS.bytes {
        return Err(budget(format!(
            "the copy would be more than {} bytes",
            LIMITS.bytes
        )));
    }
    Ok(walked.out)
}

/// The tree `markup` parses to under `profile`'s parser, before any policy
/// applies: one line per node in document order, as
/// `<depth> element <ns> <name>`, `<depth> attr <name> <json value>` and
/// `<depth> text <json>`. The reparse differential compares it with what
/// Chromium, Firefox and WebKit build from the same markup (phase 09 task
/// 7; 04 M6). `<ns>` is `html`, `svg`, `mathml` or the namespace URI.
#[doc(hidden)]
pub fn outline(markup: &str, profile: &Profile<'_>) -> Result<Vec<String>, Box<Diagnostic>> {
    check_size(markup, LIMITS)?;
    let (tree, root) = match profile {
        Profile::Svg => {
            let caps = Caps {
                nodes: LIMITS.nodes,
                depth: LIMITS.depth.saturating_add(1),
            };
            let tree = svg::read(markup, caps).map_err(|e| svg_error(e, LIMITS))?;
            (tree, DOCUMENT)
        }
        Profile::Module { .. } | Profile::Excerpt => parse_html(markup, LIMITS)?,
    };
    let json = |s: &str| serde_json::to_string(s).unwrap_or_default();
    let mut lines = Vec::new();
    let mut stack: Vec<(NodeId, usize)> = tree
        .nodes
        .get(root)
        .map(|n| n.children.iter().rev().map(|&c| (c, 0)).collect())
        .unwrap_or_default();
    while let Some((id, depth)) = stack.pop() {
        let Some(node) = tree.nodes.get(id) else {
            continue;
        };
        match &node.data {
            tree::Data::Element { name, attrs, .. } => {
                lines.push(format!(
                    "{depth} element {} {}",
                    ns_name(&name.ns),
                    name.local
                ));
                for a in attrs {
                    let n = if a.name.ns == ns!(xlink) {
                        format!("xlink:{}", a.name.local)
                    } else {
                        a.name.local.to_string()
                    };
                    lines.push(format!("{depth} attr {n} {}", json(&a.value)));
                }
                stack.extend(node.children.iter().rev().map(|&c| (c, depth + 1)));
            }
            tree::Data::Text(t) => lines.push(format!("{depth} text {}", json(t))),
            tree::Data::Document | tree::Data::Other => {}
        }
    }
    Ok(lines)
}

fn ns_name(ns: &html5ever::Namespace) -> String {
    match *ns {
        ns!(html) => "html".to_owned(),
        ns!(svg) => "svg".to_owned(),
        ns!(mathml) => "mathml".to_owned(),
        ref other => other.to_string(),
    }
}

#[cfg(test)]
mod tests;
