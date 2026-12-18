//! Page assembly tests (phase 12).

use std::collections::BTreeMap;

use serde_json::json;

use super::*;
use crate::{Page, Query, RenderCore};

/// A root module that needs JavaScript and declares a custom element.
const JS_ROOT: &str = "[module]\nid = \"t.page\"\nversion = \"1.0.0\"\nhost-api = \"^0.1\"\n\
    format = \"page/1\"\nrequires-js = true\n[renderer]\nwasm = \"renderer.wasm\"\n\
    sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\
    [[libraries]]\nname = \"widget\"\nscript = \"widget.js\"\ncustom-elements = [\"x-widget\"]\n\
    requires-js = true\n";
/// A root module that works without JavaScript, with a library that
/// doesn't need it and one that does (an inconsistent manifest).
const PLAIN_ROOT: &str = "[module]\nid = \"t.plain\"\nversion = \"1.0.0\"\nhost-api = \"^0.1\"\n\
    format = \"plain/1\"\n[renderer]\nwasm = \"renderer.wasm\"\n\
    sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\
    [[libraries]]\nname = \"gallery\"\nscript = \"lib/gallery.js\"\n\
    css = [\"lib/gallery.css\", \"lib/print.css\"]\n\
    [[libraries]]\nname = \"fancy\"\nscript = \"lib/fancy.js\"\nrequires-js = true\n";

fn lock() -> String {
    let mut s = String::from("version = 1\n");
    for (id, v) in [("t.page", "1.0.0"), ("t.plain", "1.0.0")] {
        s.push_str(&format!(
            "[[module]]\nid = \"{id}\"\nversion = \"{v}\"\nsha256 = \"{}\"\nsource = \"package\"\n",
            "0".repeat(64)
        ));
    }
    s
}

fn entry(id: &str, module: &str) -> String {
    format!("+++\nid = \"{id}\"\nmodule = \"{module}\"\n+++\n::: title\nT\n:::\n::: body\nB\n:::\n")
}

pub(super) fn core_with(profile: &str) -> RenderCore {
    let snap = json!({
        "version": 1, "profile": profile, "lock": lock(),
        "config": "url = \"https://example.org/\"\ntitle = \"Margins\"\nlang = \"en\"\n\
                   citation-style = \"chicago\"\n",
        "manifests": [
            {"id": "t.page", "version": "1.0.0", "source": JS_ROOT},
            {"id": "t.plain", "version": "1.0.0", "source": PLAIN_ROOT},
        ],
        "files": [],
        "entries": [
            {"path": "_source/blog/js.md", "source": entry("js", "t.page@1")},
            {"path": "_source/blog/plain.md", "source": entry("plain", "t.plain@1")},
            {"path": "_source/index.md", "source": entry("home", "t.plain@1")},
        ],
    });
    let mut rc = RenderCore::new();
    let loaded = rc.load(&serde_json::to_vec(&snap).unwrap_or_default());
    assert!(loaded.is_ok(), "{loaded:?}");
    rc
}

fn output(main: &str) -> Output {
    Output {
        page: Some(Page {
            main: main.to_owned(),
            ..Page::default()
        }),
        aux_files: Vec::new(),
    }
}

fn main_of(html: &str) -> &str {
    let start = html.find("<main>").map_or(0, |i| i + "<main>".len());
    let end = html.find("</main>").unwrap_or(html.len());
    html.get(start..end).unwrap_or_default()
}

fn assemble(rc: &RenderCore, id: &str, main: &str) -> Result<Assembled, Vec<Diagnostic>> {
    rc.assemble_page(id, &output(main), &table(&ALL))
}

/// Phase 12 decision J: assembly is for publish snapshots only.
#[test]
fn j_assembly_refused_outside_the_publish_profile() {
    let rc = core_with("editor");
    let e = assemble(&rc, "plain", "<p>x</p>").expect_err("editor profile");
    assert_eq!(e.first().map(|d| d.code.as_str()), Some(E_ASSEMBLY_PROFILE));
}

/// Spec §3.9, requirement M7: a requiring page's single root gets the
/// hook; several roots or bare text are wrapped.
#[test]
fn m7_requires_js_root_marked_or_wrapped() {
    let rc = core_with("publish");
    let one = assemble(&rc, "js", "\n<article class=\"a\"><p>x</p></article>\n").expect("one root");
    assert_eq!(
        main_of(&one.html),
        "\n<article class=\"a\" data-requires-js=\"\"><p>x</p></article>\n"
    );
    let kept = assemble(&rc, "js", "<div data-requires-js><p>x</p></div>").expect("marked");
    assert_eq!(
        main_of(&kept.html),
        "<div data-requires-js=\"\"><p>x</p></div>"
    );
    let two = assemble(&rc, "js", "<p>a</p><p>b</p>").expect("two roots");
    assert_eq!(
        main_of(&two.html),
        "<div data-requires-js=\"\"><p>a</p><p>b</p></div>"
    );
    let text = assemble(&rc, "js", "just text").expect("bare text");
    assert_eq!(
        main_of(&text.html),
        "<div data-requires-js=\"\">just text</div>"
    );
    let empty = assemble(&rc, "js", "  ").expect("empty");
    assert_eq!(main_of(&empty.html), "  ");
}

/// Phase 12 decision I: a page that works without JavaScript keeps no
/// `data-requires-js`, at any depth.
#[test]
fn m7_hook_removed_on_pages_without_js() {
    let rc = core_with("publish");
    let a = assemble(
        &rc,
        "plain",
        "<article class=\"ann-entry\" data-ann-entry data-requires-js><p data-requires-js>x</p></article>",
    )
    .expect("assembles");
    assert_eq!(
        main_of(&a.html),
        "<article class=\"ann-entry\" data-ann-entry=\"\"><p>x</p></article>"
    );
}

/// 04 M6: step 1 sanitizes the page part with the `module` profile; the
/// chain's libraries' custom elements are kept, others dropped.
#[test]
fn m6_page_part_sanitized_with_the_chain_custom_elements() {
    let rc = core_with("publish");
    let js = assemble(
        &rc,
        "js",
        "<div><x-widget onclick=\"a()\">w</x-widget><x-other>o</x-other><script>b()</script></div>",
    )
    .expect("assembles");
    assert_eq!(
        main_of(&js.html),
        "<div data-requires-js=\"\"><x-widget>w</x-widget>o</div>"
    );
    let plain = assemble(&rc, "plain", "<x-widget>w</x-widget>").expect("assembles");
    assert_eq!(main_of(&plain.html), "w");
}

/// 01 §2.6, 04 M8 and M9: aux names and sizes are checked again.
#[test]
fn m9_aux_files_checked_before_anything_is_written() {
    let rc = core_with("publish");
    let mut out = output("<p>x</p>");
    out.aux_files = vec![
        ("notes.txt".to_owned(), vec![b'x'; MAX_OUTPUT_BYTES]),
        ("index.html".to_owned(), Vec::new()),
        ("big.json".to_owned(), vec![b'x'; MAX_OUTPUT_BYTES + 1]),
    ];
    let e = rc.assemble_page("plain", &out, &[]).expect_err("refused");
    let codes: Vec<&str> = e.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, [E_AUX_NAME, E_BUDGET]);
    assert!(e.iter().any(|d| d.message.contains("big.json")));
}

