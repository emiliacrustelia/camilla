//! Pure install-time manifest validation: the parts of 01 §2.1
//! "Install-time validation" that need no wasm (phase 05 task 2; P5, P5e,
//! A5, A7, 04 M11; decisions D1 and D8 of 2026-12-13).
//!
//! Every rule has its own stable code. Every diagnostic has origin
//! [`Origin::Host`] and a `field` naming the TOML path, such as
//! `checks.waive[0].reason`. Id and semver syntax are enforced when the
//! manifest is parsed ([`crate::manifest::E_MANIFEST_SYNTAX`]).

use std::collections::BTreeSet;

use crate::checks::{
    STANDARD_SLOTS, is_baseline_id, is_criterion_id, is_non_waivable, is_standard_slot,
};
use crate::diagnostic::{Diagnostic, Origin};
use crate::manifest::{
    Contribution, ContributionItem, Isolation, MAX_DEADLINE_MS, Manifest, SUPPORTED_EDITOR_API,
    SUPPORTED_HOST_API,
};
use crate::path::SafePath;

/// A `core.*` id outside a built-in (04 M11; dev links too, D8).
pub const E_MANIFEST_CORE_RESERVED: &str = "E-MANIFEST-CORE-RESERVED";
/// A waiver without a (non-blank) reason (P5c).
pub const E_MANIFEST_WAIVER_REASON: &str = "E-MANIFEST-WAIVER-REASON";
/// A waiver of `blank-screen` or `broken-resources` (P5e).
pub const E_MANIFEST_WAIVER_NON_WAIVABLE: &str = "E-MANIFEST-WAIVER-NON-WAIVABLE";
/// A waiver of a check that is neither baseline nor added in the chain (D8).
pub const E_MANIFEST_WAIVER_UNKNOWN: &str = "E-MANIFEST-WAIVER-UNKNOWN";
/// An added check without a probe `checks/<id>.js` (P5b).
pub const E_MANIFEST_CHECK_PROBE: &str = "E-MANIFEST-CHECK-PROBE";
/// An added check that reuses one of the 16 criterion ids (D8).
pub const E_MANIFEST_CHECK_RESERVED: &str = "E-MANIFEST-CHECK-RESERVED";
/// An added check id listed twice, or already added in the chain.
pub const E_MANIFEST_CHECK_DUPLICATE: &str = "E-MANIFEST-CHECK-DUPLICATE";
/// A `[header]` key that isn't `<ns>.<key>` with `key` `[a-z][a-z0-9_-]{0,63}`.
pub const E_MANIFEST_HEADER_KEY: &str = "E-MANIFEST-HEADER-KEY";
/// A `[header]` key outside the module's own namespace (A7, D1).
pub const E_MANIFEST_HEADER_NAMESPACE: &str = "E-MANIFEST-HEADER-NAMESPACE";
/// A `[header]` key in an ancestor's namespace: declarations are inherited,
/// never retyped (D1).
pub const E_MANIFEST_HEADER_ANCESTOR: &str = "E-MANIFEST-HEADER-ANCESTOR";
/// A contribution name that isn't `[a-z][a-z0-9-]{0,63}` (D8).
pub const E_MANIFEST_CONTRIBUTION_NAME: &str = "E-MANIFEST-CONTRIBUTION-NAME";
/// Two contributions of the module share a name (D8).
pub const E_MANIFEST_CONTRIBUTION_DUPLICATE: &str = "E-MANIFEST-CONTRIBUTION-DUPLICATE";
/// A contribution slot that looks like a standard slot but isn't one.
pub const E_MANIFEST_CONTRIBUTION_SLOT: &str = "E-MANIFEST-CONTRIBUTION-SLOT";
/// A contribution slot that is neither standard nor known from the context.
pub const W_MANIFEST_SLOT_UNRESOLVED: &str = "W-MANIFEST-SLOT-UNRESOLVED";
/// A `head-link` outside `head-links`, or a `link` inside it (D8).
pub const E_MANIFEST_CONTRIBUTION_ITEM: &str = "E-MANIFEST-CONTRIBUTION-ITEM";
/// A field the item kind needs is missing: `rel` (`head-link`) or `label`
/// (`link`).
pub const E_MANIFEST_CONTRIBUTION_FIELD: &str = "E-MANIFEST-CONTRIBUTION-FIELD";
/// A placeholder other than `{instance}` and `{title}`, or an unbalanced
/// brace.
pub const E_MANIFEST_CONTRIBUTION_PLACEHOLDER: &str = "E-MANIFEST-CONTRIBUTION-PLACEHOLDER";
/// An `href` that isn't page-relative, `{instance}…` or `https:`.
pub const E_MANIFEST_CONTRIBUTION_HREF: &str = "E-MANIFEST-CONTRIBUTION-HREF";
/// An `icon` that isn't `module:<file>`.
pub const E_MANIFEST_CONTRIBUTION_ICON: &str = "E-MANIFEST-CONTRIBUTION-ICON";
/// `slots.provides` reuses a standard slot name.
pub const E_MANIFEST_SLOT_STANDARD: &str = "E-MANIFEST-SLOT-STANDARD";
/// `limits.deadline-ms` outside 1–10,000 (D8).
pub const E_MANIFEST_DEADLINE: &str = "E-MANIFEST-DEADLINE";
/// `host-api` doesn't match [`SUPPORTED_HOST_API`].
pub const E_MANIFEST_HOST_API: &str = "E-MANIFEST-HOST-API";
/// `editor-api` isn't in [`SUPPORTED_EDITOR_API`].
pub const E_MANIFEST_EDITOR_API: &str = "E-MANIFEST-EDITOR-API";
/// A module without a parent has no `[renderer]` (D8).
pub const E_MANIFEST_RENDERER_MISSING: &str = "E-MANIFEST-RENDERER-MISSING";
/// `isolation = "frame"`, not built in v1 (D8, SEC5).
pub const E_MANIFEST_ISOLATION: &str = "E-MANIFEST-ISOLATION";
/// Two libraries share a name.
pub const E_MANIFEST_LIBRARY_DUPLICATE: &str = "E-MANIFEST-LIBRARY-DUPLICATE";
/// A `libraries[].custom-elements` name that isn't a valid, unreserved HTML
/// custom element name (04 M6, T4.4).
pub const E_MANIFEST_CUSTOM_ELEMENT: &str = "E-MANIFEST-CUSTOM-ELEMENT";
/// An added check id that isn't `[a-z][a-z0-9-]{0,63}`; it names the probe
/// file `checks/<id>.js` (04 M8, T7.8).
pub const E_MANIFEST_CHECK_ID: &str = "E-MANIFEST-CHECK-ID";
/// A contribution `rel` outside [`ALLOWED_RELS`] (04 M7, T8.6).
pub const E_MANIFEST_CONTRIBUTION_REL: &str = "E-MANIFEST-CONTRIBUTION-REL";

