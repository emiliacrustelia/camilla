# S05 · jco vs wasmtime on identical bytes

Phase: 01 · Date: 2026-12-12 · Verdict: confirmed with changes

## Question

01 §3.6 item 4 (determinism test, kept by D1):

> (c) a smoke subset runs through the preview worker (jco) in Chromium, Firefox and WebKit and must match wasmtime byte for byte after URL-profile normalization. Identical bytes can still differ across engines only through NaN bit patterns or relaxed SIMD, so wasmtime runs with NaN canonicalization and deterministic relaxed SIMD, and render-core keeps floats out of output paths.

01 §3.5 says the browser runs "the same bytes, through `js-component-bindgen` glue (sync)". 00-overview "Early spikes" #5: "jco vs wasmtime on identical bytes (determinism smoke test in three engines)".

The spike tests three claims:

1. One WASI-free `wasm32-unknown-unknown` component with string-heavy exports gives byte-identical output in wasmtime and in jco sync glue in Chromium, Firefox and WebKit.
2. The only remaining differences are NaN bit patterns and relaxed SIMD.
3. Running wasmtime with NaN canonicalization and deterministic relaxed SIMD is what keeps the engines aligned.

## Why it matters

- Phase 07 sets the wasmtime `Config` (NaN canonicalization, deterministic relaxed SIMD) and asserts it in a test.
- Phase 15 builds the preview worker on jco glue. Its acceptance criterion is "the jco determinism smoke matches wasmtime for every fixture in the subset".
- Phases 13 and 30 run the determinism CI (01 §3.6 4a–c).
- 01 §7.5 relies on this result: preview and publish differ only in render-core's output profile.

## Setup