/// 04 M7, T4.3 (phase 12 security review, accepted 2026-12-17): a browser
/// runs script from an `.xml` file through XHTML, SVG or MathML elements or
/// an `xml-stylesheet`, so those are refused, with a DOCTYPE, an encoding
/// other than UTF-8 and malformed XML; a feed with escaped or CDATA HTML
/// content passes, and `.json` and `.txt` files aren't read as XML.
#[test]
fn t4_3_xml_aux_files_that_could_run_script_refused() {
    let rc = core_with("publish");
    let atom = "http://www.w3.org/2005/Atom";
    let check = |name: &str, text: &[u8]| {
        let mut out = output("<p>x</p>");
        out.aux_files = vec![(name.to_owned(), text.to_vec())];
        rc.assemble_page("plain", &out, &[])
    };
    for ok in [
        format!(
            "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<feed xmlns=\"{atom}\">\
             <title type=\"html\">&lt;script&gt;x&lt;/script&gt;</title>\
             <content type=\"html\"><![CDATA[<svg onload=x><script>x</script>]]></content>\
             <!-- <!DOCTYPE x> <?xml-stylesheet href=\"x\"?> --><?other x?></feed>"
        ),
        "<?xml version='1.0' encoding='UTF-8' standalone='yes'?><rss version=\"2.0\"/>".to_owned(),
        "<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"><url/></urlset>".to_owned(),
        "<r xmlns=\"urn:a\"><x xmlns=\"\"/></r>".to_owned(),
        // Escaped or CDATA markup in content isn't a declaration, however
        // often it says `xmlns` (follow-up review).
        format!(
            "<feed xmlns=\"{atom}\"><content type=\"html\">{}<![CDATA[{}]]></content>\
             <!-- {} --><x a=\"xmlns:p\" b='>xmlns'/></feed>",
            "&lt;math xmlns=&quot;http://www.w3.org/1998/Math/MathML&quot;&gt;".repeat(40),
            "<svg xmlns=\"http://www.w3.org/2000/svg\"/>".repeat(40),
            " xmlns:p=\"u\"".repeat(40)
        ),
    ] {
        assert!(check("feed.xml", ok.as_bytes()).is_ok(), "{ok}");
    }
    for (bad, why) in [
        (
            format!(
                "<feed xmlns=\"{atom}\"><content type=\"xhtml\">\
                 <div xmlns=\"http://www.w3.org/1999/xhtml\"><script>x</script></div>\
                 </content></feed>"
            ),
            "XHTML namespace",
        ),
        (
            "<r xmlns:h=\"http://www.w3.org/1999/xhtml\"><h:script>x</h:script></r>".to_owned(),
            "XHTML namespace",
        ),
        (
            "<r xmlns=\"http&#x3a;//www.w3.org/1999/xhtml\"/>".to_owned(),
            "XHTML namespace",
        ),
        (
            "<r xmlns:h=\"http://www.w3.org/1999/xhtml\" h:onclick=\"x\"/>".to_owned(),
            "XHTML namespace",
        ),
        // A declaration nothing uses counts too.
        (
            "<r><x xmlns:h=\"http://www.w3.org/1999/xhtml\"/></r>".to_owned(),
            "XHTML namespace",
        ),
        // Follow-up review: libxml2 skips an empty prefixed binding and
        // keeps the outer one, so this <h:script> runs there.
        (
            "<r xmlns:h=\"http://www.w3.org/1999/xhtml\">\
             <h:script xmlns:h=\"\">alert(1)</h:script></r>"
                .to_owned(),
            "XHTML namespace",
        ),
        ("<r><x xmlns:h=\"\"/></r>".to_owned(), "empty namespace"),
        // Follow-up review: browsers sniff an encoding from any start
        // `<?xml`, so a look-alike PI could make them read Shift_JIS and
        // turn comment text into live markup.
        (
            "<?xml-x encoding=\"Shift_JIS\"?><r><![CDATA[\u{c1}]]><!-- ]]>\
             <h:script xmlns:h=\"http://www.w3.org/1999/xhtml\">alert(1)</h:script> --></r>"
                .to_owned(),
            "Shift_JIS",
        ),
        ("<?xmlfoo encoding='GBK'?><r/>".to_owned(), "GBK"),
        ("<?xml-x?><r/>".to_owned(), "reserved"),
        ("<r><?XML-model href=\"s\"?></r>".to_owned(), "reserved"),
        (
            "\u{feff}<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><r/>".to_owned(),
            "Shift_JIS",
        ),
        (
            "\u{feff}\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?><r/>".to_owned(),
            "byte order mark",
        ),
        (
            "<?xml version=\"1.0\" encoding=\"x>".to_owned(),
            "can't be read",
        ),
        (
            "<?xml version=\"1.0>\" encoding=\"utf-8\"?><r/>".to_owned(),
            "`>` inside it",
        ),
        (
            "<r><svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"x\"/></r>".to_owned(),
            "SVG namespace",
        ),
        (
            "<r><math xmlns=\"http://www.w3.org/1998/Math/MathML\"/></r>".to_owned(),
            "MathML namespace",
        ),
        (
            "<?xml-stylesheet type=\"text/xsl\" href=\"s.xsl\"?><r/>".to_owned(),
            "xml-stylesheet",
        ),
        (
            "<r><?Xml-StyleSheet href=\"s.css\"?></r>".to_owned(),
            "xml-stylesheet",
        ),
        ("<!DOCTYPE r><r/>".to_owned(), "DOCTYPE"),
        (
            "<!DOCTYPE r [<!ENTITY e \"x\">]><r>&e;</r>".to_owned(),
            "DOCTYPE",
        ),
        (
            "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><r/>".to_owned(),
            "encoding",
        ),
        ("<r>".to_owned(), "well-formed"),
        ("plain text".to_owned(), "well-formed"),
    ] {
        let e = check("feed.xml", bad.as_bytes()).expect_err(&bad);
        assert_eq!(e.len(), 1, "{e:?}");
        assert_eq!(e[0].code, E_AUX_CONTENT, "{bad}");
        assert!(e[0].message.starts_with("aux file \"feed.xml\": "), "{e:?}");
        assert!(e[0].message.contains(why), "{why}: {}", e[0].message);
    }
    // Messages quote names shortened (follow-up review).
    let long = format!(
        "<{0} xmlns=\"http://www.w3.org/2000/svg\"/>",
        "n".repeat(10_000)
    );
    let e = check("feed.xml", long.as_bytes()).expect_err("long name");
    assert!(e[0].message.len() < 300, "{}", e[0].message.len());
    let e = check("feed.xml", b"<r>\xff</r>").expect_err("not UTF-8");
    assert!(e[0].message.contains("UTF-8"), "{e:?}");
    // Past the namespace cap: E-BUDGET, as for an SVG file (04 M9).
    for count in [33, 300] {
        let many = format!("<r>{}</r>", "<a xmlns:p=\"urn:x\"/>".repeat(count));
        let e = check("feed.xml", many.as_bytes()).expect_err("namespaces");
        assert_eq!(e[0].code, E_BUDGET, "{e:?}");
    }
    let fits = format!("<r>{}</r>", "<a xmlns:p=\"urn:x\"/>".repeat(32));
    assert!(check("feed.xml", fits.as_bytes()).is_ok());
    for name in ["data.json", "notes.txt"] {
        assert!(
            check(
                name,
                b"<!DOCTYPE r><svg xmlns=\"http://www.w3.org/2000/svg\"/>"
            )
            .is_ok()
        );
    }
}

/// 01 §4.3, phase 12 decision J: a page part that fits but makes the
/// assembled page pass 16 MiB is `E-BUDGET`.
#[test]
fn m9_assembled_page_capped() {
    let rc = core_with("publish");
    let big = format!("<p>{}</p>", "x".repeat(MAX_OUTPUT_BYTES - 10));
    let e = assemble(&rc, "plain", &big).expect_err("too big");
    assert_eq!(e.first().map(|d| d.code.as_str()), Some(E_BUDGET));
    assert!(
        e.iter()
            .any(|d| d.message.starts_with("the assembled page")),
        "{e:?}"
    );
}

