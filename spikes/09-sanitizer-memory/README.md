# Phase 09: the sanitizer's memory in wasm32 (04 M9, decision D)

Measurement code for phase 09 decision D: "the node cap is set by measuring render-core.wasm at 256 MiB, starting from 500,000". This folder sits outside the root Cargo workspace (`exclude = ["spikes"]`) and has its own lockfile. It adds no crates: wasmtime `=48.0.11` is the version `module-host` pins, and render-core comes by path.

| Folder | What it is |
|---|---|
| `probe/` | A `cdylib` for `wasm32-unknown-unknown` that calls `render_core::sanitize::sanitize` on bytes the runner writes into its memory. It imports nothing. It is built with the same profile as `render-core.wasm` (`opt-level = "s"`, LTO, one codegen unit, `panic = "abort"`). |
| `runner/` | Runs the probe in wasmtime with a 256 MiB `StoreLimits` memory limit and `trap_on_grow_failure`, as `module-host` runs render-core (01 §4.3). One fresh instance per case. It prints the memory size after the call: wasm memory never shrinks, so that is the call's peak. |
| `results.md` | The last run's table. |

## Reproduce

```bash
cargo +1.100.1 build --release --offline -p sanitize-memory-probe --target wasm32-unknown-unknown
```

```bash
cargo +1.100.1 build --release --offline -p sanitize-memory-runner
```

```bash
./target/release/sanitize-memory-runner target/wasm32-unknown-unknown/release/sanitize_memory_probe.wasm
```

Rust 1.100.1, wasmtime 48.0.11 (Cranelift), macOS 26 on an Apple M2 Max, 2026-12-15. The probe is 636 KiB.

## Results

"Memory after" includes the probe's own copy of the input. Caps: 16 MiB of input and of output, 500,000 nodes (each attribute counts as one), depth 128, 1,000 attributes per tag.

| Case | Input (MiB) | Memory after (MiB) | Time (ms) | Result |
|---|---|---|---|---|
| text, 16 MiB | 16.00 | 81.8 | 240 | ok |
| entities, 16 MiB | 16.00 | 69.8 | 2675 | ok |
| one 16 MiB attribute value | 16.00 | 97.9 | 229 | ok |
| `<b>x</b>` at the node cap | 1.91 | 83.8 | 318 | ok |
| `<b c></b>` at the node cap | 2.15 | 44.0 | 306 | ok |
| annotated spans at the node cap | 4.67 | 98.8 | 403 | ok |
| `<div>` nested 128, 16 MiB text | 16.00 | 81.9 | 238 | ok |
| excerpt: `<b>x</b>` at the node cap | 1.91 | 83.8 | 315 | ok |
| `<p>` to 16 MiB | 16.00 | 17.4 | 24 | E-BUDGET |
| one tag, 2M distinct attributes | 16.11 | 17.4 | 1 | E-BUDGET |
| tags with 8 attributes, 16 MiB | 16.00 | 17.4 | 4 | E-BUDGET |
| formatting reconstruction | 8.00 | 89.9 | 347 | E-BUDGET |
| quotes in text, 16 MiB (not escaped in text) | 16.00 | 81.8 | 257 | ok |
| no-break spaces, 16 MiB (3x when escaped) | 16.00 | 49.7 | 63 | E-BUDGET |
| quotes in one attribute, 16 MiB (6x) | 16.00 | 65.8 | 69 | E-BUDGET |
| svg: quotes in text, 16 MiB | 16.00 | 97.8 | 335 | ok |
| svg: `<g/>` at the node cap | 1.91 | 114.4 | 206 | ok |
| svg: `<g/>` to 16 MiB | 16.00 | 17.4 | 24 | E-BUDGET |
| svg: 16 MiB of text | 16.00 | 97.8 | 376 | ok |

## Findings

- **The node cap stays at 500,000.** The highest peak is 114.4 MiB (an SVG file at the node cap), under half of the 256 MiB limit. The rest of render-core's state during page assembly fits in the remaining space.
- **Attributes count as nodes, and a pre-scan counts them first.** html5ever checks each new attribute against the tag's earlier ones, and it holds all of them before the tree sees the tag. Before the pre-scan, one tag with 2 million attributes took quadratic time. Now the scan refuses it in 1 ms.
- **Output is capped too.** Escaping can make output up to six times as long as its input (`"` becomes `&quot;` in an attribute), and the fixpoint pass reads the output back. Before the output cap, one 16 MiB attribute of quotes trapped at 320 MiB. Now every pass's output fits the same 16 MiB cap, so `assert_policy` can always read what `sanitize` returns.
- **Past the node cap, the sink still gives html5ever a distinct element for each element it creates.** An earlier version shared one placeholder, and html5ever panicked when its stack of open elements emptied. The "formatting reconstruction" case covers this.
- **The slowest case is 16 MiB of `&amp;`, at 2.7 s.** That is html5ever's named-entity lookup. It is under render-core's own deadline (`MAX_DEADLINE_MS`, 10 s), and a slower machine past that deadline gets `E-BUDGET-DEADLINE`, not a hang.