/// The `rel` values a contribution may use (04 M7, T8.6): none of them
/// loads or runs anything in the page.
pub const ALLOWED_RELS: [&str; 4] = ["alternate", "author", "license", "me"];

/// The hyphenated names HTML reserves, which can't be custom elements.
pub const RESERVED_CUSTOM_ELEMENT_NAMES: [&str; 8] = [
    "annotation-xml",
    "color-profile",
    "font-face",
    "font-face-src",
    "font-face-uri",
    "font-face-format",
    "font-face-name",
    "missing-glyph",
];

/// Every code [`validate_manifest`] can report.
pub const VALIDATION_CODES: [&str; 29] = [
    E_MANIFEST_CUSTOM_ELEMENT,
    E_MANIFEST_CHECK_ID,
    E_MANIFEST_CONTRIBUTION_REL,
    E_MANIFEST_CORE_RESERVED,
    E_MANIFEST_WAIVER_REASON,
    E_MANIFEST_WAIVER_NON_WAIVABLE,
    E_MANIFEST_WAIVER_UNKNOWN,
    E_MANIFEST_CHECK_PROBE,
    E_MANIFEST_CHECK_RESERVED,
    E_MANIFEST_CHECK_DUPLICATE,
    E_MANIFEST_HEADER_KEY,
    E_MANIFEST_HEADER_NAMESPACE,
    E_MANIFEST_HEADER_ANCESTOR,
    E_MANIFEST_CONTRIBUTION_NAME,
    E_MANIFEST_CONTRIBUTION_DUPLICATE,
    E_MANIFEST_CONTRIBUTION_SLOT,
    W_MANIFEST_SLOT_UNRESOLVED,
    E_MANIFEST_CONTRIBUTION_ITEM,
    E_MANIFEST_CONTRIBUTION_FIELD,
    E_MANIFEST_CONTRIBUTION_PLACEHOLDER,
    E_MANIFEST_CONTRIBUTION_HREF,
    E_MANIFEST_CONTRIBUTION_ICON,
    E_MANIFEST_SLOT_STANDARD,
    E_MANIFEST_DEADLINE,
    E_MANIFEST_HOST_API,
    E_MANIFEST_EDITOR_API,
    E_MANIFEST_RENDERER_MISSING,
    E_MANIFEST_ISOLATION,
    E_MANIFEST_LIBRARY_DUPLICATE,
];