/// An output with no page (`core.feed`) assembles to an empty page, and
/// the page folder follows the entry path; the root page is `""`.
#[test]
fn a5_pageless_output_and_page_paths() {
    let rc = core_with("publish");
    let feed = rc
        .assemble_page("plain", &Output::default(), &[])
        .expect("no page");
    assert_eq!(
        (feed.path.as_str(), feed.html.as_str()),
        ("blog/plain/", "")
    );
    let home = assemble(&rc, "home", "<p>h</p>").expect("root");
    assert_eq!(home.path, "");
    let missing = assemble(&rc, "nope", "<p>x</p>").expect_err("unknown");
    assert_eq!(missing.first().map(|d| d.code.as_str()), Some(E_SNAPSHOT));
}

fn table(keys: &[&str]) -> Vec<Resource> {
    keys.iter()
        .map(|k| Resource {
            key: (*k).to_owned(),
            path: if k.starts_with("katex:") {
                format!("shared/katex/0.18.10/{}.h1", k.replace([':', '/'], "-"))
            } else {
                format!("shared/{}.h1", k.replace([':', '/'], "-"))
            },
        })
        .collect()
}

const ALL: [&str; 9] = [
    "rt:ann-focus",
    "rt:cite-popup",
    "rt:tx-refresh",
    "rt:list-search",
    "katex:css",
    "lib:t.plain/lib/gallery.js",
    "lib:t.plain/lib/gallery.css",
    "lib:t.plain/lib/print.css",
    "lib:t.page/widget.js",
];

/// Phase 12 decision C: each runtime file follows render-core's own
/// vocabulary in the part, `list-search.js` the search index; libraries
/// come in the page's order, CSS before KaTeX's; URLs are page-relative.
#[test]
fn c_runtime_and_libraries_follow_what_the_page_uses() {
    let rc = core_with("publish");
    let mut out = output(
        "<article class=\"ann-entry\" data-ann-entry><a class=\"cite\" href=\"#b1\">1</a>\
         <span class=\"math math-inline\">x</span><div class=\"tx\" data-tx-src=\"../a/\">c</div></article>",
    );
    if let Some(p) = &mut out.page {
        p.libraries = vec!["gallery".into(), "gallery".into()];
        p.search_index = Some(Query::default());
    }
    let a = rc
        .assemble_page("plain", &out, &table(&ALL))
        .expect("assembles");
    let head = a.html.split("</head>").next().unwrap_or_default();
    assert!(
        head.ends_with(
            "\n  <link rel=\"stylesheet\" href=\"../../shared/lib-t.plain-lib-gallery.css.h1\">\
             \n  <link rel=\"stylesheet\" href=\"../../shared/lib-t.plain-lib-print.css.h1\">\
             \n  <link rel=\"stylesheet\" href=\"../../shared/katex/0.18.10/katex-css.h1\">\n"
        ),
        "{head}"
    );
    assert!(
        a.html.ends_with(
            "</main>\n<script src=\"../../shared/rt-ann-focus.h1\"></script>\
             \n<script src=\"../../shared/rt-cite-popup.h1\"></script>\
             \n<script src=\"../../shared/rt-tx-refresh.h1\"></script>\
             \n<script src=\"../../shared/rt-list-search.h1\"></script>\
             \n<script type=\"module\" src=\"../../shared/lib-t.plain-lib-gallery.js.h1\"></script>\
             \n</body>\n</html>\n"
        ),
        "{}",
        a.html
    );
    let mut want: Vec<String> = table(&ALL[..8]).into_iter().map(|r| r.path).collect();
    want.sort();
    assert_eq!(a.resources, want);

    let bare = rc
        .assemble_page("plain", &output("<p>x</p>"), &table(&ALL))
        .expect("bare");
    assert!(
        !bare.html.contains("<script") && !bare.html.contains("rel=\"stylesheet\""),
        "{}",
        bare.html
    );
    assert!(bare.resources.is_empty());
}

/// Decision B: a file the page needs and the host didn't give, a key
/// given twice or an unsafe path is `E-ASSEMBLY-RESOURCE`.
#[test]
fn b_missing_duplicate_or_unsafe_resources_refused() {
    let rc = core_with("publish");
    let math = output("<span class=\"math\">x</span>");
    let e = rc.assemble_page("plain", &math, &[]).expect_err("no katex");
    assert_eq!(
        e.first().map(|d| d.code.as_str()),
        Some(E_ASSEMBLY_RESOURCE)
    );
    assert!(e.iter().any(|d| d.message.contains("katex:css")));
    // Each error names the page's entry (phase 12 security review).
    assert!(
        e.iter()
            .all(|d| d.entry.as_ref().map(ToString::to_string).as_deref() == Some("plain")),
        "{e:?}"
    );
    let mut twice = table(&["katex:css"]);
    twice.extend(table(&["katex:css"]));
    let e = rc.assemble_page("plain", &math, &twice).expect_err("twice");
    assert!(e.iter().any(|d| d.message.contains("given twice")), "{e:?}");
    let unsafe_path = [Resource {
        key: "katex:css".into(),
        path: "../x.css".into(),
    }];
    let e = rc
        .assemble_page("plain", &math, &unsafe_path)
        .expect_err("unsafe");
    assert!(e.iter().any(|d| d.message.contains("unsafe path")), "{e:?}");
}

/// Decision C, 05 B25: a library outside the chain, or one that needs
/// JavaScript on a page that doesn't, is `E-ASSEMBLY-LIBRARY`; a page
/// that needs JavaScript loads its library as an ES module.
#[test]
fn c_libraries_checked_against_the_chain_and_requires_js() {
    let rc = core_with("publish");
    for (id, lib) in [("plain", "widget"), ("plain", "fancy")] {
        let mut out = output("<p>x</p>");
        if let Some(p) = &mut out.page {
            p.libraries = vec![lib.into()];
        }
        let e = rc.assemble_page(id, &out, &table(&ALL)).expect_err(lib);
        assert_eq!(
            e.first().map(|d| d.code.as_str()),
            Some(E_ASSEMBLY_LIBRARY),
            "{lib}"
        );
    }
    let mut out = output("<x-widget>w</x-widget>");
    if let Some(p) = &mut out.page {
        p.libraries = vec!["widget".into()];
    }
    let a = rc.assemble_page("js", &out, &table(&ALL)).expect("js page");
    assert!(a.html.contains(
        "<script type=\"module\" src=\"../../shared/lib-t.page-widget.js.h1\"></script>"
    ));
}

/// A module that adds a check and waives or exempts others, as written
/// (the snapshot's manifests are not validated again at install).
fn waiving(waivers: &str) -> RenderCore {
    let root = format!(
        "[module]\nid = \"t.w\"\nversion = \"2.1.0\"\nhost-api = \"^0.1\"\nformat = \"w/1\"\n\
         [renderer]\nwasm = \"renderer.wasm\"\nsha256 = \"{z}\"\n\
         [checks]\nadd = [\"w-probe\"]\n{waivers}",
        z = "0".repeat(64)
    );
    let snap = json!({
        "version": 1, "profile": "publish",
        "config": "url = \"https://example.org/\"\ntitle = \"M\"\nlang = \"en\"\n\
                   citation-style = \"chicago\"\n",
        "lock": format!(
            "version = 1\n[[module]]\nid = \"t.w\"\nversion = \"2.1.0\"\nsha256 = \"{}\"\n\
             source = \"package\"\n",
            "0".repeat(64)
        ),
        "manifests": [{"id": "t.w", "version": "2.1.0", "source": root}],
        "files": [],
        "entries": [{"path": "_source/w.md", "source": entry("w", "t.w@2")}],
    });
    let mut rc = RenderCore::new();
    let loaded = rc.load(&serde_json::to_vec(&snap).unwrap_or_default());
    assert!(loaded.is_ok(), "{loaded:?}");
    rc
}

