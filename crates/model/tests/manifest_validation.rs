//! Manifest parsing and pure install-time validation (01 §2.1, phase 05
//! task 2; P5, P5b–P5e, A5, A7, M1b, requirement M2, 04 M11; decisions D1
//! and D8). One test per rule, named after the ID it serves.

// Tests may unwrap (.claude/rules/rust.md); helpers outside #[test] need this.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use model::manifest::{Capability, ContributionItem, E_MANIFEST_SYNTAX, EditorMode, Isolation};
use model::validate::*;
use model::{HeaderKeyType, Manifest, ModuleId, Origin, Severity};

/// The 01 §2.1 example, adapted to pass: a real sha256.
const RECIPE: &str = r#"
[module]
id = "me.recipe"
version = "1.2.0"
parent = { id = "core.blog", version = "^1" }
requires-js = true
host-api = "^0.1"
format = "recipe/1"

[editor]
mode = "generated+widgets"
element = "recipe-editor"
script = "editor/recipe-editor.js"
editor-api = 1
isolation = "none"

[renderer]
wasm = "renderer.wasm"
sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"

[limits]
deadline-ms = 2000

[[libraries]]
name = "recipe-timer"
script = "lib/recipe-timer.js"
css = ["lib/recipe-timer.css"]
custom-elements = ["recipe-timer"]
requires-js = true

[header]
"recipe.serves" = { type = "integer", nullable = true }

[checks]
add = ["recipe-steps-visible"]
[[checks.waive]]
check = "horizontal-overflow"
scope = { selector = ".recipe-gallery" }
reason = "Gallery scrolls sideways by design"

[slots]
provides = ["entry-header"]

[capabilities]
imports = ["content", "site", "assets", "transclusion", "diagnostics", "parent"]
"#;

/// The 01 §2.1 `core.feed` contributions, with the names D8 requires.
const FEED: &str = r#"
[module]
id = "core.feed"
version = "1.0.0"
host-api = "^0.1"
format = "feed/1"

[renderer]
wasm = "renderer.wasm"
sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"

[[contributions]]
name = "feed-discovery"
slot = "head-links"
item = "head-link"
rel = "alternate"
mime = "application/atom+xml"
href = "{instance}/feed.xml"
label = "{title}"
target = { modules = ["core.blog", "core.aggregator"] }

[[contributions]]
name = "subscribe"
slot = "header"
item = "link"
href = "{instance}/feed.xml"
label = "Subscribe"
icon = "module:feed.svg"
target = { modules = ["core.blog", "core.aggregator"] }
order = 100
requires-js = false

[capabilities]
imports = ["content", "site", "diagnostics"]
"#;

const MINIMAL: &str = r#"
[module]
id = "me.note"
version = "0.1.0"
host-api = "^0.1"
format = "note/1"

[renderer]
wasm = "renderer.wasm"
sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
"#;

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// `me.recipe` as an installed package under `core.blog`.
fn recipe_ctx() -> ValidationContext {
    let mut ctx = ValidationContext::new(ModuleSource::Package);
    ctx.probes = set(&["recipe-steps-visible"]);
    ctx.chain_checks = set(&[
        "blog-wide-math",
        "blog-margin-notes",
        "blog-focus-shift",
        "blog-render-complete",
    ]);
    ctx.ancestor_namespaces = set(&["blog"]);
    ctx
}

fn builtin() -> ValidationContext {
    ValidationContext::new(ModuleSource::Builtin)
}

fn parse(src: &str) -> Manifest {
    let parsed = Manifest::parse(src);
    assert!(parsed.is_ok(), "{parsed:?}\n{src}");
    parsed.unwrap()
}

/// The (code, field) pairs `validate_manifest` reports, after checking the
/// properties every diagnostic must have.
fn codes(src: &str, ctx: &ValidationContext) -> Vec<(String, String)> {
    validate_manifest(&parse(src), ctx)
        .into_iter()
        .map(|d| {
            assert_eq!(d.origin, Origin::Host, "{d:?}");
            assert!(d.severity_matches_code(), "{d:?}");
            assert!(VALIDATION_CODES.contains(&d.code.as_str()), "{d:?}");
            (d.code, d.field.expect("every rule names a field"))
        })
        .collect()
}