/// Where a module comes from (01 §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleSource {
    /// Served from the binary; the only source allowed `core.*` (04 M11).
    Builtin,
    /// An installed `.sitemod` package.
    Package,
    /// A dev link (`module link <dir>`); never `core.*` (D8).
    DevLink,
}

/// What validation needs to know beyond the manifest; the caller gathers
/// it from the package and the resolved parent chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationContext {
    /// Where the module comes from.
    pub source: ModuleSource,
    /// The check ids with a probe in this package (`checks/<id>.js`).
    pub probes: BTreeSet<String>,
    /// The check ids the module's ancestors add (D8).
    pub chain_checks: BTreeSet<String>,
    /// The header namespaces of the module's ancestors (D1).
    pub ancestor_namespaces: BTreeSet<String>,
    /// The inner slots provided by the modules this one's contributions
    /// target.
    pub inner_slots: BTreeSet<String>,
}

impl ValidationContext {
    /// A context with nothing known beyond the source.
    pub fn new(source: ModuleSource) -> Self {
        Self {
            source,
            probes: BTreeSet::new(),
            chain_checks: BTreeSet::new(),
            ancestor_namespaces: BTreeSet::new(),
            inner_slots: BTreeSet::new(),
        }
    }
}

/// Runs every pure install-time rule (01 §2.1, D8) and returns the
/// diagnostics in a fixed order; empty means valid.
pub fn validate_manifest(m: &Manifest, ctx: &ValidationContext) -> Vec<Diagnostic> {
    let mut out = Out(Vec::new());
    check_module_tables(m, ctx, &mut out);
    check_checks(m, ctx, &mut out);
    check_header(m, ctx, &mut out);
    let mut names = BTreeSet::new();
    for (i, c) in m.contributions.iter().enumerate() {
        check_contribution(i, c, ctx, &mut names, &mut out);
    }
    for (i, slot) in m.slots.provides.iter().enumerate() {
        if is_standard_slot(slot) {
            out.error(
                E_MANIFEST_SLOT_STANDARD,
                format!("slots.provides[{i}]"),
                format!("'{slot}' is a standard slot; inner slots need other names"),
            );
        }
    }
    let mut libraries = BTreeSet::new();
    for (i, lib) in m.libraries.iter().enumerate() {
        if !libraries.insert(lib.name.as_str()) {
            out.error(
                E_MANIFEST_LIBRARY_DUPLICATE,
                format!("libraries[{i}].name"),
                format!("the library name '{}' is used twice", lib.name),
            );
        }
        for (j, element) in lib.custom_elements.iter().enumerate() {
            if !custom_element_name_ok(element) {
                out.error(
                    E_MANIFEST_CUSTOM_ELEMENT,
                    format!("libraries[{i}].custom-elements[{j}]"),
                    format!(
                        "'{element}' isn't a valid custom element name (a lowercase letter \
                         first, a '-', only [a-z0-9._-], not a reserved name)"
                    ),
                );
            }
        }
    }
    out.0
}

struct Out(Vec<Diagnostic>);

impl Out {
    fn error(&mut self, code: &str, field: String, message: String) {
        self.0.push(
            Diagnostic::error(code, message)
                .with_field(field)
                .with_origin(Origin::Host),
        );
    }

