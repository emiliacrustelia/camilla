# Phase 01 · Spikes: wasmtime cross-Store forwarding, jco determinism, parser, CSL, cwasm

**Iteration:** 0 (spikes) · **Depends on:** 00 · **Branch:** `phase/01-spikes-wasm` · **Plan mode:** recommended
**Checkpoints:** 🧪 at the end (the results may change 01 §3.5, §4.4, §3.1)

## Goal

Test the foundation's riskiest claims before phases 05–08 depend on them: S04, S05 (00-overview), S13 (Markdown parser), S14 (Hayagriva) and S15 (`.cwasm` cache). Throwaway code; durable reports.

## Read first

- 00-overview "Early spikes" #4, #5.
- 01 §1.2 (layering rule), §2.2 (precompile cache), §3.1 (Markdown and Citations rows), §3.5 (one artifact, two hosts), §3.6 item 4 (determinism), §4.1 (WIT), §4.3 (limits), §4.4 (reentrancy).
- research/wasm-modules.md §3–§6.
- Spec §1.7 (atoms, gaps, positions), §1.8 (math tokens), §7.3 (citations; **adjacent citations**, N-CITE-GROUP), §7.4 (references part).
- 04 T4.1, T4.6, T4.9, M14.

## Preconditions and checkpoints

- Network installs (wasmtime, wit-bindgen, wasm-tools, jco or js-component-bindgen, Playwright with Chromium, Firefox and WebKit, pulldown-cmark, comrak, hayagriva) need the user's OK. Ask once, with the full list and versions.
- Code goes in `spikes/01-wasm/` (its own Cargo workspace, excluded from the root workspace).

## Tasks

1. **S04: forwarding across Stores** (01 §3.5, §4.4 rule 2).
   - Build a tiny `rc` component (no imports) that exports a `content` interface with one string function and a `snapshot` interface holding state.
   - Build two guest components: `parent` and `child`. `child` imports `content` and `parent`.
   - In a wasmtime host, run `rc` in its own Store, and link the child's `content` import to a host function that calls `rc`'s export in that Store. Wire `parent` to the parent component's `renderer` export in a third Store.
   - Test, each with an epoch deadline on every Store:
     - (a) correct results;
     - (b) the deadline interrupts a loop in `rc` that a module call triggered;
     - (c) a chain of depth 8 works and depth 9 returns an error, not a trap;
     - (d) no `Trap::CannotEnterComponent`;
     - (e) per-call overhead (µs) for small and 1 MiB strings.
   - Write the result up as `S04-wasmtime-cross-store`.
2. **S05: jco vs wasmtime on identical bytes** (01 §3.6 4c).
   - Compile a string-heavy component (Markdown → HTML with the S13 candidate, plus a NaN-sensitive float function kept out of output).
   - Run it in wasmtime with NaN canonicalization and deterministic relaxed SIMD, and through js-component-bindgen (`--instantiation sync`, no WASI) in Chromium, Firefox and WebKit via Playwright.
   - Compare output bytes over a corpus that includes the `.md` examples in `planning/design/annotation_ref/examples/`.
   - Report: `S05-jco-determinism`.
3. **S13: Markdown parser.** Compare pulldown-cmark (offset iterator) with comrak (sourcepos) against spec §1.7 and §1.8:
   - can it give byte ranges for every atom (formula, inline code, code block, image) after L2 markers are removed;
   - does it support GFM tables, task lists and strikethrough with footnotes switchable off per part (spec A2);
   - the custom `$`/`$$` tokenizer (spec §1.8);
   - wasm32 size; determinism; advisory history (T4.6);
   - behaviour on the quadratic-input corpus within a 2 s epoch deadline.

   Recommend one. Report: `S13-markdown-parser`.
4. **S14: Hayagriva.**
   - Map the spec §7.4 `references` TOML (CSL-JSON in TOML form) to Hayagriva input.
   - Render APA 7 and Chicago notes-bibliography from the bundled official CSL styles.
   - Render **citation clusters** for adjacent APA groups (spec §7.3: one parenthetical, style-defined order and collapsing, e.g. "(Doe, 2021; Smith, 2020)").
   - Render Chicago full and short notes for b-number reuse (N-CITE, v32).
   - Build it into a `wasm32-unknown-unknown` component and confirm **zero imports** (`wasm-tools component wit`). Note the size.
   - Report: `S14-hayagriva-csl`.
5. **S15: `.cwasm` cache** (01 §2.2, T4.9). Confirm what wasmtime documents about `Component::serialize`/`deserialize` safety; check that the cache key includes the wasmtime version and the `Config` fingerprint; measure the start-up saving. Report: `S15-cwasm-cache`.
6. Write each report with the `spike-report` skill and update `planning/spikes/README.md`.

## Security actions

None to implement. Feed findings into M14 (wasmtime posture) and M9 (budgets).

## Acceptance criteria

- Five reports exist (S04, S05, S13, S14, S15), each with a verdict, evidence (commands, versions, outputs) and a design-impact table.
- `cargo build` in `spikes/01-wasm/` reproduces the results. Record the commands in each report.
- Nothing under `crates/` changed. The root `cargo xtask ci` still passes.

## Documentation

- `planning/spikes/README.md`: verdicts filled in.
- No feature docs. CHANGELOG: none (spikes aren't user-visible).

## Subagents

S04 and S15 (wasmtime host), S05 (jco and browsers), and S13 with S14 (render-core libraries) are independent. Run them as three subagents, each owning its own `spikes/01-wasm/<topic>/` directory.

## Wrap-up

PROGRESS.md: `blocked` with checkpoint state "🧪 S04/S05/S13/S14/S15 verdicts pending". Open the PR (reports plus spike code). **Stop at the 🧪 checkpoint.** Summarize each verdict and list every CONFLICT. If S04 is refuted, the 01 §3.5 server design (forwarding into render-core's Store) needs the user's decision before phase 07. If S14 shows Hayagriva can't build without imports, phase 10 needs a decision.
