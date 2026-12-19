//! Browser glue from real components (01 §1.3, §3.5, §3.6; DEC-10,
//! DEC-14 D1; spike S05; phase 15 decisions B and D).
//!
//! Needs `target/render-core.wasm` (`cargo xtask build-wasm`) and the test
//! modules (`cargo xtask test-modules --build-only`). A missing file fails
//! the test with that command; tests never skip (phase 07 decision G).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::PathBuf;
use std::time::Instant;

use module_host::cache::sha256_hex;
use module_host::transpile::{GLUE_NAME, Glue, TranspileError, module_import, transpile};
use wasmparser::{Parser, Payload};

/// The test modules the bundle tests use, plus the parent chain's child.
const TEST_MODULES: [&str; 3] = ["t.echo", "t.child", "t.page"];

/// `target/test-modules/<id>/renderer.wasm`, or a failure that says how
/// to build it (decision G).
fn test_module(id: &str) -> Vec<u8> {
    let path: PathBuf = common::target()
        .join("test-modules")
        .join(id)
        .join("renderer.wasm");
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{} is missing ({e}): run `cargo xtask test-modules --build-only` first \
             (phase 07 decision G: these tests never skip)",
            path.display()
        )
    })
}

/// Every test module the build wrote (the bad ones included: their
/// imports are install's concern, and all of them are `site:module`).
fn all_test_modules() -> Vec<(String, Vec<u8>)> {
    let dir = common::target().join("test-modules");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path().join("renderer.wasm");
        if path.is_file() {
            let id = path
                .parent()
                .and_then(|p| p.file_name())
                .unwrap()
                .to_string_lossy()
                .into_owned();
            out.push((id, std::fs::read(&path).unwrap()));
        }
    }
    out.sort();
    assert!(out.len() >= TEST_MODULES.len(), "{out:?}");
    out
}

/// Every core module the component embeds, at any depth, found with
/// wasmparser independently of the transpiler (S05).
fn embedded_modules(component: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    for payload in Parser::new(0).parse_all(component) {
        if let Payload::ModuleSection {
            unchecked_range, ..
        } = payload.unwrap()
        {
            let r = usize::try_from(unchecked_range.start).unwrap()
                ..usize::try_from(unchecked_range.end).unwrap();
            out.push(&component[r]);
        }
    }
    out
}

/// The S05 properties of one component's glue.
fn check_glue(what: &str, component: &[u8], glue: &Glue) {
    assert_eq!(glue.component_sha256, sha256_hex(component), "{what}");
    assert_eq!(glue.js.name, format!("{GLUE_NAME}.js"), "{what}");
    let js = std::str::from_utf8(&glue.js.bytes).unwrap();
    // Sync instantiation: the worker passes compiled modules and imports.
    assert!(
        js.contains("export function instantiate(getCoreModule, imports"),
        "{what}"
    );
    assert!(js.contains("new WebAssembly.Instance("), "{what}");
    // No import statement, no dynamic import, no import.meta (S05).
    assert_eq!(module_import(js), None, "{what}");
    // Checked independently too: no line starts with the keyword.
    let keyword = js.lines().find(|l| {
        l.trim_start()
            .strip_prefix("import")
            .is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    });
    assert_eq!(keyword, None, "{what}");
    // No WASI shim, no Node fallbacks, no inlined wasm.
    for absent in [
        "preview2-shim",
        "node:",
        "base64Compile",
        "sourceMappingURL",
    ] {
        assert!(!js.contains(absent), "{what}: {absent}");
    }
    let embedded = embedded_modules(component);
    assert!(!glue.core.is_empty(), "{what}");
    for (name, file) in &glue.core {
        assert_eq!(&file.name, name);
        assert!(name.starts_with("component.core") && name.ends_with(".wasm"));
        assert_eq!(file.sha256, sha256_hex(&file.bytes), "{what} {name}");
        assert!(
            embedded.iter().any(|m| *m == &file.bytes[..]),
            "{what}: {name} isn't a module the component embeds verbatim"
        );
        // Every core file is named in the glue, for getCoreModule.
        assert!(js.contains(&format!("'{name}'")), "{what}: {name}");
        assert!(file.bytes.starts_with(b"\0asm\x01\0\0\0"), "{what} {name}");
    }
    assert_eq!(glue.js.sha256, sha256_hex(&glue.js.bytes), "{what}");
    assert_eq!(glue.files().count(), 1 + glue.core.len());
}