/// P5, decision G: the plan lists every check that runs, waived ones
/// included, with the declaring module of added ones; page-wide waivers
/// and scoped exemptions are kept apart.
#[test]
fn p5_effective_checks_include_waived() {
    let rc = waiving(
        "[[checks.waive]]\ncheck = \"jank\"\nreason = \"long list\"\n\
         [[checks.waive]]\ncheck = \"overlap\"\nscope = { selector = \".x\" }\nreason = \"r\"\n",
    );
    let a = rc
        .assemble_page("w", &output("<p>x</p>"), &[])
        .expect("assembles");
    let plan: serde_json::Value = serde_json::from_str(&a.plan).expect("JSON");
    let ids: Vec<&str> = plan["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["id"].as_str())
        .collect();
    let mut want: Vec<&str> = model::checks::BASELINE.iter().map(|c| c.id).collect();
    want.push("w-probe");
    assert_eq!(ids, want);
    assert!(ids.contains(&"jank"), "waived checks are still listed");
    assert_eq!(
        plan["checks"][12],
        json!({"id": "w-probe", "module": "t.w"})
    );
    assert_eq!(
        (&plan["page"], &plan["module"], &plan["requires_js"]),
        (&json!("w/"), &json!("t.w@2.1.0"), &json!(false))
    );
    assert_eq!(
        plan["waivers"],
        json!([{"check": "jank", "module": "t.w", "reason": "long list"}])
    );
    assert_eq!(
        plan["exemptions"],
        json!([{"check": "overlap", "selector": ".x", "module": "t.w", "reason": "r"}])
    );
}

/// P5, decision G: assembly fails closed on a waiver of a non-waivable
/// check, of a check that doesn't run, or without a reason.
#[test]
fn p5_waiver_of_non_waivable_check_refused() {
    for (waive, why) in [
        (
            "check = \"broken-resources\"\nreason = \"r\"",
            "can't be waived",
        ),
        (
            "check = \"blank-screen\"\nscope = { selector = \"p\" }\nreason = \"r\"",
            "can't be waived",
        ),
        ("check = \"blog-wide-math\"\nreason = \"r\"", "doesn't run"),
        ("check = \"jank\"\nreason = \"  \"", "without a reason"),
    ] {
        let rc = waiving(&format!("[[checks.waive]]\n{waive}\n"));
        let e = rc
            .assemble_page("w", &output("<p>x</p>"), &[])
            .expect_err(why);
        assert_eq!(
            e.first().map(|d| d.code.as_str()),
            Some(E_ASSEMBLY_WAIVER),
            "{why}"
        );
        assert!(e.iter().any(|d| d.message.contains(why)), "{e:?}");
    }
}

fn index_of(rc: &RenderCore) -> &SiteIndex {
    rc.index.as_ref().expect("a snapshot")
}

/// Phase 12 prompt and decision M, 04 M6: a template fault that writes an
/// event handler into a region that varies fails step 7, whatever region
/// it is in.
#[test]
fn m6_assert_policy_catches_an_injected_onclick() {
    let rc = core_with("publish");
    let faults: [fn(&mut Body); 3] = [
        |b| {
            b.header =
                "<header data-slot=\"header\"><ul><li><a href=\"../x/\" onclick=\"steal()\">x</a>\
                        </li></ul></header>"
                    .into();
        },
        |b| {
            b.main
                .push_str("<div data-slot=\"after-entry\" onclick=\"steal()\"></div>")
        },
        |b| b.footer = "<footer onclick=\"steal()\"></footer>".into(),
    ];
    for fault in faults {
        let e = assemble_with(
            index_of(&rc),
            "plain",
            &output("<p>x</p>"),
            &table(&ALL),
            fault,
        )
        .expect_err("onclick");
        assert_eq!(e.first().map(|d| d.code.as_str()), Some(sanitize::E_POLICY));
        assert!(e.iter().any(|d| d.message.contains("onclick")), "{e:?}");
    }
    let clean = assemble_with(
        index_of(&rc),
        "plain",
        &output("<p>x</p>"),
        &table(&ALL),
        |_| {},
    );
    assert!(clean.is_ok(), "{clean:?}");
}

/// 04 T8.7: an `id` repeated across regions (a slot item and the module's
/// part) fails step 7.
#[test]
fn t8_7_duplicate_ids_refused() {
    let rc = core_with("publish");
    let e = assemble_with(
        index_of(&rc),
        "plain",
        &output("<p id=\"top\">x</p>"),
        &table(&ALL),
        |b| {
            b.footer = "<footer data-slot=\"footer\"><ul><li id=\"top\">y</li></ul></footer>".into()
        },
    )
    .expect_err("duplicate id");
    assert_eq!(e.first().map(|d| d.code.as_str()), Some(sanitize::E_POLICY));
    assert!(e.iter().any(|d| d.message.contains("used twice")), "{e:?}");
}

/// Decision D: step 1 writes every placeholder in one form, its content
/// and other attributes dropped, and an unfilled one is removed.
#[test]
fn a5_inner_slot_placeholders_normalized_and_removed_when_empty() {
    let rc = core_with("publish");
    let a = assemble(
        &rc,
        "plain",
        "<p>a</p><site-slot name=\"aside\" class=\"x\" id=\"s\"><b>fallback</b></site-slot><p>b</p>",
    )
    .expect("assembles");
    assert_eq!(main_of(&a.html), "<p>a</p><p>b</p>");
}

/// Decision D: the standard slots wrap the part, and a provided inner slot
/// with items replaces its placeholder; one the module doesn't provide,
/// a standard name or a nameless placeholder is removed.
#[test]
fn a5_slots_placed_around_and_inside_the_part() {
    let items: BTreeMap<String, Vec<String>> = [
        ("header", "<li>h</li>"),
        ("after-entry", "<li>a</li>"),
        ("footer", "<li>f</li>"),
        ("aside", "<li>s</li>"),
        ("other", "<li>o</li>"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), vec![v.to_owned()]))
    .collect();
    let part = "<p>1</p><site-slot name=\"aside\"></site-slot><site-slot name=\"other\"></site-slot>\
                <site-slot name=\"footer\"></site-slot><site-slot></site-slot>\
                <site-slot-x name=\"aside\"></site-slot-x><site-slot name=\"a&amp;b\"></site-slot>";
    let b = body(part, &items, &["aside".to_owned(), "a&b".to_owned()]);
    assert_eq!(
        b.header,
        "<header data-slot=\"header\"><ul><li>h</li></ul></header>"
    );
    assert_eq!(
        b.main,
        "<p>1</p><div data-slot=\"aside\"><ul><li>s</li></ul></div>\
         <site-slot-x name=\"aside\"></site-slot-x>\
         <div data-slot=\"after-entry\"><ul><li>a</li></ul></div>"
    );
    assert_eq!(
        b.footer,
        "<footer data-slot=\"footer\"><ul><li>f</li></ul></footer>"
    );
    let empty = body("<p>1</p>", &BTreeMap::new(), &[]);
    assert_eq!(
        empty,
        Body {
            main: "<p>1</p>".into(),
            ..Body::default()
        }
    );
}

