//! Runs the probe on the sanitizer's worst cases in wasmtime with a 256 MiB
//! memory limit, as render-core.wasm runs (01 §4.3), and prints the memory
//! each call leaves the module with: wasm memory never shrinks, so that is
//! the call's peak.
//!
//! `cargo run --release -p sanitize-memory-runner -- <probe.wasm>`

use std::time::Instant;
use std::{env, fs};

use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder};

const MIB: f64 = 1024.0 * 1024.0;
const MAX_INPUT: usize = 16 * 1024 * 1024;
const MAX_NODES: usize = 500_000;

fn fill(unit: &str, bytes: usize) -> String {
    unit.repeat(bytes / unit.len())
}

fn svg(body: &str) -> String {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{body}</svg>")
}

fn cases() -> Vec<(&'static str, u32, String)> {
    let distinct: String = (0..2_000_000).map(|i| format!(" a{i}")).collect();
    let formatting: String = (0..100).map(|i| format!("<b c={i}>")).collect();
    vec![
        ("text, 16 MiB", 0, fill("a", MAX_INPUT)),
        ("entities, 16 MiB", 0, fill("&amp;", MAX_INPUT)),
        ("one 16 MiB attribute value", 0, format!("<img alt=\"{}\">", fill("a", MAX_INPUT - 16))),
        ("<b>x</b> at the node cap", 0, "<b>x</b>".repeat(MAX_NODES / 2)),
        ("<b c></b> at the node cap", 0, "<b c></b>".repeat(MAX_NODES / 2)),
        (
            "annotated spans at the node cap",
            0,
            "<span class=\"ann-seg\" data-ann=\"a b\">word</span> ".repeat(MAX_NODES / 5),
        ),
        ("<div> nested 128, 16 MiB text", 0, format!("{}{}", "<div>".repeat(128), fill("a", MAX_INPUT - 2048))),
        ("excerpt: <b>x</b> at the node cap", 1, "<b>x</b>".repeat(MAX_NODES / 2)),
        ("<p> to 16 MiB", 0, fill("<p>", MAX_INPUT)),
        ("one tag, 2M distinct attributes", 0, format!("<b{distinct}>")),
        ("tags with 8 attributes, 16 MiB", 0, fill("<b a=1 b=2 c=3 d=4 e=5 f=6 g=7 h=8>", MAX_INPUT)),
        ("formatting reconstruction", 0, format!("<p>{formatting}{}", fill("</p>x", MAX_INPUT / 2))),
        ("quotes in text, 16 MiB (6x when escaped)", 0, fill("\"", MAX_INPUT)),
        ("no-break spaces, 16 MiB (3x)", 0, fill("\u{a0}", MAX_INPUT)),
        ("quotes in one attribute, 16 MiB (6x)", 0, format!("<img alt='{}'>", fill("\"", MAX_INPUT - 16))),
        ("svg: quotes in text, 16 MiB (6x)", 2, svg(&fill("\"", MAX_INPUT - 64))),
        ("assert_policy: entities, 16 MiB", 4, fill("&amp;", MAX_INPUT)),
        ("assert_policy: <b>x</b> at the node cap", 4, "<b>x</b>".repeat(MAX_NODES / 2)),
        (
            "<style> quote hides one tag of 237,500 attributes",
            0,
            format!("<style><x a=\"</style><b{}>", (0..237_500).map(|i| format!(" a{i}")).collect::<String>()),
        ),
        (
            "formatting elements: 126 nested <b> of 1,000 attributes, then 360 more",
            0,
            {
                let attrs = |rev: bool| {
                    let mut v: Vec<String> = (0..998).map(|i| format!(" a{i}=1")).collect();
                    if rev {
                        v.reverse();
                    }
                    v.concat()
                };
                let nested: String = (0..126).map(|k| format!("<b n={k}{}>", attrs(false))).collect();
                let flat: String = (0..360).map(|k| format!("<b n={}{}></b>", k % 126, attrs(true))).collect();
                format!("<p>{nested}{flat}")
            },
        ),
        (
            "formatting elements, as above, with 27-byte names sharing 24",
            0,
            {
                let attrs = |rev: bool| {
                    let mut v: Vec<String> = (0..998).map(|i| format!(" {}{i:03}=1", "x".repeat(24))).collect();
                    if rev {
                        v.reverse();
                    }
                    v.concat()
                };
                let nested: String = (0..126).map(|k| format!("<b n={k}{}>", attrs(false))).collect();
                let flat: String = (0..360).map(|k| format!("<b n={}{}></b>", k % 126, attrs(true))).collect();
                format!("<p>{nested}{flat}")
            },
        ),
        (
            "svg: one tag of 999 attributes, 16,003-byte names sharing 16,000",
            2,
            svg(&format!("<g{}/>", (0..999).map(|i| format!(" {}{i:03}=\"\"", "a".repeat(16_000))).collect::<String>())),
        ),
        (
            "svg: 256 namespaces (128 on the root, 127 declaring elements)",
            2,
            format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\"{}>{}</svg>",
                (0..128).map(|i| format!(" xmlns:p{i}=\"u{i}\"")).collect::<String>(),
                "<g xmlns:z=\"u\"/>".repeat(127)
            ),
        ),
        (
            "svg: namespace flood (998 on the root, 70,000 declaring elements)",
            2,
            format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\"{}>{}</svg>",
                (0..998).map(|i| format!(" xmlns:p{i}=\"u{i}\"")).collect::<String>(),
                "<g xmlns:z=\"u\"/>".repeat(70_000)
            ),
        ),
        ("svg: <?a?> x 2,000,000", 2, svg(&"<?a?>".repeat(2_000_000))),
        (
            "svg: a comment quote hides one tag of 65,534 attributes",
            2,
            svg(&format!("<!-- <x a=' --><g{}/>", (0..65_534).map(|i| format!(" a{i}=\"\"")).collect::<String>())),
        ),
        ("svg: <g/> at the node cap", 2, svg(&"<g/>".repeat(MAX_NODES - 2))),
        ("svg: <g/> to 16 MiB", 2, svg(&fill("<g/>", MAX_INPUT - 64))),
        ("svg: 16 MiB of text", 2, svg(&fill("a", MAX_INPUT - 64))),
    ]
}