fn expect(src: &str, ctx: &ValidationContext, want: &[(&str, &str)]) {
    let want: Vec<(String, String)> = want
        .iter()
        .map(|(c, f)| ((*c).to_owned(), (*f).to_owned()))
        .collect();
    assert_eq!(codes(src, ctx), want, "{src}");
}

/// `base` with the first `from` replaced by `to`.
fn with(base: &str, from: &str, to: &str) -> String {
    assert!(base.contains(from), "{from:?} not in the base manifest");
    base.replacen(from, to, 1)
}

fn syntax_error(src: &str) -> String {
    let d = Manifest::parse(src).expect_err(src);
    assert_eq!(d.code, E_MANIFEST_SYNTAX);
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.origin, Origin::Host);
    d.message
}

// ---------------------------------------------------------------------------
// Valid manifests and parsing
// ---------------------------------------------------------------------------

#[test]
fn valid_01_example_manifest() {
    expect(RECIPE, &recipe_ctx(), &[]);
    let m = parse(RECIPE);
    assert_eq!(m.module.id.as_str(), "me.recipe");
    assert_eq!(m.module.version, semver::Version::new(1, 2, 0));
    assert_eq!(
        m.module.parent.as_ref().map(|p| p.id.as_str()),
        Some("core.blog")
    );
    assert!(m.module.requires_js());
    let editor = m.editor.as_ref().unwrap();
    assert_eq!(editor.mode, EditorMode::GeneratedWidgets);
    assert_eq!(editor.isolation, Isolation::None);
    assert_eq!(m.limits.deadline_ms(), 2000);
    assert_eq!(m.libraries[0].css[0].as_str(), "lib/recipe-timer.css");
    let decls = m.header_decls();
    assert_eq!(decls["recipe"]["serves"].r#type, HeaderKeyType::Integer);
    let waiver = &m.checks.waive[0];
    assert_eq!(
        waiver.scope.as_ref().map(|s| s.selector.as_str()),
        Some(".recipe-gallery")
    );
    assert_eq!(m.capabilities.imports.len(), 6);
    assert!(m.capabilities.imports.contains(&Capability::Parent));
}

#[test]
fn valid_core_feed_manifest() {
    expect(FEED, &builtin(), &[]);
    let m = parse(FEED);
    let [discovery, subscribe] = &m.contributions[..] else {
        panic!("two contributions expected");
    };
    assert_eq!(discovery.item, ContributionItem::HeadLink);
    assert_eq!(discovery.rel.as_deref(), Some("alternate"));
    assert_eq!(subscribe.order, Some(100));
    assert!(!subscribe.requires_js);
    let targets: Vec<&str> = subscribe
        .target
        .as_ref()
        .unwrap()
        .modules
        .iter()
        .map(ModuleId::as_str)
        .collect();
    assert_eq!(targets, ["core.blog", "core.aggregator"]);
}

#[test]
fn d8_absent_tables_take_defaults() {
    expect(MINIMAL, &ValidationContext::new(ModuleSource::Package), &[]);
    let m = parse(MINIMAL);
    assert!(m.editor.is_none() && m.module.parent.is_none());
    assert!(!m.module.requires_js());
    assert_eq!(m.module.requires_js_set, None);
    assert_eq!(m.limits.deadline_ms_set, None);
    assert_eq!(m.limits.deadline_ms(), 2000);
    assert!(m.libraries.is_empty() && m.header.is_empty() && m.contributions.is_empty());
    assert!(m.checks.add.is_empty() && m.checks.waive.is_empty());
    assert!(m.slots.provides.is_empty() && m.capabilities.imports.is_empty());
    // An empty [limits] table defaults too.
    assert_eq!(
        parse(&format!("{MINIMAL}\n[limits]\n"))
            .limits
            .deadline_ms(),
        2000
    );
}

#[test]
fn d8_unknown_keys_refused() {
    for (from, to) in [
        ("format = \"recipe/1\"", "format = \"recipe/1\"\nextra = 1"),
        (
            "isolation = \"none\"",
            "isolation = \"none\"\ntheme = \"dark\"",
        ),
        ("deadline-ms = 2000", "deadline-ms = 2000\nmemory-mb = 64"),
        (
            "requires-js = true\n\n[header]",
            "requires-js = true\nversion = \"1\"\n\n[header]",
        ),
        ("nullable = true }", "nullable = true, default = 4 }"),
        ("add = [", "re-enable = [\"jank\"]\nadd = ["),
        ("reason = \"Gallery", "loosen = 0.2\nreason = \"Gallery"),
        (
            "selector = \".recipe-gallery\"",
            "selector = \".recipe-gallery\", depth = 1",
        ),
        (
            "provides = [\"entry-header\"]",
            "provides = [\"entry-header\"]\nhide = []",
        ),
        ("imports = [", "exports = []\nimports = ["),
        ("[limits]", "[sandbox]\nfoo = 1\n\n[limits]"),
        (
            "parent = { id = \"core.blog\", version = \"^1\" }",
            "parent = { id = \"core.blog\", version = \"^1\", url = \"x\" }",
        ),
        ("sha256 = ", "size = 1\nsha256 = "),
    ] {
        let msg = syntax_error(&with(RECIPE, from, to));
        assert!(msg.contains("line"), "{msg}");
    }
    for (from, to) in [
        ("order = 100", "order = 100\nhtml = \"<b>x</b>\""),
        (
            "modules = [\"core.blog\", \"core.aggregator\"] }\n\n[[contributions]]",
            "modules = [\"core.blog\", \"core.aggregator\"], pages = [] }\n\n[[contributions]]",
        ),
    ] {
        syntax_error(&with(FEED, from, to));
    }
}

#[test]
fn d1_id_and_semver_syntax() {
    for (from, to) in [
        ("id = \"me.recipe\"", "id = \"Me.Recipe\""),
        ("id = \"me.recipe\"", "id = \"recipe\""),
        ("id = \"me.recipe\"", "id = \"me.tags\""),
        ("id = \"me.recipe\"", "id = \"a.b.c\""),
        ("version = \"1.2.0\"", "version = \"1.2\""),
        ("version = \"1.2.0\"", "version = 1"),
        ("host-api = \"^0.1\"", "host-api = \"latest\""),
        ("version = \"^1\" }", "version = \"one\" }"),
        ("id = \"core.blog\"", "id = \"core\""),
        ("editor-api = 1", "editor-api = \"1\""),
        ("mode = \"generated+widgets\"", "mode = \"widgets\""),
        ("isolation = \"none\"", "isolation = \"iframe\""),
        (
            "\"diagnostics\", \"parent\"]",
            "\"diagnostics\", \"network\"]",
        ),
        ("type = \"integer\"", "type = \"float\""),
        (
            "script = \"editor/recipe-editor.js\"",
            "script = \"../outside.js\"",
        ),
        ("wasm = \"renderer.wasm\"", "wasm = \"/abs/renderer.wasm\""),
        ("css = [\"lib/recipe-timer.css\"]", "css = [\"C:/x.css\"]"),
    ] {
        syntax_error(&with(RECIPE, from, to));
    }
    syntax_error(&with(
        FEED,
        "\"core.aggregator\"] }\norder",
        "\"Core.Aggregator\"] }\norder",
    ));
    syntax_error(&with(FEED, "item = \"link\"", "item = \"script\""));
    syntax_error(&with(FEED, "name = \"subscribe\"\n", ""));
    syntax_error(&with(
        FEED,
        "href = \"{instance}/feed.xml\"\nlabel = \"Subscribe\"",
        "label = \"Subscribe\"",
    ));
    syntax_error("not toml at all");
    syntax_error("[module]\nid = \"me.x\"");
}

#[test]
fn validation_codes_are_distinct() {
    let unique: BTreeSet<_> = VALIDATION_CODES.iter().collect();
    assert_eq!(unique.len(), VALIDATION_CODES.len());
    for code in VALIDATION_CODES {
        assert!(
            code.starts_with("E-MANIFEST-") || code.starts_with("W-MANIFEST-"),
            "{code}"
        );
        assert_ne!(code, E_MANIFEST_SYNTAX);
    }
}

// ---------------------------------------------------------------------------
// Identity, API versions, renderer, editor, limits
// ---------------------------------------------------------------------------

#[test]
fn m11_core_reserved_for_builtins() {
    expect(
        FEED,
        &ValidationContext::new(ModuleSource::Package),
        &[(E_MANIFEST_CORE_RESERVED, "module.id")],
    );
}

#[test]
fn m11_core_refused_for_dev_links() {
    expect(
        FEED,
        &ValidationContext::new(ModuleSource::DevLink),
        &[(E_MANIFEST_CORE_RESERVED, "module.id")],
    );
}

#[test]
fn m11_core_parent_allowed() {
    let mut ctx = recipe_ctx();
    ctx.source = ModuleSource::DevLink;
    expect(RECIPE, &ctx, &[]);
}

#[test]
fn m2_host_api_supported() {
    for bad in ["^0.2", "^1", "=0.0.9", ">0.1.0"] {
        let src = with(
            RECIPE,
            "host-api = \"^0.1\"",
            &format!("host-api = \"{bad}\""),
        );
        expect(
            &src,
            &recipe_ctx(),
            &[(E_MANIFEST_HOST_API, "module.host-api")],
        );
    }
    for ok in ["^0.1.0", ">=0.1, <0.2", "~0.1", "*"] {
        let src = with(
            RECIPE,
            "host-api = \"^0.1\"",
            &format!("host-api = \"{ok}\""),
        );
        expect(&src, &recipe_ctx(), &[]);
    }
}

#[test]
fn m2_editor_api_supported() {
    for bad in [0, 2, 99] {
        let src = with(RECIPE, "editor-api = 1", &format!("editor-api = {bad}"));
        expect(
            &src,
            &recipe_ctx(),
            &[(E_MANIFEST_EDITOR_API, "editor.editor-api")],
        );
    }
}

#[test]
fn d8_root_module_needs_renderer() {
    let no_renderer = MINIMAL.split("[renderer]").next().unwrap();
    expect(
        no_renderer,
        &ValidationContext::new(ModuleSource::Package),
        &[(E_MANIFEST_RENDERER_MISSING, "renderer")],
    );
    // A child inherits its parent's renderer (01 §2.4).
    let child = with(
        no_renderer,
        "format = \"note/1\"",
        "format = \"note/1\"\nparent = { id = \"core.blog\", version = \"^1\" }",
    );
    expect(&child, &ValidationContext::new(ModuleSource::Package), &[]);
}

#[test]
fn d8_isolation_frame_refused() {
    let src = with(RECIPE, "isolation = \"none\"", "isolation = \"frame\"");
    expect(
        &src,
        &recipe_ctx(),
        &[(E_MANIFEST_ISOLATION, "editor.isolation")],
    );
}

#[test]
fn d8_deadline_range() {
    for bad in [0, 10_001, 60_000] {
        let src = with(
            RECIPE,
            "deadline-ms = 2000",
            &format!("deadline-ms = {bad}"),
        );
        expect(
            &src,
            &recipe_ctx(),
            &[(E_MANIFEST_DEADLINE, "limits.deadline-ms")],
        );
    }
    for ok in [1, 10_000] {
        let src = with(RECIPE, "deadline-ms = 2000", &format!("deadline-ms = {ok}"));
        expect(&src, &recipe_ctx(), &[]);
    }
    syntax_error(&with(RECIPE, "deadline-ms = 2000", "deadline-ms = -1"));
}

#[test]
fn m1b_library_names_unique() {
    let src =
        format!("{RECIPE}\n[[libraries]]\nname = \"recipe-timer\"\nscript = \"lib/other.js\"\n");
    expect(
        &src,
        &recipe_ctx(),
        &[(E_MANIFEST_LIBRARY_DUPLICATE, "libraries[1].name")],
    );
}

// ---------------------------------------------------------------------------
// Checks and waivers (P5)
// ---------------------------------------------------------------------------

fn waive(check: &str, reason: &str) -> String {
    format!("{RECIPE}\n[[checks.waive]]\ncheck = \"{check}\"\nreason = \"{reason}\"\n")
}

#[test]
fn p5e_no_waive_blank_screen() {
    expect(
        &waive("blank-screen", "flashes on purpose"),
        &recipe_ctx(),
        &[(E_MANIFEST_WAIVER_NON_WAIVABLE, "checks.waive[1].check")],
    );
}

#[test]
fn p5e_no_waive_broken_resources() {
    expect(
        &waive("broken-resources", "the CDN is flaky"),
        &recipe_ctx(),
        &[(E_MANIFEST_WAIVER_NON_WAIVABLE, "checks.waive[1].check")],
    );
}

#[test]
fn p5c_waiver_needs_reason() {
    for reason in ["", "   ", "\\t\\n"] {
        expect(
            &waive("jank", reason),
            &recipe_ctx(),
            &[(E_MANIFEST_WAIVER_REASON, "checks.waive[1].reason")],
        );
    }
    let missing = with(
        RECIPE,
        "reason = \"Gallery scrolls sideways by design\"",
        "",
    );
    expect(
        &missing,
        &recipe_ctx(),
        &[(E_MANIFEST_WAIVER_REASON, "checks.waive[0].reason")],
    );
}

#[test]
fn p5d_waiver_without_scope_is_page_wide() {
    let src = waive("tap-targets", "dense data table");
    expect(&src, &recipe_ctx(), &[]);
    let m = parse(&src);
    assert!(m.checks.waive[1].scope.is_none());
}

#[test]
fn d8_waiver_names_known_check() {
    // Baseline 1–12, the chain's added checks and the module's own adds.
    for ok in [
        "layout-shift",
        "jank",
        "blog-margin-notes",
        "recipe-steps-visible",
    ] {
        expect(&waive(ok, "why"), &recipe_ctx(), &[]);
    }
    expect(
        &waive("not-a-check", "why"),
        &recipe_ctx(),
        &[(E_MANIFEST_WAIVER_UNKNOWN, "checks.waive[1].check")],
    );
    // core.blog's probes are known only through the chain (D8).
    let mut no_chain = recipe_ctx();
    no_chain.chain_checks.clear();
    expect(
        &waive("blog-margin-notes", "why"),
        &no_chain,
        &[(E_MANIFEST_WAIVER_UNKNOWN, "checks.waive[1].check")],
    );
}

#[test]
fn p5b_added_check_needs_probe() {
    let mut ctx = recipe_ctx();
    ctx.probes.clear();
    expect(RECIPE, &ctx, &[(E_MANIFEST_CHECK_PROBE, "checks.add[0]")]);
}

#[test]
fn d8_added_check_not_criterion_id() {
    for id in ["overlap", "blank-screen", "blog-wide-math"] {
        let src = with(
            RECIPE,
            "add = [\"recipe-steps-visible\"]",
            &format!("add = [\"{id}\"]"),
        );
        let mut ctx = recipe_ctx();
        ctx.probes.insert(id.to_owned());
        ctx.chain_checks.clear();
        expect(&src, &ctx, &[(E_MANIFEST_CHECK_RESERVED, "checks.add[0]")]);
    }
}

#[test]
fn d8_added_check_unique() {
    let twice = with(
        RECIPE,
        "add = [\"recipe-steps-visible\"]",
        "add = [\"recipe-steps-visible\", \"recipe-steps-visible\"]",
    );
    expect(
        &twice,
        &recipe_ctx(),
        &[(E_MANIFEST_CHECK_DUPLICATE, "checks.add[1]")],
    );
    let mut ctx = recipe_ctx();
    ctx.chain_checks.insert("recipe-steps-visible".to_owned());
    expect(
        RECIPE,
        &ctx,
        &[(E_MANIFEST_CHECK_DUPLICATE, "checks.add[0]")],
    );
}

// ---------------------------------------------------------------------------
// Header declarations (A7, D1)
// ---------------------------------------------------------------------------

fn header_key(key: &str) -> String {
    with(
        RECIPE,
        "\"recipe.serves\" = { type = \"integer\", nullable = true }",
        &format!("\"{key}\" = {{ type = \"string\" }}"),
    )
}

#[test]
fn a7_header_keys_in_own_namespace() {
    expect(
        &header_key("other.serves"),
        &recipe_ctx(),
        &[(E_MANIFEST_HEADER_NAMESPACE, "header.\"other.serves\"")],
    );
    for ok in ["recipe.serves", "recipe.prep_time", "recipe.x-1"] {
        expect(&header_key(ok), &recipe_ctx(), &[]);
    }
    let m = parse(&header_key("recipe.prep_time"));
    assert!(
        m.header["recipe.prep_time"].nullable,
        "nullable defaults to true"
    );
}

#[test]
fn d1_header_keys_not_in_ancestor_namespace() {
    expect(
        &header_key("blog.theme-note"),
        &recipe_ctx(),
        &[(E_MANIFEST_HEADER_ANCESTOR, "header.\"blog.theme-note\"")],
    );
}

#[test]
fn a7_header_key_syntax() {
    for bad in [
        "serves",
        "recipe.",
        "recipe.Serves",
        "recipe.a.b",
        "recipe.1x",
        ".serves",
    ] {
        let field = format!("header.\"{bad}\"");
        expect(
            &header_key(bad),
            &recipe_ctx(),
            &[(E_MANIFEST_HEADER_KEY, field.as_str())],
        );
    }
    let long = format!("recipe.{}", "k".repeat(65));
    let field = format!("header.\"{long}\"");
    expect(
        &header_key(&long),
        &recipe_ctx(),
        &[(E_MANIFEST_HEADER_KEY, field.as_str())],
    );
}

#[test]
fn a7_header_key_types_parse() {
    for ty in ["string", "integer", "number", "boolean", "date", "strings"] {
        let src = with(RECIPE, "type = \"integer\"", &format!("type = \"{ty}\""));
        expect(&src, &recipe_ctx(), &[]);
    }
    let required = with(RECIPE, "nullable = true", "nullable = false");
    assert!(!parse(&required).header["recipe.serves"].nullable);
}

// ---------------------------------------------------------------------------
// Slots and contributions (A5, D8)
// ---------------------------------------------------------------------------

fn feed_with(from: &str, to: &str) -> String {
    with(FEED, from, to)
}

#[test]
fn a5_slots_provides_not_standard() {
    let src = with(
        RECIPE,
        "provides = [\"entry-header\"]",
        "provides = [\"entry-header\", \"footer\"]",
    );
    expect(
        &src,
        &recipe_ctx(),
        &[(E_MANIFEST_SLOT_STANDARD, "slots.provides[1]")],
    );
}

#[test]
fn d8_contribution_names_unique() {
    let src = feed_with("name = \"subscribe\"", "name = \"feed-discovery\"");
    expect(
        &src,
        &builtin(),
        &[(E_MANIFEST_CONTRIBUTION_DUPLICATE, "contributions[1].name")],
    );
}

#[test]
fn d8_contribution_name_syntax() {
    for bad in ["Subscribe", "sub_scribe", "", "1st", "-x"] {
        let src = feed_with("name = \"subscribe\"", &format!("name = \"{bad}\""));
        expect(
            &src,
            &builtin(),
            &[(E_MANIFEST_CONTRIBUTION_NAME, "contributions[1].name")],
        );
    }
}

#[test]
fn a5_contribution_slot_standard_or_inner() {
    let src = feed_with("slot = \"header\"", "slot = \"entry-header\"");
    expect(
        &src,
        &builtin(),
        &[(W_MANIFEST_SLOT_UNRESOLVED, "contributions[1].slot")],
    );
    // Known once the caller supplies the targeted modules' inner slots.
    let mut ctx = builtin();
    ctx.inner_slots = set(&["entry-header"]);
    expect(&src, &ctx, &[]);
    // A near miss of a standard slot is an error, not a warning.
    for near in ["Header", "headers", "after_entry", "footers"] {
        let src = feed_with("slot = \"header\"", &format!("slot = \"{near}\""));
        expect(
            &src,
            &builtin(),
            &[(E_MANIFEST_CONTRIBUTION_SLOT, "contributions[1].slot")],
        );
    }
    for standard in ["header", "after-entry", "footer"] {
        let src = feed_with("slot = \"header\"", &format!("slot = \"{standard}\""));
        expect(&src, &builtin(), &[]);
    }
}

#[test]
fn d8_head_link_only_in_head_links() {
    let src = feed_with("slot = \"head-links\"", "slot = \"footer\"");
    expect(
        &src,
        &builtin(),
        &[(E_MANIFEST_CONTRIBUTION_ITEM, "contributions[0].item")],
    );
    let src = feed_with("slot = \"header\"", "slot = \"head-links\"");
    expect(
        &src,
        &builtin(),
        &[(E_MANIFEST_CONTRIBUTION_ITEM, "contributions[1].item")],
    );
}

#[test]
fn a5_head_link_needs_rel() {
    let src = feed_with("rel = \"alternate\"\n", "");
    expect(
        &src,
        &builtin(),
        &[(E_MANIFEST_CONTRIBUTION_FIELD, "contributions[0].rel")],
    );
    let src = feed_with("rel = \"alternate\"", "rel = \" \"");
    expect(
        &src,
        &builtin(),
        &[(E_MANIFEST_CONTRIBUTION_FIELD, "contributions[0].rel")],
    );
}

#[test]
fn a5_link_needs_label() {
    let src = feed_with("label = \"Subscribe\"\n", "");
    expect(
        &src,
        &builtin(),
        &[(E_MANIFEST_CONTRIBUTION_FIELD, "contributions[1].label")],
    );
}

#[test]
fn a5_contribution_placeholders() {
    let src = feed_with(
        "href = \"{instance}/feed.xml\"\nlabel = \"Subscribe\"",
        "href = \"{instance}/{slug}.xml\"\nlabel = \"Subscribe\"",
    );
    expect(
        &src,
        &builtin(),
        &[(E_MANIFEST_CONTRIBUTION_PLACEHOLDER, "contributions[1].href")],
    );
    for bad in ["{name}", "{title", "Sub}scribe"] {
        let src = feed_with("label = \"Subscribe\"", &format!("label = \"{bad}\""));
        expect(
            &src,
            &builtin(),
            &[(
                E_MANIFEST_CONTRIBUTION_PLACEHOLDER,
                "contributions[1].label",
            )],
        );
    }
    let src = feed_with("label = \"Subscribe\"", "label = \"Subscribe to {title}\"");
    expect(&src, &builtin(), &[]);
}

#[test]
fn a5_contribution_href_schemes() {
    for bad in [
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        "data:text/html,hi",
        "http://example.org/feed.xml",
        "//example.org/feed.xml",
        "/feed.xml",
        "{title}/x",
        "vbscript:x",
        "file:///etc/passwd",
    ] {
        let src = feed_with(
            "href = \"{instance}/feed.xml\"\nlabel = \"Subscribe\"",
            &format!("href = \"{bad}\"\nlabel = \"Subscribe\""),
        );
        expect(
            &src,
            &builtin(),
            &[(E_MANIFEST_CONTRIBUTION_HREF, "contributions[1].href")],
        );
    }
    for ok in [
        "https://example.org/feed.xml",
        "feed.xml",
        "../shared/x.xml",
        "{instance}/",
    ] {
        let src = feed_with(
            "href = \"{instance}/feed.xml\"\nlabel = \"Subscribe\"",
            &format!("href = \"{ok}\"\nlabel = \"Subscribe\""),
        );
        expect(&src, &builtin(), &[]);
    }
}

#[test]
fn a5_contribution_icon_is_module_file() {
    for bad in [
        "feed.svg",
        "module:",
        "module:../feed.svg",
        "https://example.org/i.svg",
    ] {
        let src = feed_with("icon = \"module:feed.svg\"", &format!("icon = \"{bad}\""));
        expect(
            &src,
            &builtin(),
            &[(E_MANIFEST_CONTRIBUTION_ICON, "contributions[1].icon")],
        );
    }
    let src = feed_with(
        "icon = \"module:feed.svg\"",
        "icon = \"module:icons/feed.svg\"",
    );
    expect(&src, &builtin(), &[]);
}

#[test]
fn a5_contribution_defaults() {
    let src = feed_with("order = 100\nrequires-js = false\n", "");
    let m = parse(&src);
    assert_eq!(m.contributions[1].order, None);
    assert!(
        !m.contributions[1].requires_js,
        "requires-js defaults to false (D8)"
    );
    let untargeted = feed_with(
        "target = { modules = [\"core.blog\", \"core.aggregator\"] }\norder",
        "order",
    );
    assert!(parse(&untargeted).contributions[1].target.is_none());
    expect(&untargeted, &builtin(), &[]);
}

#[test]
fn several_rules_report_in_a_fixed_order() {
    let src = with(FEED, "host-api = \"^0.1\"", "host-api = \"^9\"");
    let src = with(&src, "name = \"subscribe\"", "name = \"feed-discovery\"");
    let ctx = ValidationContext::new(ModuleSource::Package);
    expect(
        &src,
        &ctx,
        &[
            (E_MANIFEST_CORE_RESERVED, "module.id"),
            (E_MANIFEST_HOST_API, "module.host-api"),
            (E_MANIFEST_CONTRIBUTION_DUPLICATE, "contributions[1].name"),
        ],
    );
}

// ---------------------------------------------------------------------------
// Security review additions (04 M6, M7, M8)
// ---------------------------------------------------------------------------

fn feed_href(href: &str) -> String {
    feed_with(
        "href = \"{instance}/feed.xml\"\nlabel = \"Subscribe\"",
        &format!("href = '{href}'\nlabel = \"Subscribe\""),
    )
}

#[test]
fn m7_href_instance_needs_a_separator() {
    for bad in [
        "{instance}javascript:alert(1)",
        "{instance}x/feed.xml",
        "{instance}.xml",
    ] {
        expect(
            &feed_href(bad),
            &builtin(),
            &[(E_MANIFEST_CONTRIBUTION_HREF, "contributions[1].href")],
        );
    }
    for ok in [
        "{instance}",
        "{instance}/",
        "{instance}?p=2",
        "{instance}#feed",
    ] {
        expect(&feed_href(ok), &builtin(), &[]);
    }
}

#[test]
fn m7_href_refuses_markup_characters() {
    for bad in [
        "feed.xml\"onmouseover=\"x",
        "<script>",
        "a>b",
        "a`b",
        "{instance}/a\"b",
    ] {
        expect(
            &feed_href(bad),
            &builtin(),
            &[(E_MANIFEST_CONTRIBUTION_HREF, "contributions[1].href")],
        );
    }
    // A single quote needs a basic TOML string.
    let src = feed_with(
        "href = \"{instance}/feed.xml\"\nlabel = \"Subscribe\"",
        "href = \"feed.xml'x\"\nlabel = \"Subscribe\"",
    );
    expect(
        &src,
        &builtin(),
        &[(E_MANIFEST_CONTRIBUTION_HREF, "contributions[1].href")],
    );
}

#[test]
fn m6_custom_element_names() {
    for bad in [
        "recipetimer",
        "Recipe-timer",
        "1-timer",
        "recipe-timer!",
        "font-face",
        "annotation-xml",
    ] {
        let src = with(
            RECIPE,
            "custom-elements = [\"recipe-timer\"]",
            &format!("custom-elements = [\"recipe-timer\", \"{bad}\"]"),
        );
        expect(
            &src,
            &recipe_ctx(),
            &[(E_MANIFEST_CUSTOM_ELEMENT, "libraries[0].custom-elements[1]")],
        );
    }
    let src = with(
        RECIPE,
        "custom-elements = [\"recipe-timer\"]",
        "custom-elements = [\"recipe-timer\", \"recipe.step-1\", \"x-y_z\"]",
    );
    expect(&src, &recipe_ctx(), &[]);
}

#[test]
fn t7_8_check_id_syntax() {
    for bad in ["Blank-Screen", "recipe_steps", "../escape", "1st", "-x", ""] {
        let src = with(
            RECIPE,
            "add = [\"recipe-steps-visible\"]",
            &format!("add = ['{bad}']"),
        );
        let mut ctx = recipe_ctx();
        ctx.probes.insert(bad.to_owned());
        // The id names checks/<id>.js, so only the id error is reported.
        expect(&src, &ctx, &[(E_MANIFEST_CHECK_ID, "checks.add[0]")]);
    }
    let long = "k".repeat(65);
    let src = with(
        RECIPE,
        "add = [\"recipe-steps-visible\"]",
        &format!("add = [\"{long}\"]"),
    );
    expect(
        &src,
        &recipe_ctx(),
        &[(E_MANIFEST_CHECK_ID, "checks.add[0]")],
    );
}

#[test]
fn t8_6_head_link_rel_allowlist() {
    for ok in ALLOWED_RELS {
        let src = feed_with("rel = \"alternate\"", &format!("rel = \"{ok}\""));
        expect(&src, &builtin(), &[]);
    }
    for bad in [
        "stylesheet",
        "preload",
        "modulepreload",
        "import",
        "ALTERNATE",
        "alternate stylesheet",
    ] {
        let src = feed_with("rel = \"alternate\"", &format!("rel = \"{bad}\""));
        expect(
            &src,
            &builtin(),
            &[(E_MANIFEST_CONTRIBUTION_REL, "contributions[0].rel")],
        );
    }
    // A rel on a visible link follows the same list.
    let src = feed_with(
        "label = \"Subscribe\"",
        "label = \"Subscribe\"\nrel = \"noopener\"",
    );
    expect(
        &src,
        &builtin(),
        &[(E_MANIFEST_CONTRIBUTION_REL, "contributions[1].rel")],
    );
}