/// A module whose entries contribute a feed link to the head, a header
/// link, and a footer link that needs JavaScript.
const FEED: &str = "[module]\nid = \"t.feed\"\nversion = \"1.0.0\"\nhost-api = \"^0.1\"\n\
    format = \"feed/1\"\n[renderer]\nwasm = \"renderer.wasm\"\n\
    sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\
    [[contributions]]\nname = \"alt\"\nslot = \"head-links\"\nitem = \"head-link\"\n\
    rel = \"alternate\"\nmime = \"application/atom+xml\"\nhref = \"{instance}/feed.xml\"\n\
    label = \"{title}\"\n\
    [[contributions]]\nname = \"nav\"\nslot = \"header\"\nitem = \"link\"\nhref = \"{instance}\"\n\
    label = \"Feed: {title}\"\n\
    [[contributions]]\nname = \"live\"\nslot = \"footer\"\nitem = \"link\"\nhref = \"{instance}\"\n\
    label = \"Live\"\nrequires-js = true\n";

fn core_with_feed() -> RenderCore {
    let lock = format!(
        "{}[[module]]\nid = \"t.feed\"\nversion = \"1.0.0\"\nsha256 = \"{}\"\nsource = \"package\"\n",
        lock(),
        "0".repeat(64)
    );
    let snap = json!({
        "version": 1, "profile": "publish", "lock": lock,
        "config": "url = \"https://example.org/\"\ntitle = \"Margins\"\nlang = \"en\"\n\
                   citation-style = \"chicago\"\n",
        "manifests": [
            {"id": "t.page", "version": "1.0.0", "source": JS_ROOT},
            {"id": "t.plain", "version": "1.0.0", "source": PLAIN_ROOT},
            {"id": "t.feed", "version": "1.0.0", "source": FEED},
        ],
        "files": [],
        "entries": [
            {"path": "_source/blog/js.md", "source": entry("js", "t.page@1")},
            {"path": "_source/blog/plain.md", "source": entry("plain", "t.plain@1")},
            {"path": "_source/feed.md", "source": "+++\nid = \"feed\"\nmodule = \"t.feed@1\"\n+++\n\
                ::: title\nNews & \"notes\"\n:::\n::: body\nB\n:::\n"},
        ],
    });
    let mut rc = RenderCore::new();
    let loaded = rc.load(&serde_json::to_vec(&snap).unwrap_or_default());
    assert!(loaded.is_ok(), "{loaded:?}");
    rc
}

/// A5 end to end: contributions reach the head and the header with their
/// placeholders expanded page-relative and escaped; one that needs
/// JavaScript is left off a page without it, with a warning, and shown on
/// a page with it.
#[test]
fn a5_contributions_assembled_into_head_and_slots() {
    let rc = core_with_feed();
    let a = assemble(&rc, "plain", "<p>x</p>").expect("plain page");
    assert!(
        a.html.contains(
            "\n  <link rel=\"alternate\" href=\"../../feed/feed.xml\" type=\"application/atom+xml\" \
             title=\"News &amp; &quot;notes&quot;\">\n"
        ),
        "{}",
        a.html
    );
    assert!(
        a.html.contains(
            "\n<header data-slot=\"header\"><ul><li><a href=\"../../feed/\">Feed: News &amp; \
             &quot;notes&quot;</a></li></ul></header>\n<main>"
        ),
        "{}",
        a.html
    );
    assert!(!a.html.contains("Live"), "{}", a.html);
    let codes: Vec<&str> = a.warnings.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, [W_SLOT_NEEDS_JS]);
    let js = assemble(&rc, "js", "<p>x</p>").expect("js page");
    assert!(
        js.html.contains(
            "</main>\n<footer data-slot=\"footer\"><ul><li data-requires-js=\"\">\
             <a href=\"../../feed/\">Live</a></li></ul></footer>\n"
        ),
        "{}",
        js.html
    );
    assert!(js.warnings.is_empty(), "{:?}", js.warnings);
}

fn anchored(profile: &str) -> RenderCore {
    let e = |front: &str, body: &str| {
        format!("+++\n{front}+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n")
    };
    let snap = json!({
        "version": 1, "profile": profile, "config": null, "lock": null, "manifests": [],
        "files": [],
        "entries": [
            {"path": "_source/blog/a.md", "source": e("id = \"a\"\n",
                "[]{anchor-start=x}One <span id=\"dup\" name=\"n\" class=\"k\">raw</span> \
                 *two*.[]{anchor-end=x}\n\n[]{anchor-block=y}## Three")},
            {"path": "_source/index.md", "source": e("id = \"home\"\n", "[]{anchor-block=h}Home.")},
            {"path": "_source/blog/none.md", "source": e("id = \"none\"\n", "No anchors.")},
            {"path": "_source/blog/d.md", "source": e("id = \"d\"\ndraft = true\n",
                "[]{anchor-block=q}Secret.")},
            // Raw HTML deeper than the sanitizer takes: its copy fails.
            {"path": "_source/blog/bad.md", "source": e("id = \"bad\"\n", &format!(
                "[]{{anchor-start=q}}<div>{}x{}</div>[]{{anchor-end=q}}",
                "<span>".repeat(200),
                "</span>".repeat(200)
            ))},
        ],
    });
    let mut rc = RenderCore::new();
    let loaded = rc.load(&serde_json::to_vec(&snap).unwrap_or_default());
    assert!(loaded.is_ok(), "{loaded:?}");
    rc
}

/// Phase 12 decision J as amended by the security review (spec §7.2,
/// TR5; 04 M9): `build.fragments` gives one entry's `fragments.json` per
/// call; an entry without anchors has none, and a draft isn't in a publish
/// snapshot; an entry's errors name it. Publish profile only.
#[test]
fn j_fragments_made_one_entry_per_call() {
    let rc = anchored("publish");
    for id in ["a", "home"] {
        let f = rc.fragments(id).expect("made");
        assert!(f.is_some(), "{id}");
        assert_eq!(f, rc.fragments_json(id).expect("made"), "{id}");
    }
    assert_eq!(rc.fragments("none").expect("none"), None);
    for id in ["d", "gone"] {
        let e = rc.fragments(id).expect_err(id);
        assert_eq!(e.first().map(|d| d.code.as_str()), Some(E_SNAPSHOT), "{id}");
    }
    let e = rc.fragments("bad").expect_err("errors");
    assert!(
        e.iter()
            .all(|d| d.entry.as_ref().map(ToString::to_string).as_deref() == Some("bad")),
        "{e:?}"
    );
    let e = anchored("editor").fragments("a").expect_err("editor");
    assert_eq!(e.first().map(|d| d.code.as_str()), Some(E_ASSEMBLY_PROFILE));
}

/// Phase 12 decision J, 04 T8.7: a copy's raw HTML keeps its other
/// attributes but loses `id` and `name`, which could repeat the
/// embedding page's; every copy meets the policy.
#[test]
fn t8_7_copies_drop_raw_ids_and_names() {
    let rc = anchored("publish");
    let json: serde_json::Value =
        serde_json::from_str(&rc.fragments_json("a").expect("made").unwrap_or_default())
            .expect("JSON");
    let html = json["x"]["html"].as_str().unwrap_or_default();
    assert!(html.contains("<span class=\"k\">raw</span>"), "{html}");
    assert!(!html.contains("id=") && !html.contains("name="), "{html}");
    let profile = Profile::Module {
        custom_elements: &[],
    };
    for (_, v) in json.as_object().into_iter().flatten() {
        let copy = v["html"].as_str().unwrap_or_default();
        assert!(sanitize::assert_policy(copy, &profile).is_ok(), "{copy}");
    }
}

