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

Rust 1.100.1, wasmtime 48.0.11 (Cranelift), macOS 26 on an Apple M2 Max, 2026-12-15. The probe is 642 KiB.

## Results

"Memory after" includes the probe's own copy of the input. Caps: 16 MiB of input and of output, 500,000 nodes (each attribute counts as one), depth 128, 1,000 attributes per tag, 256 `xmlns` in an SVG file. Rows starting `assert_policy:` run `assert_policy` instead of `sanitize`. The rows after them are the security review's inputs (2026-12-15).

| Case | Input (MiB) | Memory after (MiB) | Time (ms) | Result |
|---|---|---|---|---|
| text, 16 MiB | 16.00 | 65.8 | 109 | ok |
| entities, 16 MiB | 16.00 | 53.8 | 1292 | ok |
| one 16 MiB attribute value | 16.00 | 81.8 | 448 | ok |
| `<b>x</b>` at the node cap | 1.91 | 83.8 | 186 | ok |
| `<b c></b>` at the node cap | 2.15 | 44.0 | 361 | ok |
| annotated spans at the node cap | 4.67 | 86.6 | 282 | ok |
| `<div>` nested 128, 16 MiB text | 16.00 | 81.9 | 202 | ok |
| excerpt: `<b>x</b>` at the node cap | 1.91 | 83.8 | 186 | ok |
| `<p>` to 16 MiB | 16.00 | 17.4 | 23 | E-BUDGET |
| one tag, 2M distinct attributes | 16.11 | 17.4 | 1 | E-BUDGET |
| tags with 8 attributes, 16 MiB | 16.00 | 17.4 | 40 | E-BUDGET |
| formatting reconstruction | 8.00 | 89.9 | 449 | E-BUDGET |
| quotes in text, 16 MiB (6x when escaped) | 16.00 | 65.8 | 114 | ok |
| no-break spaces, 16 MiB (3x) | 16.00 | 49.7 | 47 | E-BUDGET |
| quotes in one attribute, 16 MiB (6x) | 16.00 | 65.8 | 386 | E-BUDGET |
| svg: quotes in text, 16 MiB (6x) | 16.00 | 81.8 | 155 | ok |
| assert_policy: entities, 16 MiB | 16.00 | 49.7 | 2526 | ok |
| assert_policy: `<b>x</b>` at the node cap | 1.91 | 83.8 | 367 | ok |
| `<style>` quote hides one tag of 237,500 attributes | 1.71 | 3.1 | 0 | E-BUDGET |
| formatting elements: 126 nested `<b>` of 1,000 attributes, then 360 more | 3.19 | 28.2 | 3088 | ok |
| svg: 256 namespaces (128 on the root, 127 declaring elements) | 0.00 | 1.5 | 0 | ok |
| svg: namespace flood (998 on the root, 70,000 declaring elements) | 1.09 | 2.4 | 23 | E-BUDGET |
| svg: `<?a?>` x 2,000,000 | 9.54 | 31.9 | 43 | E-BUDGET |
| svg: a comment quote hides one tag of 65,534 attributes | 0.61 | 1.9 | 0 | E-BUDGET |
| svg: `<g/>` at the node cap | 1.91 | 114.4 | 300 | ok |
| svg: `<g/>` to 16 MiB | 16.00 | 17.4 | 34 | E-BUDGET |
| svg: 16 MiB of text | 16.00 | 81.8 | 175 | ok |

## Findings

- **The node cap stays at 500,000.** The highest peak is 114.4 MiB (an SVG file at the node cap), under half of the 256 MiB limit. The rest of render-core's state during page assembly fits in the remaining space.
- **Attributes count as nodes, and a pre-scan counts them first.** html5ever checks each new attribute against the tag's earlier ones, and it holds all of them before the tree sees the tag. Before the pre-scan, one tag with 2 million attributes took quadratic time. Now the scan refuses it in 1 ms.
- **Output is capped too.** Escaping can make output up to six times as long as its input (`"` becomes `&quot;` in an attribute), and the fixpoint pass reads the output back. Before the output cap, one 16 MiB attribute of quotes trapped at 320 MiB. Now every pass's output fits the same 16 MiB cap, so `assert_policy` can always read what `sanitize` returns.
- **Past the node cap, the sink still gives html5ever a distinct element for each element it creates.** An earlier version shared one placeholder, and html5ever panicked when its stack of open elements emptied. The "formatting reconstruction" case covers this.
- **The pre-scan can't be thrown out of step.** It follows every `<` that could open a tag at once, so a quote inside a comment or raw text no longer hides a tag of 237,500 (HTML) or 65,534 (SVG) attributes: both are refused in under 1 ms.
- **SVG namespaces are capped at 256 `xmlns`.** roxmltree copies the namespaces in scope into every element that declares one, so 998 on the root and 70,000 declaring elements would pass 256 MiB. It is refused in 23 ms. roxmltree's own node limit is now the node cap, so 2,000,000 processing instructions are refused at 32 MiB.
- **A pass whose output equals its input isn't repeated.** A pass is deterministic, so such output is its own fixed point. That halved 16 MiB of `&amp;` (html5ever's named-entity lookup) to 1.3 s; `assert_policy` on it takes 2.5 s.
- **The slowest case is html5ever's duplicate-formatting check, at 3.1 s.** Each new formatting element is compared, attributes sorted, with the open ones of the same name. The node cap bounds the elements and attributes, and the depth cap bounds the open ones. All cases are under render-core's own deadline (`MAX_DEADLINE_MS`, 10 s); a slower machine past it gets `E-BUDGET-DEADLINE`, not a hang.
- **Not measured: colliding atom names.** html5ever interns names longer than 7 bytes in one table of 4,096 buckets, picked by a SipHash with a fixed key, so names built to collide make each lookup walk a long bucket. The deadline bounds it. It matters for hostile pages, which arrive with excerpts in phase 41.