/// render-core.wasm transpiles to sync glue that imports nothing, with
/// its core module verbatim (01 §1.3, §3.5; DEC-10; S05).
#[test]
fn dec10_render_core_transpiles_to_sync_glue() {
    let wasm = common::render_core_wasm();
    let glue = transpile(&wasm).unwrap();
    check_glue("render-core", &wasm, &glue);
    // render-core imports nothing, so its glue reads no import (01 §3.5).
    let js = std::str::from_utf8(&glue.js.bytes).unwrap();
    assert!(
        !js.contains("imports['"),
        "render-core's glue reads an import"
    );
    assert!(js.contains("site:module/snapshot@0.1.0"));
    // Phase 15 CONFLICTs A and C: strings keep a leading U+FEFF, and
    // invalid UTF-8 throws, as in wasmtime.
    assert!(js.contains("new TextDecoder(\"utf-8\", { ignoreBOM: true, fatal: true })"));
    assert_eq!(js.matches("new TextDecoder(").count(), 1);
    assert!(glue.file("component.js").is_some());
    assert!(glue.file("component.core.wasm").is_some());
    assert!(glue.file("module.toml").is_none());
}

/// Every test module transpiles, with the same S05 properties; a module's
/// glue reads its `site:module` imports from the object the worker passes
/// (01 §3.5 "glue wires imports directly to render-core exports").
#[test]
fn s05_test_modules_transpile_to_sync_glue() {
    for id in TEST_MODULES {
        let wasm = test_module(id);
        let glue = transpile(&wasm).unwrap_or_else(|e| panic!("{id}: {e}"));
        check_glue(id, &wasm, &glue);
        let js = std::str::from_utf8(&glue.js.bytes).unwrap();
        assert!(js.contains("site:module/renderer@0.1.0"), "{id}");
    }
    let echo = transpile(&test_module("t.echo")).unwrap();
    let js = std::str::from_utf8(&echo.js.bytes).unwrap();
    // Keyed without the version: the worker's import object uses
    // `site:module/<interface>` (jco 2.11.0).
    assert!(js.contains("imports['site:module/site']"), "t.echo");
    assert!(js.contains("imports['site:module/diagnostics']"), "t.echo");
    for (id, wasm) in all_test_modules() {
        let glue = transpile(&wasm).unwrap_or_else(|e| panic!("{id}: {e}"));
        check_glue(&id, &wasm, &glue);
    }
}

/// The names one glue declares in `instantiate`'s own scope, with whether
/// each binds an import. jco 2.11.0 writes one declaration a line (`let a,
/// b;`, `const { a, b: c } = imports['…'];`, `function f (…)`), indented
/// like the runner's first line (0 or 2 spaces, depending on the
/// component). A reading for tests, not a JavaScript parser.
fn top_scope_names(js: &str) -> Vec<(String, bool)> {
    let head = "let $gen = (function* _initGenerator () {";
    let base = js
        .lines()
        .find(|l| l.trim_start() == head)
        .map(|l| &l[..l.len() - head.len()])
        .expect("the glue has the runner, renamed");
    let mut out = Vec::new();
    for line in js.lines() {
        let Some(decl) = line.strip_prefix(base).filter(|d| !d.starts_with(' ')) else {
            continue;
        };
        let Some(rest) = ["let ", "const ", "var ", "function ", "class "]
            .iter()
            .find_map(|k| decl.strip_prefix(k))
        else {
            continue;
        };
        if let Some(inner) = rest.strip_prefix("{ ") {
            let (names, from) = inner.split_once(" } = ").unwrap();
            for name in names.split(", ") {
                let local = name.rsplit(": ").next().unwrap();
                out.push((local.to_owned(), from.starts_with("imports[")));
            }
        } else {
            let end = rest
                .find(|c: char| {
                    !(c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == ',' || c == ' ')
                })
                .unwrap_or(rest.len());
            for name in rest[..end].split(',') {
                let name = name.split_whitespace().next().unwrap_or("");
                if !name.is_empty() {
                    out.push((name.to_owned(), false));
                }
            }
        }
    }
    out
}

/// No glue declares a name twice in `instantiate`'s scope, or it wouldn't
/// parse: jco 2.11.0's runner declared `resolve`, which `t.page` imports
/// from `assets` (01 §4.1), so the preview couldn't load it (phase 15,
/// `preview-e2e`).
#[test]
fn s05_glue_declares_each_name_once() {
    let mut glues = vec![(
        "render-core".to_owned(),
        transpile(&common::render_core_wasm()).unwrap(),
    )];
    for (id, wasm) in all_test_modules() {
        glues.push((id, transpile(&wasm).unwrap()));
    }
    let mut imported_resolve = false;
    for (id, glue) in &glues {
        let js = std::str::from_utf8(&glue.js.bytes).unwrap();
        let names = top_scope_names(js);
        assert!(names.len() > 10, "{id}: {} names", names.len());
        let mut seen = std::collections::BTreeSet::new();
        for (name, _) in &names {
            assert!(seen.insert(name), "{id}: {name} is declared twice");
        }
        imported_resolve |= names.iter().any(|(n, import)| n == "resolve" && *import);
        assert!(js.contains("let $promise, $resolve, $reject;\n"), "{id}");
    }
    assert!(imported_resolve, "no test module imports assets.resolve");
}

