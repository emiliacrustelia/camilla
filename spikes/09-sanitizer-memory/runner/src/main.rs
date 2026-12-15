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