struct Host {
    limits: StoreLimits,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = env::args().nth(1).ok_or("usage: runner <probe.wasm>")?;
    let wasm = fs::read(path)?;
    let mut config = Config::new();
    config.cranelift_nan_canonicalization(true);
    let engine = Engine::new(&config)?;
    let module = Module::new(&engine, &wasm)?;
    println!("| Case | Input (MiB) | Memory after (MiB) | Time (ms) | Result |");
    println!("|---|---|---|---|---|");
    for (name, kind, input) in cases() {
        let limits = StoreLimitsBuilder::new()
            .memory_size(256 * 1024 * 1024)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(&engine, Host { limits });
        store.limiter(|h| &mut h.limits);
        let instance = Instance::new(&mut store, &module, &[])?;
        let memory = instance.get_memory(&mut store, "memory").ok_or("no memory")?;
        let alloc = instance.get_typed_func::<u32, u32>(&mut store, "alloc")?;
        let run = instance.get_typed_func::<(u32, u32, u32), u32>(&mut store, "run")?;
        let len = u32::try_from(input.len())?;
        let ptr = alloc.call(&mut store, len)?;
        memory.write(&mut store, ptr as usize, input.as_bytes())?;
        let start = Instant::now();
        let called = run.call(&mut store, (kind, ptr, len));
        let ms = start.elapsed().as_millis();
        let result = match called {
            Ok(0) => "ok".to_owned(),
            Ok(1) => "E-BUDGET".to_owned(),
            Ok(2) => "E-POLICY".to_owned(),
            Ok(3) => "E-SVG".to_owned(),
            Ok(n) => format!("error {n}"),
            Err(e) => format!("trap: {}", e.root_cause()),
        };
        let size = memory.data_size(&store) as f64 / MIB;
        println!(
            "| {name} | {:.2} | {size:.1} | {ms} | {result} |",
            input.len() as f64 / MIB
        );
    }
    Ok(())
}