/// 04 M7, `.claude/rules/page-runtime.md` (phase 12 security review):
/// scripts and library files load only from `shared/`, and KaTeX's CSS only
/// from the pinned version's folder, so a host mistake can't make another
/// file run as a script.
#[test]
fn m7_scripts_and_katex_only_from_their_folders() {
    let rc = core_with("publish");
    let annotated = output("<p class=\"ann-entry\">x</p>");
    for (key, path, out) in [
        ("rt:ann-focus", "media/x.js", &annotated),
        ("rt:ann-focus", "sharedx/x.js", &annotated),
        (
            "katex:css",
            "shared/katex/0.17.0/katex.min.css",
            &output("<span class=\"math\">x</span>"),
        ),
    ] {
        let mut t = table(&ALL);
        t.retain(|r| r.key != key);
        t.push(Resource {
            key: key.into(),
            path: path.into(),
        });
        let e = rc.assemble_page("plain", out, &t).expect_err(path);
        assert_eq!(
            e.first().map(|d| d.code.as_str()),
            Some(E_ASSEMBLY_RESOURCE),
            "{path}"
        );
        assert!(e.iter().any(|d| d.message.contains("outside")), "{e:?}");
    }
    let media = [Resource {
        key: "media:_source/a.png".into(),
        path: "media/a.png".into(),
    }];
    assert!(
        rc.assemble_page("plain", &output("<p>x</p>"), &media)
            .is_ok()
    );
}

/// Requirement M7, decision D (phase 12 security review): on a page that
/// needs JavaScript, a part whose only root is an inner slot placeholder is
/// wrapped, not marked, so the placeholder keeps its normalized form and
/// step 2 still fills it.
#[test]
fn m7_lone_slot_root_wrapped_and_still_filled() {
    let part = sanitize::sanitize_page_part(
        "<site-slot name=\"aside\">x</site-slot>",
        &[],
        true,
        &|_| None,
        &sanitize::PartView::Publish,
    )
    .expect("sanitized")
    .html;
    assert_eq!(
        part,
        "<div data-requires-js=\"\"><site-slot name=\"aside\"></site-slot></div>"
    );
    let items: BTreeMap<String, Vec<String>> =
        [("aside".to_owned(), vec!["<li>s</li>".to_owned()])].into();
    let b = body(&part, &items, &["aside".to_owned()]);
    assert_eq!(
        b.main,
        "<div data-requires-js=\"\"><div data-slot=\"aside\"><ul><li>s</li></ul></div></div>"
    );
}

/// 04 T4.5 (phase 12 security review): a copy's raw HTML loses the runtime
/// vocabulary render-core's own copy markup never writes, so a copy can't
/// carry a live `div.tx` (one level only, no cycles), annotation focus or
/// the noscript hook; the fragment profile's own `math`, `tx-ref`,
/// `data-tx-entry` and `data-tx-anchor` stay.
#[test]
fn t4_5_copies_drop_runtime_vocabulary() {
    let raw = "<div class=\"tx note\" data-tx-src=\"../x/\" data-tx-hash=\"h\" \
               data-tx-anchor=\"k\" data-ann-entry data-requires-js data-field=\"f\">\
               <span class=\"ann-mark math\">m</span><span class=\"ann-x\">n</span>\
               <p class=\"tx-ref\" data-tx-entry=\"e\" data-tx-anchor=\"a\"></p></div>";
    let copy = sanitize::sanitize_copy(raw).expect("sanitized");
    assert_eq!(
        copy,
        "<div class=\"note\" data-tx-anchor=\"k\"><span class=\"math\">m</span>\
         <span>n</span><p class=\"tx-ref\" data-tx-entry=\"e\" data-tx-anchor=\"a\"></p></div>"
    );
}

/// A site with a blog listing page, two published posts and a draft.
fn listing() -> RenderCore {
    let post = |id: &str, extra: &str, parts: &str| {
        format!(
            "+++\nid = \"{id}\"\nmodule = \"t.plain@1\"\n{extra}+++\n::: title\nPost *{id}*\n:::\n\
             {parts}::: body\nB\n:::\n"
        )
    };
    let snap = json!({
        "version": 1, "profile": "publish", "lock": lock(),
        "config": "url = \"https://example.org/\"\ntitle = \"Margins\"\nlang = \"en\"\n\
                   citation-style = \"chicago\"\n",
        "manifests": [
            {"id": "t.page", "version": "1.0.0", "source": JS_ROOT},
            {"id": "t.plain", "version": "1.0.0", "source": PLAIN_ROOT},
        ],
        "entries": [
            {"path": "_source/blog.md", "source": entry("blog", "t.plain@1")},
            {"path": "_source/blog/one.md", "source": post(
                "one", "date = 2026-12-01\ntags = [\"a\", \"b\"]\n", "::: subtitle\nFirst\n:::\n")},
            {"path": "_source/blog/two.md", "source": post("two", "date = 2026-12-03\n", "")},
            {"path": "_source/blog/three.md", "source": post(
                "three", "date = 2026-12-05\ndraft = true\n", "")},
            {"path": "_source/index.md", "source": entry("home", "t.plain@1")},
        ],
    });
    let mut rc = RenderCore::new();
    let loaded = rc.load(&serde_json::to_vec(&snap).unwrap_or_default());
    assert!(loaded.is_ok(), "{loaded:?}");
    rc
}

fn indexed(rc: &RenderCore, id: &str, q: Query) -> serde_json::Value {
    let mut out = output("<p>List</p>");
    if let Some(p) = &mut out.page {
        p.search_index = Some(q);
    }
    let a = rc.assemble_page(id, &out, &table(&ALL)).expect("assembles");
    serde_json::from_str(a.index.as_deref().unwrap_or("null")).expect("JSON")
}

/// A3, 01 §3.1, D9: `index.json` runs the page's query on the publish
/// snapshot: in the query's order (a missing date last), drafts absent,
/// URLs relative to the page (the listing itself is `./`), `subtitle` and
/// `date` null when absent.
#[test]
fn a3_index_leaves_drafts_out() {
    let rc = listing();
    let q = Query {
        path_prefix: Some("blog".into()),
        order_by: vec!["-date".into()],
        ..Query::default()
    };
    assert_eq!(
        indexed(&rc, "blog", q.clone()),
        json!([
            {"id": "two", "url": "two/", "title": "Post two", "subtitle": null,
             "date": "2026-12-03", "tags": []},
            {"id": "one", "url": "one/", "title": "Post one", "subtitle": "First",
             "date": "2026-12-01", "tags": ["a", "b"]},
            {"id": "blog", "url": "./", "title": "T", "subtitle": null, "date": null,
             "tags": []},
        ])
    );
    // From the root page, and in path order without `order_by`.
    let all = indexed(
        &rc,
        "home",
        Query {
            path_prefix: Some("blog/".into()),
            ..Query::default()
        },
    );
    let urls: Vec<&str> = all
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i["url"].as_str())
        .collect();
    assert_eq!(urls, ["blog/", "blog/one/", "blog/two/"]);
    // The query's limit applies.
    let one = indexed(
        &rc,
        "blog",
        Query {
            limit: Some(1),
            ..q
        },
    );
    assert_eq!(one.as_array().map(Vec::len), Some(1));
}

