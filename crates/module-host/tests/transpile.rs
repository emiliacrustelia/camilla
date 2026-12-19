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
