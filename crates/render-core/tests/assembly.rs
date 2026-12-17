#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Page assembly goldens (01 §3.2; A5, AN20, requirement M7, P5; 04 M7;
//! phase 12 task 10).
//!
//! Each `tests/golden/assembly/NAME.in.json` is a module's output for one
//! entry of the publish site in `tests/host/_snapshots/
//! assembly-site-publish.json`, the site the host fixtures assemble too:
//! `{"about", "id", "output": {"page": {"main", "head", "libraries"} |
//! null, "aux-files": [[name, text]]}}`. Its goldens are the document
//! (`NAME.out.html`) and the rest of the result (`NAME.out.json`: the page
//! folder, the check plan, the shared files used and the warnings).
//! `UPDATE_GOLDEN=1` rewrites them; review the diff.
//!
//! The site: `t.contrib` contributes a feed link to `head-links` and links
//! to `header` and `footer`, one of which needs JavaScript; the config
//! hides one item and moves another to the footer; `t.page` needs
//! JavaScript, has a library with a custom element and waives one check
//! and exempts a selector from another; `t.plain` needs nothing.

use std::path::{Path, PathBuf};

use render_core::RenderCore;
use render_core::assemble::{Assembled, Resource, csp};
use render_core::{HeadMeta, Output, Page};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/assembly")
}

/// The shared files the host would give (decision B), as in the host
/// fixtures.
const SHARED: [(&str, &str); 9] = [
    ("rt:ann-focus", "shared/rt/ann-focus.1a2b3c.js"),
    ("rt:cite-popup", "shared/rt/cite-popup.4d5e6f.js"),
    ("rt:tx-refresh", "shared/rt/tx-refresh.7a8b9c.js"),
    ("rt:list-search", "shared/rt/list-search.0d1e2f.js"),
    ("katex:css", "shared/katex/0.18.10/katex.min.css"),
    (
        "lib:t.page/lib/widget.js",
        "shared/lib/t.page/widget.3c4d5e.js",
    ),
    (
        "lib:t.page/lib/widget.css",
        "shared/lib/t.page/widget.6f7a8b.css",
    ),
    ("media:_source/media/cover.png", "media/cover.9c0d1e.png"),
    (
        "media:_source/blog/cover.png",
        "blog/margins/cover.2b3c4d.png",
    ),
];

fn core() -> RenderCore {
    let snap = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/host/_snapshots/assembly-site-publish.json");
    let mut rc = RenderCore::new();
    let loaded = rc.load(&std::fs::read(snap).unwrap());
    assert!(loaded.is_ok(), "{loaded:?}");
    rc
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_owned)
}

fn output(v: &Value) -> Output {
    let page = v.get("page").filter(|p| !p.is_null()).map(|p| {
        let h = &p["head"];
        Page {
            main: text(p, "main").unwrap_or_default(),
            head: HeadMeta {
                title: text(h, "title").unwrap_or_default(),
                description: text(h, "description"),
                image: text(h, "image"),
                image_alt: text(h, "image-alt"),
                published: text(h, "published"),
                modified: text(h, "modified"),
            },
            libraries: p["libraries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str().map(str::to_owned))
                .collect(),
            search_index: None,
        }
    });
    let aux_files = v["aux-files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|pair| {
            let name = pair[0].as_str().unwrap().to_owned();
            (name, pair[1].as_str().unwrap().as_bytes().to_vec())
        })
        .collect();
    Output { page, aux_files }
}

/// Every case, by name, assembled.
fn assembled() -> Vec<(String, Assembled)> {
    let rc = core();
    let shared: Vec<Resource> = SHARED
        .iter()
        .map(|(key, path)| Resource {
            key: (*key).to_owned(),
            path: (*path).to_owned(),
        })
        .collect();
    let mut cases: Vec<PathBuf> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(".in.json"))
        .collect();
    cases.sort();
    assert!(cases.len() >= 3, "the golden cases are missing");
    cases
        .iter()
        .map(|case| {
            let name = case
                .file_name()
                .unwrap()
                .to_string_lossy()
                .replace(".in.json", "");
            let input: Value = serde_json::from_slice(&std::fs::read(case).unwrap()).unwrap();
            let id = input["id"].as_str().unwrap();
            let out = rc
                .assemble_page(id, &output(&input["output"]), &shared)
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            (name, out)
        })
        .collect()
}