/// 04 M9, 01 §4.3: an `index.json` over 16 MiB fails the page with
/// `E-BUDGET` as it is written. Each `"` of a title takes two bytes in
/// JSON, so nine titles under the source cap are enough.
#[test]
fn m9_index_over_16_mib_fails_the_page() {
    let title = "\"".repeat(1_000_000);
    let mut entries: Vec<serde_json::Value> = (0..9)
        .map(|i| {
            json!({
                "path": format!("_source/blog/p{i}.md"),
                "source": format!(
                    "+++\nid = \"p{i}\"\nmodule = \"t.plain@1\"\n+++\n::: title\n{title}\n:::\n\
                     ::: body\nB\n:::\n"
                ),
            })
        })
        .collect();
    entries.push(json!({"path": "_source/blog.md", "source": entry("blog", "t.plain@1")}));
    let snap = json!({
        "version": 1, "profile": "publish", "lock": lock(),
        "config": "url = \"https://example.org/\"\ntitle = \"Margins\"\nlang = \"en\"\n\
                   citation-style = \"chicago\"\n",
        "manifests": [
            {"id": "t.page", "version": "1.0.0", "source": JS_ROOT},
            {"id": "t.plain", "version": "1.0.0", "source": PLAIN_ROOT},
        ],
        "entries": entries,
    });
    let mut rc = RenderCore::new();
    let loaded = rc.load(&serde_json::to_vec(&snap).unwrap_or_default());
    assert!(loaded.is_ok(), "{loaded:?}");
    let mut out = output("<p>List</p>");
    if let Some(p) = &mut out.page {
        p.search_index = Some(Query {
            path_prefix: Some("blog/".into()),
            ..Query::default()
        });
    }
    match rc.assemble_page("blog", &out, &table(&ALL)) {
        Ok(a) => panic!(
            "assembled an index of {} bytes",
            a.index.map_or(0, |i| i.len())
        ),
        Err(ds) => assert!(
            ds.iter()
                .any(|d| d.code == E_BUDGET && d.message.contains("index.json")),
            "{ds:?}"
        ),
    }
}

/// A3: a page without `search-index` has no `index.json`.
#[test]
fn a3_no_index_without_a_query() {
    let rc = listing();
    let a = rc
        .assemble_page("blog", &output("<p>List</p>"), &table(&ALL))
        .expect("assembles");
    assert_eq!(a.index, None);
}

/// TR5, fail closed (phase 13): `build.fragments` fails for a published
/// entry with anchor tokens whose analysis has errors, also when the
/// errors leave it without a single anchor (a repeated or misplaced
/// anchor, or one in code, where L2 still lexes it), rather than leave
/// its page without `fragments.json`. An entry without an anchor token has
/// none; its errors are its render's.
#[test]
fn tr5_fragments_fail_for_an_anchored_entry_with_errors() {
    let e = |id: &str, body: &str| {
        json!({
            "path": format!("_source/blog/{id}.md"),
            "source": format!("+++\nid = \"{id}\"\n+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n"),
        })
    };
    let snap = json!({
        "version": 1, "profile": "publish", "config": null, "lock": null, "manifests": [],
        "files": [],
        "entries": [
            e("dup", "[]{anchor-block=x}One.\n\n[]{anchor-block=x}Two."),
            e("misplaced", "Some []{anchor-block=x}text."),
            e("mixed", "[]{anchor-block=x}One.\n\n[]{ann-start=a}Two."),
            e("code", "Write `[]{anchor-block=x}` to mark a block."),
            e("unanchored", "[]{ann-start=a}Two."),
            e("plain", "No anchors."),
        ],
    });
    let mut rc = RenderCore::new();
    let loaded = rc.load(&serde_json::to_vec(&snap).unwrap_or_default());
    assert!(loaded.is_ok(), "{loaded:?}");
    for (id, code) in [
        ("dup", crate::annotate::E_DUP_ID),
        ("misplaced", crate::annotate::E_ANCHOR_BLOCK),
        ("mixed", crate::annotate::E_UNMATCHED_START),
        ("code", crate::annotate::E_ANCHOR_BLOCK),
    ] {
        let errs = rc.fragments(id).expect_err(id);
        assert!(errs.iter().any(|d| d.code == code), "{id}: {errs:?}");
        assert!(
            errs.iter()
                .all(|d| d.entry.as_ref().map(ToString::to_string).as_deref() == Some(id)),
            "{errs:?}"
        );
    }
    for id in ["unanchored", "plain"] {
        assert_eq!(rc.fragments(id), Ok(None), "{id}");
    }
}

// --- Phase 15: the preview output profile (01 §7.5; DEC-10, DEC-14 D6;
// DEC-25 as amended by phase 15 decision C).

/// The capability prefix the preview tests use.
const PREFIX: &str = "/p/cap-TEST_1/";

/// A medium's sha256 in the preview tests.
fn fig_sha() -> String {
    "ab".repeat(32)
}

/// The lock row hash of `t.plain` in the preview tests.
fn plain_sha() -> String {
    "cd".repeat(32)
}

/// A snapshot in `profile` with a draft entry (`draft`), media with and
/// without a sha256, a module asset and, for `preview`, the prefix.
fn preview_snapshot(profile: &str, prefix: Option<&str>) -> serde_json::Value {
    let lock = format!(
        "version = 1\n[[module]]\nid = \"t.plain\"\nversion = \"1.0.0\"\nsha256 = \"{}\"\n\
         source = \"package\"\n",
        plain_sha()
    );
    let draft = "+++\nid = \"draft\"\nmodule = \"t.plain@1\"\ndraft = true\n+++\n::: title\nT\n:::\n\
                 ::: body\nB\n:::\n";
    let mut snap = json!({
        "version": 1, "profile": profile, "lock": lock,
        "config": "url = \"https://example.org/\"\ntitle = \"Margins\"\nlang = \"en\"\n\
                   citation-style = \"chicago\"\n",
        "manifests": [{"id": "t.plain", "version": "1.0.0", "source": PLAIN_ROOT,
                       "assets": [{"path": "icons/x.png", "bytes": 9, "mime": "image/png",
                                   "width": 16, "height": 16}]}],
        "files": [
            {"path": "_source/blog/fig.png", "bytes": 12, "mime": "image/png",
             "width": 800, "height": 600, "sha256": fig_sha()},
            {"path": "_source/blog/old.png", "bytes": 12, "mime": "image/png"},
        ],
        "entries": [
            {"path": "_source/blog/draft.md", "source": draft},
            {"path": "_source/blog/plain.md", "source": entry("plain", "t.plain@1")},
        ],
    });
    if let (Some(p), Some(o)) = (prefix, snap.as_object_mut()) {
        o.insert("prefix".into(), json!(p));
    }
    snap
}

fn load_preview(profile: &str, prefix: Option<&str>) -> Result<RenderCore, Vec<Diagnostic>> {
    let mut rc = RenderCore::new();
    rc.load(&serde_json::to_vec(&preview_snapshot(profile, prefix)).unwrap_or_default())?;
    Ok(rc)
}

fn preview_core() -> RenderCore {
    load_preview("preview", Some(PREFIX)).expect("a preview snapshot loads")
}

/// The preview's shared-file table: paths under the prefix (phase 15).
fn preview_table() -> Vec<Resource> {
    [
        ("rt:ann-focus", "rt/ann-focus.h1.js"),
        ("rt:tx-refresh", "rt/tx-refresh.h1.js"),
        ("katex:css", "katex/0.18.10/katex.h1.css"),
        ("lib:t.plain/lib/gallery.js", "m/x/lib/gallery.js"),
        ("lib:t.plain/lib/gallery.css", "m/x/lib/gallery.css"),
        ("lib:t.plain/lib/print.css", "m/x/lib/print.css"),
    ]
    .iter()
    .map(|(k, p)| Resource {
        key: (*k).to_owned(),
        path: (*p).to_owned(),
    })
    .collect()
}

fn code(e: &[Diagnostic]) -> Option<&str> {
    e.first().map(|d| d.code.as_str())
}

