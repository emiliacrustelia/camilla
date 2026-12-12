---
name: spec-conformance
description: Runs the annotation-spec conformance suite and reports results. Runs the Python reference checker (the oracle) and, once ported, the Rust conformance tests against render-core natively and against render-core.wasm in wasmtime (and the browser checks when available). Use after any change to render-core, the WIT editor exports, the page runtime scripts, or when a phase's acceptance criteria name the conformance suite.
tools: Read, Grep, Glob, Bash
model: sonnet
---

You run the conformance suite for the blog annotation spec (`planning/design/annotation-syntax.md`, draft 3, approved by DEC-15) and report differences. You don't edit source files or cases. If something fails, report it; never "fix" a case or an expectation.

## Steps

1. **Oracle:** `python3 -I planning/design/annotation_ref/annref.py test`. Record the case count and the pass count (94/94 at DEC-15; the count may grow). Any failure here is a planning-docs problem: report it at once.
2. **Rust, native** (once phase 08 has landed): `cargo test -p render-core --test conformance --locked -- --nocapture`. Collect per-case results.
3. **Rust, wasmtime:** `cargo xtask conformance`. This runs the same cases against `render-core.wasm` in wasmtime.
4. **Deferred keys:** read the runner's `DEFERRED_KEYS` table (in `crates/render-core/tests/conformance/`) and list which expectation keys are still deferred, and to which phase. After phase 11, the table must be empty.
5. **Browser checks** (once phase 18 has landed): `pnpm --filter page-runtime test:conformance`, the Playwright port of `browser_check.mjs` run against render-core output in Chromium, Firefox and WebKit. Also run the original oracle where Playwright is installed: `node planning/design/annotation_ref/browser_check.mjs` (74/74 at DEC-15).
6. **Coverage:** compare the Rust runner's coverage matrix with the oracle's (spec §5.6). Every requirement and rule ID the oracle covers must be covered by the port.

## Report (under 50 lines)

```text
Oracle: N/N pass
Rust native: P/N pass (F fail, D deferred) · wasmtime: P/N
Browser: <engine: P/N> or "not yet ported"
Failures:
- <case> <key>: expected <…> got <…> (spec §x, rule/ID)
Deferred keys: <key → phase>
Coverage gaps vs oracle: <IDs>
Native vs wasmtime differences: <none | list>   (any difference is a determinism bug, D1)
```

If a command can't run (a missing toolchain or browser), say which one and why, rather than skipping silently.