    fn warning(&mut self, code: &str, field: String, message: String) {
        self.0.push(
            Diagnostic::warning(code, message)
                .with_field(field)
                .with_origin(Origin::Host),
        );
    }
}

fn check_module_tables(m: &Manifest, ctx: &ValidationContext, out: &mut Out) {
    let id = &m.module.id;
    if id.is_core() && ctx.source != ModuleSource::Builtin {
        let how = if ctx.source == ModuleSource::DevLink {
            "a dev link"
        } else {
            "an installed package"
        };
        out.error(
            E_MANIFEST_CORE_RESERVED,
            "module.id".into(),
            format!("'{id}': core.* ids are reserved for built-in modules, not {how}"),
        );
    }
    if !m.module.host_api.matches(&SUPPORTED_HOST_API) {
        out.error(
            E_MANIFEST_HOST_API,
            "module.host-api".into(),
            format!(
                "host-api '{}' doesn't match this editor's host API {SUPPORTED_HOST_API}",
                m.module.host_api
            ),
        );
    }
    if m.module.parent.is_none() && m.renderer.is_none() {
        out.error(
            E_MANIFEST_RENDERER_MISSING,
            "renderer".into(),
            "a module without a parent needs a [renderer]".into(),
        );
    }
    if let Some(editor) = &m.editor {
        if !SUPPORTED_EDITOR_API.contains(&editor.editor_api) {
            out.error(
                E_MANIFEST_EDITOR_API,
                "editor.editor-api".into(),
                format!(
                    "editor-api {} isn't supported (supported: {SUPPORTED_EDITOR_API:?})",
                    editor.editor_api
                ),
            );
        }
        if editor.isolation == Isolation::Frame {
            out.error(
                E_MANIFEST_ISOLATION,
                "editor.isolation".into(),
                "isolation = \"frame\" isn't available yet; use \"none\"".into(),
            );
        }
    }
    let deadline = m.limits.deadline_ms();
    if !(1..=MAX_DEADLINE_MS).contains(&deadline) {
        out.error(
            E_MANIFEST_DEADLINE,
            "limits.deadline-ms".into(),
            format!("deadline-ms is {deadline}; it must be 1 to {MAX_DEADLINE_MS}"),
        );
    }
}

fn check_checks(m: &Manifest, ctx: &ValidationContext, out: &mut Out) {
    let mut added = BTreeSet::new();
    for (i, id) in m.checks.add.iter().enumerate() {
        let field = format!("checks.add[{i}]");
        if !check_id_ok(id) {
            // The id names the probe file, so nothing else is checked.
            out.error(
                E_MANIFEST_CHECK_ID,
                field,
                format!("'{id}' isn't a check id ([a-z][a-z0-9-]{{0,63}})"),
            );
            continue;
        }
        if is_criterion_id(id) {
            out.error(
                E_MANIFEST_CHECK_RESERVED,
                field.clone(),
                format!("'{id}' is a built-in criterion id; added checks need their own id"),
            );
        } else if !added.insert(id.as_str()) || ctx.chain_checks.contains(id) {
            out.error(
                E_MANIFEST_CHECK_DUPLICATE,
                field.clone(),
                format!("the check '{id}' is already added by this module or an ancestor"),
            );
        }
        if !ctx.probes.contains(id) {
            out.error(
                E_MANIFEST_CHECK_PROBE,
                field,
                format!("the added check '{id}' has no probe checks/{id}.js in the package"),
            );
        }
    }
    for (i, w) in m.checks.waive.iter().enumerate() {
        if w.reason.trim().is_empty() {
            out.error(
                E_MANIFEST_WAIVER_REASON,
                format!("checks.waive[{i}].reason"),
                format!("the waiver of '{}' needs a reason", w.check),
            );
        }
        let id = w.check.as_str();
        let field = format!("checks.waive[{i}].check");
        if is_non_waivable(id) {
            out.error(
                E_MANIFEST_WAIVER_NON_WAIVABLE,
                field,
                format!("'{id}' can't be waived"),
            );
        } else if !(is_baseline_id(id)
            || ctx.chain_checks.contains(id)
            || m.checks.add.iter().any(|a| a == id))
        {
            out.error(
                E_MANIFEST_WAIVER_UNKNOWN,
                field,
                format!("'{id}' is neither a baseline check nor one added by this module's chain"),
            );
        }
    }
}

