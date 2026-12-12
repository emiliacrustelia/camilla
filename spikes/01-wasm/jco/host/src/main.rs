//! S05 wasmtime runner (01 §3.6 item 4c). Throwaway spike code.
//!
//! Usage: s05-host <probe.wasm> <corpus-list.txt> <out-dir> <mode>
//!   mode = canon   : cranelift_nan_canonicalization(true) + relaxed_simd_deterministic(true)
//!          default : both off (wasmtime defaults)
//!          nan-only: NaN canonicalization on, relaxed SIMD not deterministic
//!          rsd-only: relaxed SIMD deterministic, NaN canonicalization off
//!
//! For every corpus file (one path per line) it instantiates the component
//! in a fresh Store, calls render-pulldown and render-comrak, and writes the
//! raw UTF-8 output bytes to <out-dir>/<index>.<fn>.html. Hashing happens in
//! scripts/compare.mjs so all engines are hashed by the same code.
//! The float probe goes to <out-dir>/float-probe.json.
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use wasmtime::component::{Component, Linker};
use wasmtime::{Config, Engine, Result, Store};

wasmtime::component::bindgen!({
    path: "../wit",
    world: "probe",
});

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        eprintln!(
            "usage: s05-host <probe.wasm> <corpus-list.txt> <out-dir> <canon|default|nan-only|rsd-only>"
        );
        std::process::exit(2);
    }
    let (wasm, list, out_dir, mode) = (
        &args[1],
        &args[2],
        PathBuf::from(&args[3]),
        args[4].as_str(),
    );
    let (nan, rsd) = match mode {
        "canon" => (true, true),
        "default" => (false, false),
        "nan-only" => (true, false),
        "rsd-only" => (false, true),
        other => {
            eprintln!("unknown mode {other}");
            std::process::exit(2);
        }
    };

    let mut config = Config::new();
    config.cranelift_nan_canonicalization(nan);
    config.relaxed_simd_deterministic(rsd);
    config.wasm_relaxed_simd(true);
    let engine = Engine::new(&config)?;
    let component = Component::from_file(&engine, wasm)?;
    let linker: Linker<()> = Linker::new(&engine); // no imports at all

    std::fs::create_dir_all(&out_dir)?;
    let files: Vec<String> = std::fs::read_to_string(list)?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect();

    let started = Instant::now();
    for (i, path) in files.iter().enumerate() {
        let src = std::fs::read_to_string(path)?;
        for (name, which) in [("pulldown", 0u8), ("comrak", 1u8)] {
            let mut store = Store::new(&engine, ());
            let probe = Probe::instantiate(&mut store, &component, &linker)?;
            let html = if which == 0 {
                probe.call_render_pulldown(&mut store, &src)?
            } else {
                probe.call_render_comrak(&mut store, &src)?
            };
            std::fs::write(out_dir.join(format!("{i:03}.{name}.html")), html.as_bytes())?;
        }
    }
    let elapsed = started.elapsed();

    let mut store = Store::new(&engine, ());
    let probe = Probe::instantiate(&mut store, &component, &linker)?;
    let names = probe.call_float_probe_names(&mut store)?;
    let mut json = String::from("{\n");
    for seed in [0u32, 7] {
        let vals = probe.call_float_probe(&mut store, seed)?;
        assert_eq!(
            names.len(),
            vals.len(),
            "probe names and values must line up"
        );
        let _ = writeln!(json, "  \"seed{seed}\": [");
        for (j, (n, v)) in names.iter().zip(&vals).enumerate() {
            let comma = if j + 1 == vals.len() { "" } else { "," };
            let _ = writeln!(json, "    [\"{n}\", \"{v:016x}\"]{comma}");
        }
        let comma = if seed == 0 { "," } else { "" };
        let _ = writeln!(json, "  ]{comma}");
    }
    json.push_str("}\n");
    std::fs::write(out_dir.join("float-probe.json"), json)?;
    eprintln!(
        "wasmtime 51.0.1 mode={mode} (nan_canon={nan}, relaxed_simd_deterministic={rsd}): {} files x 2 parsers in {:.1} ms",
        files.len(),
        elapsed.as_secs_f64() * 1000.0
    );
    Ok(())
}