/// The parameters of the glue's `instantiate`, which share its scope:
/// `getCoreModule, imports, instantiateCore = (module, importObject) => …`
/// in jco 2.11.0 (security review: jco doesn't reserve `getCoreModule`).
fn instantiate_parameters(js: &str) -> Vec<String> {
    let line = js
        .lines()
        .find_map(|l| l.strip_prefix("export function instantiate("))
        .expect("the glue exports instantiate");
    let (mut depth, mut start, mut out) = (0_i32, 0, Vec::new());
    for (i, c) in line.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            ',' | ')' if depth == 0 => {
                let name = line[start..i].split('=').next().unwrap_or("").trim();
                out.push(name.to_owned());
                start = i + 1;
                if c == ')' {
                    break;
                }
            }
            _ => {}
        }
    }
    assert_eq!(out.len(), 3, "{line}");
    out
}

/// The functions a module may import: those of the interfaces the
/// `content-module` world imports in `wit/site-module.wit`, camel-cased as
/// jco names them (`plain-text` is `plainText`), each with its interface.
fn wit_import_functions() -> Vec<(String, String)> {
    let wit = std::fs::read_to_string(common::root().join("wit/site-module.wit")).unwrap();
    let world = wit.split("world content-module {").nth(1).unwrap();
    let world = &world[..world.find('}').unwrap()];
    let mut out = Vec::new();
    for iface in world
        .split(';')
        .filter_map(|s| s.trim().strip_prefix("import "))
    {
        let body = wit.split(&format!("\ninterface {iface} ")).nth(1).unwrap();
        let body = &body[..body.find("\n}").unwrap_or_else(|| body.find('}').unwrap())];
        for part in body.split([';', '{', '\n']) {
            if let Some((name, _)) = part.trim().split_once(": func") {
                let mut camel = String::new();
                let mut up = false;
                for c in name.chars() {
                    if c == '-' {
                        up = true;
                    } else {
                        camel.push(if up { c.to_ascii_uppercase() } else { c });
                        up = false;
                    }
                }
                out.push((iface.to_owned(), camel));
            }
        }
    }
    out
}

/// No function a module may import is named like something jco declares
/// itself in `instantiate`'s scope, in any glue here, so a WIT change that
/// adds one must check its glue still parses (01 §4.1; phase 15). `parent`
/// mirrors the module's own `renderer` exports; jco names the two apart,
/// as `t.child` shows (it imports `parent.render` and its glue declares
/// each name once, `s05_glue_declares_each_name_once`).
#[test]
fn s05_wit_import_names_are_not_glue_names() {
    let functions = wit_import_functions();
    for (iface, f) in [
        ("assets", "resolve"),
        ("content", "plainText"),
        ("diagnostics", "report"),
        ("transclusion", "embed"),
        ("parent", "render"),
    ] {
        assert!(
            functions.contains(&(iface.to_owned(), f.to_owned())),
            "{iface}.{f}: {functions:?}"
        );
    }
    let mut own = std::collections::BTreeSet::new();
    let mut imported = std::collections::BTreeSet::new();
    let mut wasms = vec![common::render_core_wasm()];
    wasms.extend(all_test_modules().into_iter().map(|(_, w)| w));
    for wasm in wasms {
        let glue = transpile(&wasm).unwrap();
        let js = std::str::from_utf8(&glue.js.bytes).unwrap();
        for (name, import) in top_scope_names(js) {
            if import {
                imported.insert(name);
            } else {
                own.insert(name);
            }
        }
        own.extend(instantiate_parameters(js));
    }
    assert!(own.contains("getCoreModule"), "{own:?}");
    assert!(
        imported.contains("render") && imported.contains("resolve"),
        "{imported:?}"
    );
    for (iface, f) in &functions {
        if iface == "parent" {
            continue;
        }
        assert!(
            !own.contains(f),
            "the WIT import {iface}.{f} is also a name jco's glue declares"
        );
    }
}

/// The same bytes give the same glue, byte for byte (01 §3.6): the cache
/// key is the component's hash, so the output may depend on nothing else.
#[test]
fn s05_transpile_is_deterministic() {
    let wasm = common::render_core_wasm();
    assert_eq!(transpile(&wasm).unwrap(), transpile(&wasm).unwrap());
    for id in TEST_MODULES {
        let wasm = test_module(id);
        let (a, b) = (transpile(&wasm).unwrap(), transpile(&wasm).unwrap());
        assert_eq!(a, b, "{id}");
        assert_eq!(a.js.bytes, b.js.bytes, "{id}");
    }
}