fn check_header(m: &Manifest, ctx: &ValidationContext, out: &mut Out) {
    let own = m.module.id.namespace();
    for full in m.header.keys() {
        let field = format!("header.\"{full}\"");
        let parts = full.split_once('.');
        let Some((ns, _)) = parts.filter(|(ns, key)| !ns.is_empty() && header_key_ok(key)) else {
            out.error(
                E_MANIFEST_HEADER_KEY,
                field,
                format!("'{full}' isn't '<namespace>.<key>' with a key of [a-z][a-z0-9_-]{{0,63}}"),
            );
            continue;
        };
        if ctx.ancestor_namespaces.contains(ns) {
            out.error(
                E_MANIFEST_HEADER_ANCESTOR,
                field,
                format!("'{full}' is in an ancestor's namespace [{ns}]; inherited keys can't be redeclared"),
            );
        } else if ns != own {
            out.error(
                E_MANIFEST_HEADER_NAMESPACE,
                field,
                format!("'{full}' is outside the module's own namespace [{own}]"),
            );
        }
    }
}

fn check_contribution(
    i: usize,
    c: &Contribution,
    ctx: &ValidationContext,
    names: &mut BTreeSet<String>,
    out: &mut Out,
) {
    let at = |f: &str| format!("contributions[{i}].{f}");
    if !contribution_name_ok(&c.name) {
        out.error(
            E_MANIFEST_CONTRIBUTION_NAME,
            at("name"),
            format!(
                "'{}' isn't a contribution name ([a-z][a-z0-9-]{{0,63}})",
                c.name
            ),
        );
    } else if !names.insert(c.name.clone()) {
        out.error(
            E_MANIFEST_CONTRIBUTION_DUPLICATE,
            at("name"),
            format!("the contribution name '{}' is used twice", c.name),
        );
    }

    let slot = c.slot.as_str();
    if !is_standard_slot(slot) && !ctx.inner_slots.contains(slot) {
        match looks_standard(slot) {
            Some(standard) => out.error(
                E_MANIFEST_CONTRIBUTION_SLOT,
                at("slot"),
                format!("there is no slot '{slot}'; did you mean the standard slot '{standard}'?"),
            ),
            None => out.warning(
                W_MANIFEST_SLOT_UNRESOLVED,
                at("slot"),
                format!(
                    "'{slot}' is not a standard slot, and no targeted module is known to provide it"
                ),
            ),
        }
    }

    let in_head = slot == "head-links";
    match c.item {
        ContributionItem::HeadLink => {
            if !in_head {
                out.error(
                    E_MANIFEST_CONTRIBUTION_ITEM,
                    at("item"),
                    "a head-link can only go in the head-links slot".into(),
                );
            }
            if is_blank(c.rel.as_deref()) {
                out.error(
                    E_MANIFEST_CONTRIBUTION_FIELD,
                    at("rel"),
                    "a head-link needs rel".into(),
                );
            }
        }
        ContributionItem::Link => {
            if in_head {
                out.error(
                    E_MANIFEST_CONTRIBUTION_ITEM,
                    at("item"),
                    "a link can't go in the head-links slot; use a head-link".into(),
                );
            }
            if is_blank(c.label.as_deref()) {
                out.error(
                    E_MANIFEST_CONTRIBUTION_FIELD,
                    at("label"),
                    "a link needs a label".into(),
                );
            }
        }
    }
    if let Some(rel) = c.rel.as_deref().filter(|r| !r.trim().is_empty())
        && !ALLOWED_RELS.contains(&rel)
    {
        out.error(
            E_MANIFEST_CONTRIBUTION_REL,
            at("rel"),
            format!(
                "rel '{rel}' isn't allowed (allowed: {})",
                ALLOWED_RELS.join(", ")
            ),
        );
    }

    for (name, text) in [
        ("href", Some(c.href.as_str())),
        ("label", c.label.as_deref()),
    ] {
        if let Some(bad) = text.and_then(bad_placeholder) {
            out.error(
                E_MANIFEST_CONTRIBUTION_PLACEHOLDER,
                at(name),
                format!("{bad}; only {{instance}} and {{title}} are allowed"),
            );
        }
    }
    if let Err(why) = href_ok(&c.href) {
        out.error(
            E_MANIFEST_CONTRIBUTION_HREF,
            at("href"),
            format!("href '{}' {why}", c.href),
        );
    }
    if let Some(icon) = &c.icon {
        let ok = icon
            .strip_prefix("module:")
            .is_some_and(|file| SafePath::parse(file).is_ok());
        if !ok {
            out.error(
                E_MANIFEST_CONTRIBUTION_ICON,
                at("icon"),
                format!("icon '{icon}' must be module:<file>, a file of the module chain"),
            );
        }
    }
}