/// DEC-25 as amended (phase 15 decision C): a preview snapshot assembles,
/// drafts included; an editor one still doesn't, and a publish one has no
/// draft to assemble.
#[test]
fn dec10_preview_assembles_drafts() {
    let rc = preview_core();
    let page = rc
        .assemble_page("draft", &output("<p>x</p>"), &preview_table())
        .expect("the draft assembles in the preview");
    assert_eq!(page.path, "blog/draft/");
    assert!(rc.instance("draft").is_ok(), "the draft's instance");
    let ed = load_preview("editor", None).expect("editor");
    let e = ed
        .assemble_page("plain", &output("<p>x</p>"), &[])
        .expect_err("editor profile");
    assert_eq!(code(&e), Some(E_ASSEMBLY_PROFILE));
    assert_eq!(
        code(&ed.instance("plain").expect_err("editor")),
        Some(E_ASSEMBLY_PROFILE)
    );
    let publish = load_preview("publish", None).expect("publish");
    let e = publish
        .assemble_page("draft", &output("<p>x</p>"), &[])
        .expect_err("no draft in publish");
    assert_eq!(code(&e), Some(E_SNAPSHOT));
}

/// 04 M12(a), DEC-14 D9 (phase 15): the build's entries, the copy plan and
/// `fragments.json` stay publish-only.
#[test]
fn dec10_preview_keeps_build_outputs_publish_only() {
    let rc = preview_core();
    assert_eq!(
        code(&rc.entries().expect_err("entries")),
        Some(E_ASSEMBLY_PROFILE)
    );
    assert_eq!(
        code(&rc.copy_plan("plain").expect_err("copy plan")),
        Some(E_ASSEMBLY_PROFILE)
    );
    assert_eq!(
        code(&rc.fragments("plain").expect_err("fragments")),
        Some(E_ASSEMBLY_PROFILE)
    );
}

/// Phase 15: the prefix is required in a preview snapshot, refused in any
/// other, and limited to a rooted path of safe segments ending in `/`.
#[test]
fn dec10_preview_prefix_is_checked() {
    for (profile, prefix) in [
        ("preview", None),
        ("editor", Some(PREFIX)),
        ("publish", Some(PREFIX)),
        ("preview", Some("p/x/")),
        ("preview", Some("/p/x")),
        ("preview", Some("/p//x/")),
        ("preview", Some("/p/../x/")),
        ("preview", Some("/p/x\"y/")),
        ("preview", Some("/p/x y/")),
        ("preview", Some("https://example.org/p/x/")),
    ] {
        let e = load_preview(profile, prefix).expect_err("refused");
        assert_eq!(code(&e), Some(E_SNAPSHOT), "{profile} {prefix:?}");
    }
    let long = format!("/p/{}/", "a".repeat(300));
    assert!(load_preview("preview", Some(&long)).is_err());
}

/// 01 §7.4, §7.5 (phase 15): the preview page's base sits right after
/// `charset`, under the prefix's site folder, and there is no meta CSP
/// (the frame's response CSP governs, 04 M4); the site's page keeps its
/// CSP and has no base.
#[test]
fn dec10_preview_page_base_replaces_the_meta_csp() {
    let rc = preview_core();
    let page = rc
        .assemble_page("plain", &output("<p>x</p>"), &preview_table())
        .expect("assembled");
    let charset = page.html.find("<meta charset=\"utf-8\">").expect("charset");
    let base = page
        .html
        .find("<base href=\"/p/cap-TEST_1/s/blog/plain/\">")
        .expect("base");
    assert!(charset < base);
    assert!(!page.html.contains("Content-Security-Policy"));
    let publish = load_preview("publish", None).expect("publish");
    let site = publish
        .assemble_page("plain", &output("<p>x</p>"), &[])
        .expect("assembled");
    assert!(site.html.contains("Content-Security-Policy"));
    assert!(!site.html.contains("<base"));
}

/// DEC-14 D6, 01 §7.5 (phase 15): a medium with a sha256 and a locked
/// module's asset load through capability URLs, relative to the base and
/// climbing back to the prefix; pictures keep the site's sizes; anything
/// else (another page, a medium without a sha256) is left alone.
#[test]
fn dec10_preview_media_load_through_capability_urls() {
    let rc = preview_core();
    let main = "<p><img src=\"fig.png\" alt=\"f\"><img src=\"../../shared/m/t.plain/1.0.0/icons/x.png\" \
                alt=\"i\"><img src=\"old.png\" alt=\"o\"><a href=\"../draft/\">d</a>\
                <a href=\"fig.png\">full size</a></p>";
    let page = rc
        .assemble_page("plain", &output(main), &preview_table())
        .expect("assembled");
    let fig = format!("../../../media/{}", fig_sha());
    let icon = format!("../../../m/{}/icons/x.png", plain_sha());
    let got = main_of(&page.html);
    assert!(
        got.contains(&format!(
            "<img src=\"{fig}\" alt=\"f\" width=\"800\" height=\"600\">"
        )),
        "{got}"
    );
    assert!(
        got.contains(&format!(
            "<img src=\"{icon}\" alt=\"i\" loading=\"lazy\" width=\"16\" height=\"16\">"
        )),
        "{got}"
    );
    assert!(
        got.contains("<img src=\"old.png\" alt=\"o\" loading=\"lazy\">"),
        "{got}"
    );
    assert!(got.contains("<a href=\"../draft/\">d</a>"), "{got}");
    assert!(
        got.contains(&format!("<a href=\"{fig}\">full size</a>")),
        "{got}"
    );
    // The site's page keeps its page-relative URLs.
    let publish = load_preview("publish", None).expect("publish");
    let site = publish
        .assemble_page("plain", &output(main), &[])
        .expect("assembled");
    assert!(main_of(&site.html).contains("<img src=\"fig.png\""));
}

/// 01 §7.5 (phase 15): the preview's shared files are given under the
/// prefix and climb to it; `tx-refresh.js` is never added (the copies are
/// fresh already); a library file outside `m/` is refused.
#[test]
fn dec10_preview_resources_and_no_tx_refresh() {
    let rc = preview_core();
    let mut out = output(
        "<div class=\"tx\" data-tx-src=\"../a/fragments.json\"><p>c</p></div>\
         <p class=\"math\">x</p>",
    );
    if let Some(p) = out.page.as_mut() {
        p.libraries = vec!["gallery".to_owned()];
    }
    let page = rc
        .assemble_page("plain", &out, &preview_table())
        .expect("assembled");
    assert!(!page.html.contains("tx-refresh"), "{}", page.html);
    assert!(
        page.html
            .contains("<link rel=\"stylesheet\" href=\"../../../m/x/lib/gallery.css\">"),
        "{}",
        page.html
    );
    assert!(
        page.html
            .contains("href=\"../../../katex/0.18.10/katex.h1.css\""),
        "{}",
        page.html
    );
    assert!(
        page.html
            .contains("<script type=\"module\" src=\"../../../m/x/lib/gallery.js\"></script>"),
        "{}",
        page.html
    );
    let mut bad = preview_table();
    if let Some(r) = bad
        .iter_mut()
        .find(|r| r.key == "lib:t.plain/lib/gallery.js")
    {
        r.path = "shared/lib/gallery.js".to_owned();
    }
    let e = rc
        .assemble_page("plain", &out, &bad)
        .expect_err("outside m/");
    assert_eq!(code(&e), Some(E_ASSEMBLY_RESOURCE));
}

/// 01 §7.4, §7.5 (phase 15): `data-field` stays in the preview for
/// click-to-edit, and the site's page carries none.
#[test]
fn dec10_data_field_only_in_the_preview() {
    let main = "<h1 data-field=\"title\">T</h1><div data-field=\"body\"><p>B</p></div>";
    let page = preview_core()
        .assemble_page("plain", &output(main), &preview_table())
        .expect("assembled");
    assert!(main_of(&page.html).contains("<h1 data-field=\"title\">T</h1>"));
    let site = load_preview("publish", None)
        .expect("publish")
        .assemble_page("plain", &output(main), &[])
        .expect("assembled");
    assert_eq!(main_of(&site.html), "<h1>T</h1><div><p>B</p></div>");
}