/// `(component (import "<name>" (instance)))` in the binary format: the
/// component header, a type section with one empty instance type, and an
/// import section with `name` of that type. Names stay under 128 bytes, so
/// every length is one LEB128 byte. Written out instead of parsing WAT, so
/// the tests need no text-format crate (04 M21).
fn component_importing(name: &str) -> Vec<u8> {
    let name = name.as_bytes();
    let n = u8::try_from(name.len()).unwrap();
    assert!(n < 0x80);
    let mut out = vec![0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00]; // \0asm, component
    out.extend([0x07, 0x03, 0x01, 0x42, 0x00]); // type section: (instance)
    out.extend([0x0a, n + 5, 0x01, 0x00, n]); // import section, one plain name
    out.extend(name);
    out.extend([0x05, 0x00]); // (instance (type 0))
    out
}

/// `(module (func (export "f")))`: a core module, not a component.
const CORE_MODULE: [u8; 31] = [
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // \0asm, version 1
    0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // type: (func)
    0x03, 0x02, 0x01, 0x00, // func 0 of type 0
    0x07, 0x05, 0x01, 0x01, 0x66, 0x00, 0x00, // export "f" func 0
    0x0a, 0x04, 0x01, 0x02, 0x00, 0x0b, // code: empty body
];

/// The helper writes what the text format means (checked once against
/// `wat` 1.264.0 when this replaced it).
#[test]
fn component_importing_matches_the_text_format() {
    let mut want = vec![
        0, 97, 115, 109, 13, 0, 1, 0, 7, 3, 1, 66, 0, 10, 15, 1, 0, 10,
    ];
    want.extend(b"env:host/x");
    want.extend([5, 0]);
    assert_eq!(component_importing("env:host/x"), want);
}

/// A component importing WASI is refused before the transpiler runs: no
/// WASI is ever provided (01 §4.2, rules "no WASI is ever linked").
#[test]
fn m4_wasi_import_is_refused() {
    let wasm = component_importing("wasi:cli/environment@0.2.0");
    let e = transpile(&wasm).unwrap_err();
    let TranspileError::Import(name, why) = &e else {
        panic!("{e:?}");
    };
    assert_eq!(name, "wasi:cli/environment@0.2.0");
    assert!(why.contains("WASI"), "{why}");
    assert!(e.to_string().contains("wasi:cli/environment@0.2.0"), "{e}");

    let other = component_importing("env:host/x");
    assert!(matches!(
        transpile(&other).unwrap_err(),
        TranspileError::Import(..)
    ));
    // An import of site:module passes the check (install checks which).
    let ok = component_importing("site:module/content@0.1.0");
    assert!(!matches!(
        transpile(&ok),
        Err(TranspileError::Import(..) | TranspileError::NotAComponent(_))
    ));
}

/// A core module, render-core's core module on its own, and garbage are
/// refused with an error, never a panic.
#[test]
fn m4_non_component_inputs_are_refused() {
    for (what, bytes) in [
        ("a core module", CORE_MODULE.to_vec()),
        ("garbage", b"\0asm garbage".to_vec()),
        (
            "render-core's own core module",
            embedded_modules(&common::render_core_wasm())[0].to_vec(),
        ),
    ] {
        match transpile(&bytes) {
            Err(TranspileError::NotAComponent(_)) => {}
            other => panic!("{what}: {other:?}"),
        }
    }
    // A component with a broken body: the header and section ids parse,
    // the transpiler refuses.
    let mut cut = common::render_core_wasm();
    cut.truncate(cut.len() / 2);
    assert!(transpile(&cut).is_err());
}

/// Transpile times, release build (phase 15 decision D: "measure"):
/// `cargo test --release -p module-host --test transpile -- --ignored --nocapture`.
#[test]
#[ignore = "timing; run in a release build"]
fn timing_transpile() {
    let rc = common::render_core_wasm();
    let echo = test_module("t.echo");
    let page = test_module("t.page");
    for (what, wasm) in [
        ("render-core.wasm", &rc),
        ("t.echo", &echo),
        ("t.page", &page),
    ] {
        let mut times = Vec::new();
        for _ in 0..5 {
            let t = Instant::now();
            let glue = transpile(wasm).unwrap();
            times.push(t.elapsed());
            std::hint::black_box(glue);
        }
        times.sort();
        let glue = transpile(wasm).unwrap();
        println!(
            "{what}: {} bytes -> glue {} bytes + core {} bytes; best {:?}, median {:?}, worst {:?}",
            wasm.len(),
            glue.js.bytes.len(),
            glue.core.values().map(|f| f.bytes.len()).sum::<usize>(),
            times[0],
            times[2],
            times[4]
        );
    }
}