fn is_blank(s: Option<&str>) -> bool {
    s.is_none_or(|s| s.trim().is_empty())
}

/// `[a-z][a-z0-9_-]{0,63}` (header keys).
fn header_key_ok(key: &str) -> bool {
    name_ok(key, true)
}

/// `[a-z][a-z0-9-]{0,63}` (contribution names, D8; also the names in
/// `config.toml [slots]`, phase 12 decision F).
pub(crate) fn contribution_name_ok(name: &str) -> bool {
    name_ok(name, false)
}

/// `[a-z][a-z0-9-]{0,63}` (added check ids, which name `checks/<id>.js`).
/// Page assembly checks it again (phase 12 security review).
pub fn check_id_ok(id: &str) -> bool {
    name_ok(id, false)
}

/// A valid HTML custom element name, restricted to ASCII: a lowercase
/// letter first, at least one `-`, only `[a-z0-9._-]` (the ASCII part of
/// HTML's PCENChar), and not one of the eight reserved names. Page
/// assembly checks it again (phase 12 security review).
pub fn custom_element_name_ok(name: &str) -> bool {
    name.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && name.contains('-')
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
        && !RESERVED_CUSTOM_ELEMENT_NAMES.contains(&name)
}

fn name_ok(s: &str, underscore: bool) -> bool {
    let mut bytes = s.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || (underscore && b == b'_')
        })
        && s.len() <= 64
}

/// The standard slot `slot` is a near miss of (case, `_` or a space for
/// `-`, a plural `s`), if any.
fn looks_standard(slot: &str) -> Option<&'static str> {
    fn norm(s: &str) -> String {
        let s: String = s
            .trim()
            .chars()
            .map(|c| match c {
                '_' | ' ' => '-',
                c => c.to_ascii_lowercase(),
            })
            .collect();
        s.strip_suffix('s').map(str::to_owned).unwrap_or(s)
    }
    let n = norm(slot);
    STANDARD_SLOTS.into_iter().find(|s| norm(s) == n)
}

/// The first placeholder problem in `s`: an unknown `{name}`, an unclosed
/// `{` or a stray `}`.
fn bad_placeholder(s: &str) -> Option<String> {
    let mut rest = s;
    while let Some(i) = rest.find(['{', '}']) {
        let tail = rest.get(i..).unwrap_or_default();
        if tail.starts_with('}') {
            return Some("a '}' without '{'".to_owned());
        }
        let after = tail.get(1..).unwrap_or_default();
        let Some(j) = after.find('}') else {
            return Some("a '{' without '}'".to_owned());
        };
        let name = after.get(..j).unwrap_or_default();
        if name != "instance" && name != "title" {
            return Some(format!("the placeholder {{{name}}} is unknown"));
        }
        rest = after.get(j + 1..).unwrap_or_default();
    }
    None
}