| Item | Version |
|---|---|
| OS, CPU | macOS 26.7.3 (25G342), Apple silicon (arm64) |
| Rust | 1.100.1, target `wasm32-unknown-unknown` (root `rust-toolchain.toml`) |
| wit-bindgen | 0.64.1 (`default-features = false`, features `macros`, `realloc`) |
| pulldown-cmark | 0.13.6 (`default-features = false`, feature `html`) |
| comrak | 1.4.0 (`default-features = false`) |
| wasm-tools | 1.264.0 (CLI) |
| wasmtime | 51.0.1 (`component-model`, `cranelift`, `runtime`, `std`) |
| Node | 26.14.0, npm 11.21.3 |
| @bytecodealliance/jco | 1.43.0 (local, `--ignore-scripts --save-exact`) |
| playwright | 1.66.0 (local, `--ignore-scripts --save-exact`) |
| Chromium | 160.0.8195.19 (Playwright chromium v1259, headless shell) |
| Firefox | 162.0 (Playwright firefox v1586) |
| WebKit | 27.2 (Playwright webkit v2405, Playwright's WebKit build, not Safari) |

Code is in `spikes/01-wasm/jco/`. It has its own Cargo workspace and `Cargo.lock`, plus its own `package.json` and `package-lock.json`:

| Path | Role |
|---|---|
| `wit/world.wit` | world `probe`, no imports: `render-pulldown`, `render-comrak`, `float-probe`, `float-probe-names` |
| `guest/src/lib.rs` | the component: both parsers with GFM tables, strikethrough, task lists and footnotes; float probe (45 values) |
| `host/src/main.rs` | wasmtime runner with 4 `Config` modes; fresh Store and instance per call |
| `web/index.html`, `web/main.js` | page that instantiates the jco glue (`instantiate(() => core, {})`), hashes the output with `crypto.subtle` and returns it to Playwright |
| `scripts/serve.mjs` | static server bound to `127.0.0.1` (GET/HEAD only, path-contained) |
| `scripts/run-browsers.mjs` | stages the corpus and runs the three browsers; logs any request outside the loopback origin |
| `scripts/gen-corpus.mjs`, `scripts/corpus-list.mjs` | deterministic stress inputs; the corpus list |
| `scripts/compare.mjs` | hashes every engine's output with one function (`node:crypto` SHA-256); checks in-page hashes; diffs the float probe |
| `scripts/run-all.sh` | the whole pipeline |
| `corpus/*.md` | hand-written stress inputs |

The component has no WASI and no imports. `wasm-tools component wit out/probe.wasm` lists only the four exports. jco ran with `--instantiation sync --no-wasi-shim`, and the generated `probe.js` has no `import` statements. No CDN was used: every browser run logged 0 requests outside `http://127.0.0.1:<port>/`.

## Method

1. Build the guest and wrap it in a component:

   ```bash
   cd spikes/01-wasm/jco
   export PATH="$HOME/.cargo/bin:$PATH"
   cargo build --locked --release -p s05-guest --target wasm32-unknown-unknown
   wasm-tools component new target/wasm32-unknown-unknown/release/s05_guest.wasm -o out/probe.wasm
   ```

2. Transpile it:

   ```bash
   npx jco transpile out/probe.wasm -o out/web/glue --name probe --instantiation sync --no-wasi-shim --no-typescript
   ```

3. Build the corpus (26 files). It contains:
   - the 3 `.md` files in `planning/design/annotation_ref/examples/`;
   - 9 hand-written stress files: Unicode (RTL, ZWJ emoji, combining marks, astral, zero-width), a BOM with tabs, CRLF and lone CR, NUL and C0/C1 controls, tables, nested lists, footnotes and strikethrough, HTML and entities, small pathological inputs;
   - 6 generated files: a 2.2 MB long document, a 3,000-row table, 200-level nested lists, a 20,000-item list, 300-level block quotes, and every BMP scalar plus astral samples;
   - the 8 `planning/design/*.md` docs, as real long documents (read only).
4. Run wasmtime on the same `out/probe.wasm` in four modes:

   | Mode | `cranelift_nan_canonicalization` | `relaxed_simd_deterministic` |
   |---|---|---|
   | `canon` (the reference, as 01 §4.3 prescribes) | on | on |
   | `default` | off | off |
   | `nan-only` | on | off |
   | `rsd-only` | off | on |

   `wasm_relaxed_simd` is on in all four modes. For each input and parser the runner writes the raw output bytes, then writes the float probe for seeds 0 and 7.
5. Serve `out/web` from `127.0.0.1` and run the page in Chromium, Firefox and WebKit. Each browser does the following:
   - fetches `probe.core.wasm` and hashes it;
   - decodes the input with `TextDecoder('utf-8', { fatal: true, ignoreBOM: true })`;
   - calls each parser in a fresh instance;
   - hashes `TextEncoder` output with `crypto.subtle`;
   - returns the HTML and the float probe values, which are converted to hex in the page so that no float crosses into JS.
6. `compare.mjs` hashes all 7 × 52 outputs with the same code, compares each against `wasmtime-canon`, checks that every in-page hash equals the hash of the bytes written to disk, and lists the float-probe values that differ.
7. Reproduce everything with `scripts/run-all.sh`. It was run from a clean `out/` and a clean guest target and gave the same component SHA-256 as the first build.

The float probe checks the guest instructions with `wasm-tools print`. That rustc kept them as runtime instructions rather than folding them: `f64.div`, `f64.sqrt`, `f64.ceil`, `f64.nearest`, `f32.demote_f64`, `f64.promote_f32`, `i64.trunc_sat_f64_s`, and one of each of the 10 `*.relaxed_*` instructions all appear. The relaxed-SIMD and simd128 code is confined to one `#[target_feature(enable = "simd128,relaxed-simd")]` function. The parsers are compiled without SIMD. Before the probe was added, the build contained 0 `v128` instructions.

## Results

### Artifacts (identical bytes)

| Artifact | Bytes | SHA-256 |
|---|--:|---|
| `out/probe.wasm` (component) | 672,329 | `6e41a35846df7f763b27e1924f958be605b273954a4982189c9150a121ed85a9` |
| `out/web/glue/probe.core.wasm` (jco's core module) | 671,474 | `2648a903c3e9c4ed86c503311338c3c7f3741a71e7df9c065ad081e22d39b2dd` |
| `out/web/glue/probe.js` (jco sync glue) | 91,744 | `167cadac59340795b660904a3e96eb16880dc572851449067377eac9a61a7b63` |

- jco did not rewrite the core module. `probe.core.wasm` occurs verbatim inside `probe.wasm`, at byte offset 12.
- All three browsers reported the same core SHA-256 (`2648a903…`) for the bytes they compiled.

### HTML output: 52 outputs × 7 engine configurations

Each "7/7" below means `wasmtime-canon`, `wasmtime-default`, `wasmtime-nan-only`, `wasmtime-rsd-only`, Chromium, Firefox and WebKit all produced identical output bytes. Each cell gives the output byte count and the first 12 hex digits of its SHA-256.

| # | Input | Bytes in | pulldown-cmark: bytes / SHA-256 | comrak: bytes / SHA-256 | Result |
|---|---|--:|---|---|---|
| 0 | `annotation_ref/examples/ex1-on-margins.md` | 792 | 1436 / `da904812882d` | 599 / `5b7ca4786b16` | 7/7 match |
| 1 | `annotation_ref/examples/ex2-illegal-boundary.md` | 185 | 287 / `f3af9264c36d` | 152 / `2c0dd322389d` | 7/7 match |
| 2 | `annotation_ref/examples/ex3-margins-and-sources.md` | 1814 | 2263 / `0e3a92208aa4` | 1996 / `7ebca171a8d7` | 7/7 match |
| 3 | `corpus/bom-tabs.md` | 106 | 146 / `aba75085dbe1` | 143 / `038a2140305f` | 7/7 match |
| 4 | `corpus/footnotes-strike.md` | 409 | 1128 / `798683e2604d` | 1914 / `7bd029592f6f` | 7/7 match |
| 5 | `corpus/inline-html-entities.md` | 1048 | 1321 / `a97170db5eb1` | 1262 / `8d790b326de7` | 7/7 match |
| 6 | `corpus/line-endings.md` | 144 | 192 / `3061145b1ea7` | 192 / `3061145b1ea7` | 7/7 match |
| 7 | `corpus/nested-lists.md` | 668 | 1201 / `ed9ab4604372` | 1206 / `ce68e21f41c0` | 7/7 match |
| 8 | `corpus/nul-controls.md` | 145 | 191 / `1e999ec8ab0b` | 218 / `2867071f1ecf` | 7/7 match |
| 9 | `corpus/pathological.md` | 541 | 1067 / `8c2c6d139588` | 1088 / `45d879009c76` | 7/7 match |
| 10 | `corpus/tables.md` | 643 | 1831 / `1a60362291fb` | 1750 / `bf1236342511` | 7/7 match |
| 11 | `corpus/unicode.md` | 1273 | 2037 / `1238ff8039b9` | 2123 / `c67153e95730` | 7/7 match |
| 12 | `corpus/generated/all-bmp.md` | 206565 | 212532 / `f5e753cf6d40` | 212537 / `8c2939d51ec9` | 7/7 match |
| 13 | `corpus/generated/list-20000.md` | 431854 | 1465176 / `5751011d7731` | 1478509 / `72ca7bc15bcf` | 7/7 match |
| 14 | `corpus/generated/long-2mib.md` | 2215489 | 4071172 / `196dc1d254f2` | 4215060 / `7d246ef8a782` | 7/7 match |
| 15 | `corpus/generated/nested-200.md` | 43890 | 7889 / `d337dc38a357` | 5039 / `c9703f21ee90` | 7/7 match |
| 16 | `corpus/generated/quote-300.md` | 21609 | 29126 / `75c0edd1e6f2` | 29126 / `75c0edd1e6f2` | 7/7 match |
| 17 | `corpus/generated/table-3000.md` | 174749 | 615909 / `4071fecd01db` | 528885 / `a6ad91098ec7` | 7/7 match |
| 18 | `design/00-overview.md` | 8106 | 9457 / `cabb00045b0e` | 9544 / `6a55b52d92d0` | 7/7 match |
| 19 | `design/01-system-architecture.md` | 67490 | 82814 / `9bf2d53e1248` | 84302 / `fc3c53ce03c5` | 7/7 match |
| 20 | `design/02-edit-render-publish-and-github.md` | 64630 | 77471 / `e7263ec1b30c` | 79115 / `ab6735095fe3` | 7/7 match |
| 21 | `design/03-figma-design-requests.md` | 40835 | 49002 / `04c2e592d00c` | 49541 / `236d19552efb` | 7/7 match |
| 22 | `design/04-stride-threat-model.md` | 52882 | 67213 / `62b52cf4db9b` | 69200 / `a1b7586b1b25` | 7/7 match |
| 23 | `design/05-simplifications.md` | 21772 | 27094 / `df3cb05b51b3` | 27714 / `b176acf743f0` | 7/7 match |
| 24 | `design/06-fact-check.md` | 22702 | 27227 / `824f595493bd` | 27976 / `818527079107` | 7/7 match |
| 25 | `design/annotation-syntax.md` | 156976 | 186777 / `11eb6e831874` | 197653 / `2c951f81fd8f` | 7/7 match |

`compare.mjs` summary:

```text
output mismatches vs wasmtime-canon: 0
in-page SHA-256 vs written bytes mismatches: 0
```

Notes on the table:

- The planning docs are live files, so their rows reproduce only at this commit. The example inputs had these SHA-256 prefixes: ex1 `97de53ab801f0844`, ex2 `b590fc092f19d5a5`, ex3 `9797747bfa4c6618`.
- Wall time for all 52 calls, each with a fresh instance:

  | Engine | Time | Includes |
  |---|--:|---|
  | wasmtime (any mode) | ~190 ms | compilation excluded |
  | Chromium | 261 ms | fetch and in-page hashing |
  | Firefox | 360 ms | fetch and in-page hashing |
  | WebKit | 294 ms | fetch and in-page hashing |

### Float probe: values that differ (seed 0; seed 7 shows the same 10 rows)

35 of 45 probe values were identical in all 7 configurations. Those 35 were:

- NaN from non-NaN inputs (`0/0`, `inf-inf`, `sqrt(-1)`, `0*inf`): `7ff8000000000000` everywhere;
- the bitwise controls `neg`, `abs` and `copysign`;
- the non-NaN arithmetic controls;
- every relaxed-SIMD probe.

The 10 that differ all involve NaN propagation from a NaN input that carries a payload:

| Probe | wasmtime-canon | wasmtime-default | wasmtime-nan-only | wasmtime-rsd-only | Chromium | Firefox | WebKit |
|---|---|---|---|---|---|---|---|
| f64 snan(payload)+1 | `7ff8000000000000` | `7ff8000000012345` | `7ff8000000000000` | `7ff8000000012345` | `7ff8000000012345` | `7ff8000000012345` | `7ff8000000012345` |
| f64 -qnan(payload)*2 | `7ff8000000000000` | `fff800000badf00d` | `7ff8000000000000` | `fff800000badf00d` | `fff800000badf00d` | `fff800000badf00d` | `fff800000badf00d` |
| f64 qnan(payload)+qnan(other) | `7ff8000000000000` | `7ff80000deadbeef` | `7ff8000000000000` | `7ff80000deadbeef` | `7ff80000deadbeef` | `7ff80000deadbeef` | `7ff80000deadbeef` |
| f64 ceil(snan) | `7ff8000000000000` | `7ff8000000012345` | `7ff8000000000000` | `7ff8000000012345` | `7ff8000000012345` | `7ff8000000012345` | `7ff8000000012345` |
| f64 nearest(-qnan payload) | `7ff8000000000000` | `fff800000badf00d` | `7ff8000000000000` | `fff800000badf00d` | `fff800000badf00d` | `fff800000badf00d` | `fff800000badf00d` |
| f32 snan(payload)*1 | `7fc00000` | `7fc00001` | `7fc00000` | `7fc00001` | `7fc00001` | `7fc00001` | `7fc00001` |
| f64->f32 demote(qnan payload) | `7fc00000` | `7fc00006` | `7fc00000` | `7fc00006` | `7fc00006` | `7fc00006` | `7fc00006` |
| f32->f64 promote(snan payload) | `7ff8000000000000` | `7ff8000020000000` | `7ff8000000000000` | `7ff8000020000000` | `7ff8000020000000` | `7ff8000020000000` | `7ff8000020000000` |
| f32x4 snan(payload)+1 (lo) | `7fc000007fc00000` | `7fc000017fc00001` | `7fc000007fc00000` | `7fc000017fc00001` | `7fc000017fc00001` | `7fc000017fc00001` | `7fc000017fc00001` |
| f32x4 snan(payload)+1 (hi) | same as lo | same as lo | same as lo | same as lo | same as lo | same as lo | same as lo |

What the probe shows:

- **NaN canonicalization is the only setting that changes a value.** `canon` equals `nan-only`, and `default` equals `rsd-only`, on all 45 probes.
- **On this aarch64 host, wasmtime without canonicalization matched all three browsers bit for bit.** All four propagate the payload, as the hardware does.
- **Turning canonicalization on made wasmtime differ from every browser** on 10 of 45 probes. In this test, canonicalization moves wasmtime away from the browsers. Browsers have no equivalent setting.
- **Relaxed SIMD showed no difference anywhere on aarch64.** All 7 configurations agreed on every relaxed probe:
  - `f32x4`/`f64x2` `relaxed_madd` gave the fused result (`0x33800000` = 2^-24 and `0x3cb0000000000000` = 2^-52);
  - `relaxed_trunc` saturated, with NaN mapped to 0;
  - `relaxed_swizzle` gave 0 for every index ≥ 16;
  - `relaxed_q15mulr(MIN, MIN)` gave `0x7fff`.

  So `relaxed_simd_deterministic` was not observable on this host. The platform where relaxed lowerings and the default-NaN sign are known to differ (x86-64) was not available here. See Follow-ups.

### Boundary finding: a leading BOM, minimized

The HTML matched only because the page decodes input with `ignoreBOM: true`. A minimized example uses the 106-byte `corpus/bom-tabs.md` (`EF BB BF` followed by `# Starts with a BOM`). It was decoded both ways and fed to the same glue and core bytes, using Node 26.14.0 (V8) as the JS engine:

```text
ignoreBOM=true  srcStartsWithBOM=true  pulldown=aba75085dbe16fd9 comrak=038a2140305fe6af
  pulldown: "<p>\u{FEFF}# Starts with a BOM</p>\n…"   comrak: "<h1>Starts with a BOM</h1>\n…"
ignoreBOM=false srcStartsWithBOM=false pulldown=038a2140305fe6af comrak=038a2140305fe6af
```

- `TextDecoder`'s default (`ignoreBOM: false`) strips the BOM.
- Rust's `read_to_string` keeps it.
- pulldown-cmark 0.13.6 doesn't strip it: the BOM becomes paragraph text, and the heading is lost.
- comrak 1.4.0 strips it.

So with pulldown-cmark and a default decoder, preview and publish would differ on the same bytes. This is a host-boundary difference, not an engine difference.

### Hygiene

- `cargo fmt --all --check` passes.
- `cargo clippy --locked --release -- -D warnings` passes for `s05-host` and `s05-guest`. The guest allows `clippy::eq_op`, with a reason: `0/0` and `inf-inf` are deliberate.
- `npm audit` on the spike's dev tools reports two advisories, both pulled in by jco 1.43.0:
  - `tar` ≤ 8.0.1 (high);
  - `minimatch` 7.0.0–11.0.7 (moderate), through `@bytecodealliance/jco-std`.

  npm's suggested fix is a downgrade to jco 1.32.1. No fix was applied.

### Disk use

| What | Size |
|---|--:|
| Playwright browsers, `~/Library/Caches/ms-playwright`, total | 1.2 GB |
| chromium-1259 | 376 MB |
| chromium_headless_shell-1259 | 210 MB |
| firefox-1586 | 307 MB |
| webkit-2405 | 329 MB |
| ffmpeg-1013 | 2.9 MB |
| `spikes/01-wasm/jco/node_modules` | 362 MB |
| `spikes/01-wasm/jco/target` | 846 MB |

## Verdict

Confirmed with changes. Identical component bytes (`6e41a358…`, core `2648a903…`) produced byte-identical HTML from both parser candidates in wasmtime 51.0.1 (all four `Config` modes) and in jco 1.43.0 sync glue in Chromium 160, Firefox 162 and WebKit 27.2. That held for all 26 inputs, including every `annotation_ref/examples/*.md` and the 2.2 MB, Unicode, table and nested-list stress inputs: 0 mismatches in 364 comparisons. Float results did differ, but only in NaN payload and sign bits.

The rationale in 01 §3.6 item 4 needs one correction. On this host, wasmtime with NaN canonicalization is the configuration that differs from the browsers, and without it wasmtime matched them. Canonicalization can't make browsers agree, because browsers have no such setting. Byte parity between wasmtime and the browsers therefore rests on render-core (and modules) keeping floats and relaxed SIMD out of output paths. The `Config` flags remain useful for server-side reproducibility across CPUs (4b).

Relaxed SIMD behaved identically in all engines on aarch64. x86-64 was not tested. The spike also found that host-side text decoding (a leading BOM) can break parity, and that must be specified.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 01 §3.6 item 4 | The text reads: "Identical bytes can still differ across engines only through NaN bit patterns or relaxed SIMD, so wasmtime runs with NaN canonicalization and deterministic relaxed SIMD, and render-core keeps floats out of output paths." The first half held: only NaN bits differed. The "so" did not: canonicalization made wasmtime differ from all three browsers on 10/45 probes, and without it wasmtime matched them on aarch64. Suggested wording: "…differ across engines only through NaN bit patterns or relaxed SIMD. Browsers can't be configured to canonicalize, so parity with the preview rests on render-core (and modules) keeping floats and relaxed SIMD out of output paths; wasmtime's NaN canonicalization and deterministic relaxed SIMD keep server builds identical across CPUs (4b)." | PROPOSAL | 07, 13, 15, 30 |
| 01 §4.3 "Determinism" row ("no clock or random imports / NaN canonicalization, deterministic relaxed SIMD / determinism smoke test (§3.6)") | Add a build-time gate, because browsers can't make relaxed SIMD deterministic: CI fails if `render-core.wasm` contains any `*.relaxed_*` instruction (`wasm-tools print` plus grep). Optionally set `Config::wasm_relaxed_simd(false)` for render-core so wasmtime rejects such a binary at load. Whether modules get the same rule is the user's decision; their output also renders in the preview. | PROPOSAL | 07, 30 |
| 01 §3.6 item 4c, 15 task 9 | Keep a float-probe export, or an equivalent `wasm-tools` scan, out of render-core itself; the smoke test compares HTML only. This spike's harness shape works as is and can be reused for the CI job: a loopback static server, Playwright, an in-page SHA-256 cross-checked against Node's, and external requests counted. Note that Playwright's WebKit is its own build (27.2), not Safari. | PROPOSAL | 15, 30 |
| 01 §7.5 ("Differences are confined to render-core's **output profile**") and §3.5 | Input decoding is a parity risk outside the output profile. `TextDecoder` strips a leading BOM by default, pulldown-cmark 0.13.6 renders it as text, and the outputs then differ (minimized example above). Either render-core normalizes the input itself (strip one leading U+FEFF in `parse-entry`), or both hosts must decode identically (worker: `TextDecoder('utf-8', { fatal: true, ignoreBOM: true })`). The first option is more robust. Feed this into S13: comrak strips the BOM, pulldown-cmark does not. | PROPOSAL | 06, 15 (and S13) |
| 01 §3.5 browser column ("through `js-component-bindgen` glue (sync)") | Observed: the jco 1.43.0 CLI with `--instantiation sync --no-wasi-shim` emits the core module unchanged (`probe.core.wasm` occurs verbatim inside the component), and the glue has no imports. Phase 15 plans "`js-component-bindgen` … as a Rust crate in xtask". That crate was not exercised here, so this spike's result covers the jco CLI path only. | PROPOSAL | 15 |

No CONFLICT found.

## Fallback (if refuted)

Not refuted. 00-overview and 01 name no fallback for this spike. If an engine had disagreed on HTML, the options would have been to pin it out of the smoke subset or to treat the preview as approximate, against 01 §7.5. Neither was needed.

## Follow-ups

- **x86-64 not tested.** Run the same `scripts/run-all.sh` on Linux x86-64 (CI runner) and Windows. These are the platforms where the hardware default-NaN sign (x86 produces `fff8…` for `0/0`) and native relaxed-SIMD lowerings (unfused `madd`, `relaxed_trunc` of NaN, out-of-range `swizzle`) are expected to differ from aarch64. That would show whether canonicalization and `relaxed_simd_deterministic` change anything observable there, and confirm that browsers on x86 still match HTML. Owner: phase 30 CI matrix (or phase 07 if wanted earlier). This could not run here: no x86-64 host, and no `x86_64` Rust target installed (not approved).
- **jco advisories.** Two `npm audit` advisories in jco 1.43.0's dependency tree: `tar` (high) and `minimatch` (moderate). They matter to phase 15 or 30 if jco becomes a build dependency (04 M21). The user decides whether to accept, pin overrides, or use `js-component-bindgen` from xtask instead.
- **BOM normalization.** Decide where the leading BOM is handled (render-core or both hosts). The user decides, with the S13 parser choice.
- **README and PROGRESS.md.** The spike-report skill also asks for a row in `planning/spikes/README.md` and a 🧪 pending note in `PROGRESS.md`. This subagent was scoped not to edit those files; the phase 01 lead should add them.

## Sources

- `planning/design/01-system-architecture.md` §3.5, §3.6 item 4, §4.3, §7.5
- `planning/design/00-overview.md` "Early spikes" #5
- `planning/research/wasm-modules.md` §3–§6
- `planning/prompts/01-spikes-wasm.md` task 2; `planning/prompts/07-module-host.md`, `15-preview.md`, `30-devsecops.md` (where the results are used)
- wasmtime 51.0.1 rustdoc in source: `Config::cranelift_nan_canonicalization`, `Config::relaxed_simd_deterministic` and `Config::wasm_relaxed_simd` (`src/config.rs`; relaxed SIMD is on by default, the deterministic mode and canonicalization are off by default)
- jco 1.43.0 `transpile --help` and the generated `probe.js` / `probe.d.ts`
- WebAssembly core spec: NaN propagation and nondeterminism of NaN payloads; relaxed-SIMD proposal (implementation-defined results and the deterministic profile)
