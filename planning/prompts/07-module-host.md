# Phase 07 · Foundation: module host, render-core.wasm in wasmtime, determinism

**Iteration:** 1 · **Depends on:** 06 (and S04, S05, S15 from phase 01) · **Branch:** `phase/07-module-host` · **Plan mode:** recommended
**Checkpoints:** 🔒 at the end (TB4 containment review)

## Goal

Run `render-core.wasm` and module components in wasmtime with containment, limits, imports as capabilities and one-way inheritance. Provide `module-sdk` for module authors, and a determinism test that later phases extend.

## Read first

- 01 §1.1 (process model: blocking pool, epoch ticker), §2.1–§2.6 (packages, install, lock, versioning, inheritance, lifecycle, instance model), §3.5, §3.6 (items 2 and 4), §4.2–§4.4, §2.8 (SDK sketch).
- research/wasm-modules.md §2–§5.
- 04 TB4 rows T4.1–T4.9, M8 (aux files), M9, M11, M14.
- `planning/spikes/S04-*.md`, `S05-*.md`, `S15-*.md`.
- `.claude/rules/module-host-wasm.md`.

## Preconditions and checkpoints

- 🧪 S04, S05 and S15 accepted. If S04 required a design change, the change is recorded in the Checkpoint log. Follow it.
- Ask before adding crates (`wasmtime` on the supported LTS line, `zip`, …).

## Tasks

1. **`crates/module-host`, engine set-up (M14):**
   - `Config`: Cranelift, epoch interruption, NaN canonicalization, deterministic relaxed SIMD, unused proposals off. A test asserts the `Config`.
   - One `Engine`, one epoch-ticker thread, and a bounded blocking pool for calls (01 §1.1).
   - `render-core.wasm` is embedded and precompiled to `cache/…/<wasmtime-version>-<config-hash>.cwasm`. It is deserialized only from our own cache (S15).
2. **Linker and capabilities** (01 §4.2):
   - Link only the interfaces in the manifest's `capabilities.imports`. Install-time check: the component's actual imports ⊆ the declared list.
   - Module imports are forwarded to the render-core instance in its own Store (S04), bracketed with `enter-call`/`exit-call`.
   - `parent` is wired to the parent module's `renderer` in the parent's Store (DEC-9). There is an error stub when there is no parent.
3. **Limits** (01 §4.3, M9):
   - `deadline-ms` from the effective manifest; epoch deadline and `StoreLimits` (256 MiB) on the module Store **and** the render-core Store;
   - a cap on bytes returned to the guest per call, and a time limit per build;
   - on a trap: `Err`, drop the Store, and a diagnostic naming the module and the instance;
   - a fresh module instance for each top-level call.
4. **Reentrancy** (01 §4.4): the host keeps a call stack, chain depth is at most 8, and over-depth gives an error, never a trap.
5. **Packages** (01 §2.1, §2.2, §2.5, M8, M11):
   - `.sitemod` unpacking: zip-slip safe, entry and total size caps, no symlinks;
   - sha256 verification;
   - the full install-time validation (the phase-05 pure checks, plus imports ⊆ capabilities and `describe()` output == `schema.json`);
   - install to `modules/<id>/<version>/`;
   - the registry scan at start;
   - `core.*` only from the binary;
   - **sha256 re-checked at every load**;
   - side-by-side versions;
   - uninstall refused while instances use the module.
6. **Inheritance** (01 §2.4): the parent chain (refuse a missing parent, an unmet range, a cycle, depth > 8), and the effective manifest folded per 01 §2.4's table.
7. **Site lock** (D8): read and write `_source/_site/modules.lock`, with built-in rows recording `editor = "<version>"` (05 B20). A mismatch raises an install-prompt diagnostic showing the hash and source (T12.4).
8. **Aux files** (01 §2.6, M8): one segment; `.xml`, `.json` or `.txt`; reserved names refused.
9. **`crates/module-sdk`:** guest bindings, typed fields from the schema, `export_module!`, and a native `MockHost` for fast unit tests (01 §2.8). Document that `module test` in wasmtime is the authoritative test.
10. **Test modules** `tests/modules/`:
    - `t.echo`;
    - `t.child` (parent `t.echo`, delegates through `parent::render`);
    - `t.loop` (infinite loop, so it must hit the deadline);
    - `t.alloc` (grows memory past the limit);
    - `t.badimport` (imports an undeclared interface);
    - `t.badaux` (an aux name `../../.github/x.yml`);
    - `t.deep` (chain depth 9).

    `cargo xtask test-modules` builds and runs them.
11. **Host-function fixtures** (01 §3.6 item 2): the layout `tests/host/<interface>/<function>/<case>.{in,out}.json`, and a meta-test that enumerates the WIT and fails for any function with no fixture, except those in an explicit `PENDING_FUNCTIONS` list with the owning phase. Later phases must shrink that list to empty by phase 13.
12. **Determinism** (01 §3.6 item 4a–b):
    - render-core outputs of fresh instances are identical across repeated runs;
    - a CI matrix job (Linux x86-64, macOS aarch64, Windows) compares output hashes of a fixture corpus.

    Phase 13 extends this to whole-site tree ids; phase 15 adds jco.

## Security actions

**M9** (budgets), **M11** (`core.*` reservation, hash at every load), **M14** (wasmtime posture), **M8** (aux names). T4.1–T4.9 tests as listed.

## Acceptance criteria

- `cargo test -p module-host -p module-sdk --locked` passes.
- `cargo xtask test-modules` passes:
  - `t.loop` is interrupted within `deadline-ms` + 10%;
  - `t.alloc` gives `E-BUDGET-MEMORY` (or the documented trap diagnostic);
  - `t.badimport` is refused at install **and** fails to instantiate if it's forced;
  - `t.badaux` is refused;
  - `t.deep` gives an error diagnostic, not a trap.
- `cargo xtask check-imports` still reports 0 imports for render-core.
- The CI determinism job is green on three OSes (or the PR says which OS is pending, and its CI job).
- The host-fixture meta-test passes, with `PENDING_FUNCTIONS` listed.

## Documentation

- `docs/FEATURES.md`: "Module system" → `in progress`.
- `docs/features/modules.md`: create from the template with status "in progress". Cover the package format, capabilities, limits and inheritance, as built. The UI comes later.
- CHANGELOG: "Added: module host with per-call limits, capability-checked imports and one-way inheritance (requirements M2, M5, M6; SEC5)."

## Subagents

Use three subagents: `module-sdk` plus the test modules; package install and validation; and the determinism CI job. The linker and limits core stays with you.

## Wrap-up

PROGRESS.md `blocked` (🔒) or `in review`. Save the diff, run `security-reviewer`, and put its summary in the PR. **Stop at the 🔒 checkpoint** for the user's sign-off.