/// Whether an `href` is safe to emit (04 M7): page-relative, `{instance}`
/// followed by `/`, `?`, `#` or nothing, or `https://` (01 §3.2 step 5:
/// internal URLs are page-relative). Every other scheme (`javascript:`,
/// `data:`, `http:`, …) is refused, as are references a browser would read
/// as another host or the site root, and characters that could end an
/// attribute or start markup (`"`, `'`, `<`, `>`, `` ` ``).
///
/// The install rule for a contribution's `href` (DEC-20 D8), and the
/// check page assembly makes again once `{instance}` and `{title}` are
/// expanded (A5, 04 M7; phase 12 decision E). `Err` says which rule it
/// breaks, to follow `href '…' ` in a message.
pub fn href_ok(href: &str) -> Result<(), &'static str> {
    if href.is_empty() {
        return Err("is empty");
    }
    if href.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("contains whitespace or a control character");
    }
    if href.contains('\\') {
        return Err("contains a backslash");
    }
    if href.contains(['"', '\'', '<', '>', '`']) {
        return Err("contains a quote, '<', '>' or a backtick");
    }
    if let Some(after) = href.strip_prefix("{instance}") {
        return if after.is_empty() || after.starts_with(['/', '?', '#']) {
            Ok(())
        } else {
            Err("must have '/', '?', '#' or nothing right after {instance}")
        };
    }
    if href.starts_with('{') {
        return Err("may start with {instance} but not with another placeholder");
    }
    if href.starts_with("//") {
        return Err("points at another host without a scheme; write https://");
    }
    if href.starts_with('/') {
        return Err("starts at the site root; use a page-relative URL or {instance}");
    }
    // A ':' before the first '/', '?' or '#' makes a scheme (or something a
    // browser may read as one), so only https is let through.
    let end = href.find(['/', '?', '#']).unwrap_or(href.len());
    let Some(colon) = href.get(..end).and_then(|head| head.find(':')) else {
        return Ok(());
    };
    let scheme = href.get(..colon).unwrap_or_default();
    let rest = href.get(colon + 1..).unwrap_or_default();
    if scheme.eq_ignore_ascii_case("https") {
        if rest.starts_with("//") && rest.len() > 2 {
            Ok(())
        } else {
            Err("must be https://<host>/…")
        }
    } else {
        Err("uses a scheme other than https:")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a5_placeholder_scan() {
        assert_eq!(bad_placeholder("{instance}/feed.xml"), None);
        assert_eq!(bad_placeholder("{title} and {instance}"), None);
        assert_eq!(bad_placeholder("plain"), None);
        assert!(bad_placeholder("{slug}").is_some());
        assert!(bad_placeholder("{instance").is_some());
        assert!(bad_placeholder("a}b").is_some());
        assert!(bad_placeholder("{}").is_some());
        assert!(bad_placeholder("{{instance}}").is_some());
    }

    #[test]
    fn m6_custom_element_names() {
        for ok in ["recipe-timer", "x-y", "a.b-c", "my_el-2", "a-"] {
            assert!(custom_element_name_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "timer",
            "Recipe-timer",
            "recipe-Timer",
            "1-x",
            "-x",
            "_x-y",
            "x-y!",
            "x y-z",
            "script",
            "x-\u{e9}",
            "annotation-xml",
            "font-face",
            "missing-glyph",
        ] {
            assert!(!custom_element_name_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn a5_slot_near_misses() {
        assert_eq!(looks_standard("head-link"), Some("head-links"));
        assert_eq!(looks_standard("Header"), Some("header"));
        assert_eq!(looks_standard("after_entry"), Some("after-entry"));
        assert_eq!(looks_standard("footers"), Some("footer"));
        assert_eq!(looks_standard("entry-header"), None);
        assert_eq!(looks_standard("sidebar"), None);
    }

    #[test]
    fn a5_href_forms() {
        for ok in [
            "{instance}/feed.xml",
            "feed.xml",
            "../x/",
            "?q=1",
            "#top",
            "https://example.org/feed.xml",
            "HTTPS://example.org",
            "a/b:c",
            "{instance}",
            "{instance}?page=2",
            "{instance}#feed",
        ] {
            assert_eq!(href_ok(ok), Ok(()), "{ok}");
        }
        for bad in [
            "",
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "java\tscript:alert(1)",
            " javascript:alert(1)",
            "data:text/html,x",
            "http://example.org/",
            "mailto:a@example.org",
            "//example.org/x",
            "/feed.xml",
            "\\\\example.org\\x",
            "https:example.org",
            "https://",
            "{title}",
            "a:b",
            "{instance}javascript:alert(1)",
            "{instance}x/feed.xml",
            "{instance}.xml",
            "feed.xml\"onmouseover=\"x",
            "feed.xml'x",
            "<script>",
            "a>b",
            "a`b",
        ] {
            assert!(href_ok(bad).is_err(), "{bad:?}");
        }
    }
}
