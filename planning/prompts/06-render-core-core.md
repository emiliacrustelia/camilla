# Phase 06 · Foundation: render-core core and the WIT package

**Iteration:** 1 · **Depends on:** 05 (and S13 from phase 01) · **Branch:** `phase/06-render-core-core` · **Plan mode:** recommended
**Checkpoints:** none beyond PR review

## Goal

Build `render-core`'s base: the envelope, Markdown with math atoms, the SiteIndex loaded from a snapshot, the publish view and diagnostics. Write the WIT package. Package render-core as a WASM component that **imports nothing**. Annotations, citations, transclusion and assembly come in phases 08–12.

## Read first

- 01 §1.2 ("One render-core artifact" and the layering rule), §3.1 (rows Envelope, Markdown, SiteIndex, Publish view, Diagnostics), §3.5 (exports: host interfaces plus `editor`, `snapshot`, `build`), §4.1 (WIT sketch), §5.1–§5.2.
- Spec §1.2 (layers and pipeline), §1.3 (envelope), §1.7 (atoms, gaps, positions), §1.8 (math tokens), §1.10 (PEG: layer 1 and the draft-3 destinations), §7.6.
- DEC-8, DEC-10; DEC-14 D1, D9; DEC-15.
- `planning/spikes/S13-markdown-parser.md` (the chosen parser).

## Preconditions and checkpoints

- 🧪 S13 accepted (parser choice recorded in the PROGRESS.md Checkpoint log).
- Ask before adding crates: the chosen parser, `wit-bindgen`, `wit-component`, `wasm-tools` (as a library in xtask), `serde_json`.

## Tasks

1. **`crates/render-core`** (depends only on `model` and the parser; follow the `module-host-wasm.md` layering rules):
   1. **Envelope (L1):**
      - TOML front matter;
      - parts `::: title`, `subtitle`, `body`, `notes`, `references`, `excerpts` in the spec's order;
      - unescaping per spec §1.10;
      - E-ENV and part-order errors (cases e17, e19, e24).
   2. **Markdown (L3):**
      - CommonMark + GFM, with GFM footnotes off in title, subtitle and body (spec A2);
      - the `$`/`$$` tokenizer (spec §1.8);
      - atoms with byte ranges (formula, inline code, code block, image, and reserved-scheme images `cite:`, `tx:`, `ex:` parsed as atoms);
      - gaps and positions (spec §1.7);
      - profiles inline, block, note and fragment (01 §3.1).
   3. **SiteIndex** (A2, A6, A7):
      - a versioned, serde snapshot format holding entries (ID, path, header, sections), anchors (filled in phase 11), references (phase 10), asset metadata (phase 13), config and manifests;
      - `snapshot.load` and `apply-delta`;
      - queries matching WIT `site.get`, `find` (`query` record), `header` and `config`.

      There is one code path for building a SiteIndex (05 S1).
   4. **Publish view** (D9, DEC-15): in the Publish profile, `draft = true` entries are absent from the SiteIndex. render-core reports which `_source/` files the commit may carry: published entries, the media only published entries use, and `_source/_site/**`.
   5. **Diagnostics:** the one type from `model`, with origin attribution.
2. **`wit/`:** the package `site:module@0.1.0` exactly as 01 §4.1 (interfaces `types`, `content`, `site`, `assets`, `transclusion`, `diagnostics`, `renderer`, `parent`; world `content-module`), plus render-core's own world, which exports those host interfaces and `editor` (`parse-entry`, `serialize-entry`, `render-preview`), `snapshot` (`load`, `apply-delta`, `enter-call`, `exit-call`) and `build` (`publish-view`, `assemble-page`, `site-outputs`), and has **no imports**. Functions implemented in later phases return a diagnostic `E-UNIMPLEMENTED` that names the phase that implements them.
3. **`crates/render-core-wasm`:** the component wrapper. `cargo xtask build-wasm` builds for `wasm32-unknown-unknown` and makes the component in-process with `wit-component`. `cargo xtask check-imports` fails if the component has any import (01 §1.2).
4. **Tests:**
   - envelope cases (from the `.case` files' sources: e17, e19, e24, v26, v27 meta);
   - math tokenizer cases (v19, v21, e20);
   - Markdown atom ranges;
   - SiteIndex query fixtures;
   - publish-view fixtures: a draft entry and a draft-only image are absent from the view and the file list; a live entry marked draft disappears (DEC-15);
   - a reproducibility check: `build-wasm` twice gives the same sha256.

## Security actions

- 01 §1.2 layering (no I/O, clock or randomness) enforced by the import assertion.
- M12(a) groundwork: the publish view excludes drafts before any module runs (T4.7).

## Acceptance criteria

- `cargo test -p render-core --locked` passes.
- `cargo xtask build-wasm && cargo xtask check-imports` passes and reports `imports: 0`.
- `cargo build -p render-core --target wasm32-unknown-unknown --locked` passes.
- Two consecutive `build-wasm` runs give identical bytes.
- `cargo xtask ci` passes.

## Documentation

- `docs/dev/crates.md`: add `render-core`, `render-core-wasm` and `wit/`.
- `docs/FEATURES.md`: no status change. CHANGELOG: "Internal: render-core base (envelope, Markdown, site index) and the WIT host API v0.1."

## Subagents

WIT and the `render-core-wasm` packaging can run alongside the envelope and Markdown work, once the WIT file is agreed. Write `wit/` first.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Run `security-reviewer` (module-host-wasm paths). Stop.