fn rest_json(a: &Assembled) -> String {
    let plan: Value = serde_json::from_str(&a.plan).unwrap();
    let warnings: Vec<Value> = a
        .warnings
        .iter()
        .map(|d| json!({ "code": d.code, "message": d.message, "field": d.field }))
        .collect();
    let v = json!({
        "path": a.path,
        "plan": plan,
        "resources": a.resources,
        "warnings": warnings,
    });
    format!("{}\n", serde_json::to_string_pretty(&v).unwrap())
}

/// A5, AN20, M7, P5: the goldens match.
#[test]
fn a5_assembly_goldens() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut failures = Vec::new();
    for (name, a) in assembled() {
        for (ext, got) in [("html", a.html.clone()), ("json", rest_json(&a))] {
            let path = dir().join(format!("{name}.out.{ext}"));
            if update {
                std::fs::write(&path, &got).unwrap();
                continue;
            }
            match std::fs::read_to_string(&path) {
                Ok(want) if want == got => {}
                Ok(_) => failures.push(format!("{name}.out.{ext} differs")),
                Err(e) => failures.push(format!("{name}.out.{ext}: {e}")),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{failures:#?}\n(UPDATE_GOLDEN=1 rewrites them; review the diff)"
    );
}

/// Standard base64 (RFC 4648 §4), written out here so the test doesn't
/// lean on render-core's own encoder.
fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(A[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The text between `start` and the next `end` after it.
fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = s.find(start)? + start.len();
    let len = s.get(from..)?.find(end)?;
    s.get(from..from + len)
}

/// 04 M7 (T8.2): every page carries the same meta CSP, and its style hash
/// is the hash of the noscript style that pages needing JavaScript carry.
#[test]
fn m7_csp_identical_on_every_page_and_hash_matches() {
    let pages = assembled();
    let csps: Vec<&str> = pages
        .iter()
        .map(|(name, a)| {
            between(
                &a.html,
                "<meta http-equiv=\"Content-Security-Policy\" content=\"",
                "\"",
            )
            .unwrap_or_else(|| panic!("{name}: no meta CSP"))
        })
        .collect();
    let want = csp::csp().replace('\'', "&#x27;");
    for ((name, _), got) in pages.iter().zip(&csps) {
        assert_eq!(*got, want, "{name}");
    }
    let mut styled = 0;
    for (name, a) in &pages {
        let Some(style) = between(&a.html, "<noscript><style>", "</style></noscript>") else {
            continue;
        };
        styled += 1;
        let hash = format!("'sha256-{}'", base64(&Sha256::digest(style.as_bytes())));
        assert!(
            csp::csp().contains(&format!("style-src-elem 'self' {hash};")),
            "{name}: {hash} isn't the CSP's style hash"
        );
    }
    assert!(styled > 0, "no page carries the noscript style");
}

/// Requirement M7, spec §3.9: the noscript style and notice appear on
/// pages whose module needs JavaScript and on no other page.
#[test]
fn m7_noscript_only_on_requiring_pages() {
    let (mut with, mut without) = (0, 0);
    for (name, a) in assembled() {
        let plan: Value = serde_json::from_str(&a.plan).unwrap();
        let needs = plan["requires_js"].as_bool().unwrap();
        let head = a.html.contains(csp::NOSCRIPT_HEAD);
        let notice = a.html.contains(csp::NOSCRIPT_NOTICE);
        assert_eq!(
            a.html.matches("<noscript>").count(),
            if needs { 2 } else { 0 },
            "{name}"
        );
        assert_eq!((head, notice), (needs, needs), "{name}");
        assert_eq!(a.html.contains("data-requires-js"), needs, "{name}");
        if needs {
            with += 1;
        } else {
            without += 1;
        }
    }
    assert!(with > 0 && without > 0, "the cases need both kinds of page");
}
