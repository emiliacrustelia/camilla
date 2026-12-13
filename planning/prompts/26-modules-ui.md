# Phase 26 · Module management and module authoring CLI

**Iteration:** 1 · **Depends on:** 17 · **Branch:** `phase/26-modules-ui` · **Plan mode:** recommended
**Checkpoints:** 🎨 Design 19 (start)

## Goal

Let the author see, install, link and remove modules, with their declared checks and waivers shown read-only (Design 19). Ship the module-authoring command line (`site-editor module new|build|pack|test|link`), so the author can write her own modules in Rust + TS/CSS (requirements M4, M5).

## Read first

- 03 Design **19**.
- S2, requirements M1–M7, P5; DEC-4, DEC-9; DEC-14 D8; SEC5.
- 01 §2.1 (manifest; install-time validation; read-only waivers except dev links), §2.2 (install, discovery, dev links, lock), §2.3, §2.5, §2.8 (authoring a user module: scaffold, build, pack, test, link).
- 02 J4 (installing a module).
- 04 M11, T12.3, T12.4, RR6.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 19`.

## Tasks

1. **Module management screen** (Design 19):
   - the installed list (name, type, version, parent, status, built-in or package);
   - module detail: manifest summary, fields, `requires-js` (requirement M7), `editor-api` version, inheritance chain (M5), slot contributions;
   - the **Checks tab**: baseline checks, added checks, and waivers with check, scope and stated reason. Non-waivable checks show as locked (blank screen, broken resources). Everything is **read-only**, except that dev-linked modules show an "edit in your module folder" hint and reload on change (05 B28);
   - states: enabled, error, incompatible, missing (needed by the lock), dev-linked, empty.
2. **Install flow** (02 J4, SEC5):
   - pick a `.sitemod`;
   - the validation summary (id, version, parent chain, `requires-js`, imports, header keys, contributions, checks and waivers with reasons);
   - **the author approves the import list** (capabilities);
   - install, precompile, transpile, and reload the worker;
   - for singleton or contributing modules (e.g. `core.feed`), offer to create the instance.

   Uninstalling is refused while instances use the module.
3. **Lockfile prompt** (D8, M11, T12.4): when `modules.lock` needs a module that isn't installed, or one with a mismatched hash, show the install prompt with version, sha256 and source. A lock change requires confirmation.
4. **Third-party notice** (RR6, SEC2): the install flow states that iteration 1 is for **modules you wrote yourself**, and that third-party modules aren't protected against malice yet. This copy comes from Design 19 if it's there; otherwise raise a PROPOSAL for the wording.
5. **CLI** (01 §2.8):
   - `module new <name> [--parent <id>]` scaffolds a Rust `cdylib` on `module-sdk`, a `ts/` directory (editor, libraries, check probes; the probe template detects touch with `(pointer: coarse)`, DEC-19) and a `module.toml`;
   - `module build`: `cargo build --target wasm32-unknown-unknown`, then wrap as a component in-process, run `describe` to write `schema.json`, and check imports ⊆ capabilities;
   - `module pack` makes the `.sitemod`;
   - `module test` runs golden fixtures in wasmtime against the real `render-core.wasm` with the manifest's budget (the authoritative test);
   - `module link <dir>` registers a watched build directory and hot-reloads it into open previews.

   The author brings Node and a bundler for `ts/`.
6. **Example module** `examples/modules/recipe/`, based on 01 §2.8 (parent `core.blog`; a waiver with a reason; a check probe; a custom widget). It's used in docs and CI (`module new` → `build` → `test` → `pack` → install in a fixture workspace).
7. **Tests:**
   - CLI integration tests (scaffold, build, test, pack, install) in CI on Linux; macOS and Windows in phase 30;
   - the UI end-to-end: install, approve imports, view checks (read-only), dev-link reload, missing-module prompt;
   - a tampered `.sitemod` is refused (M11).

## Security actions

**M11** (now part: hash at every load, `core.*` reserved, lock changes confirmed), T12.3 and T12.4 notes, RR6 messaging.

## Acceptance criteria

- `cargo test -p site-editor -p module-host --locked` passes, including the CLI integration tests.
- `pnpm -r test` passes, and the module-management end-to-end tests pass in three engines.
- The example module builds, tests, packs and installs in CI.
- `design-reviewer` on Design 19: no major differences.

## Documentation

- `docs/features/modules.md` → **available**. Cover installing, approving capabilities, inheritance, limits, checks and waivers, the lockfile, and the third-party caution.
- `docs/features/module-authoring.md` → **available**. This must be a real tutorial, built and checked against the example module: scaffold, fields, renderer, delegating to a parent, editor options (generated, widgets, custom), libraries, `requires-js`, check probes, waivers with reasons, `module test`, `module link`, packing.
- `docs/FEATURES.md` rows. CHANGELOG: "Added: module management screen and module authoring commands (new, build, pack, test, link) (S2, requirements M1–M7, DEC-4)."

## Subagents

1. The CLI and the example module.
2. The management UI.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Run `security-reviewer` (module-host and api paths). Stop.
