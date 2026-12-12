# Phase 15 · Preview worker and sandboxed frame; `ui/` workspace

**Iteration:** 1 · **Depends on:** 14 · **Branch:** `phase/15-preview` · **Plan mode:** recommended
**Checkpoints:** 🔒 at the end (TB3 review: preview containment)

## Goal

Set up the `ui/` pnpm workspace with the supply-chain policies. Make local previews render in the browser with no server round trips (E5, DEC-10): a Web Worker runs the **same** `render-core.wasm` and module components through jco glue, and a sandboxed, opaque-origin frame shows the result over a `MessageChannel`. No styled UI yet (Design 14 comes in phase 16).

## Read first

- E5; DEC-10; DEC-14 D1, D6.
- 01 §1.3 (transpile with `js-component-bindgen`), §3.5 (two hosts), §4.3 (one budget in both hosts), §6.2, §7.1–§7.5 (worker, frame, parity, preview output profile).
- 04 M4, M21, T3.1–T3.6.
- `planning/spikes/S05-jco-determinism.md`.
- `.claude/rules/ui-frontend.md`, `module-host-wasm.md`.

## Preconditions and checkpoints

- Ask before creating the pnpm workspace and installing packages (Vite, TypeScript, Vitest, Playwright, `@bytecodealliance/jco` if S05 used it; `js-component-bindgen` comes as a Rust crate in xtask).

## Tasks

1. **`ui/` workspace** (M21):
   - `pnpm-workspace.yaml` with the packages `host`, `editor-kit`, `preview-worker`, `page-runtime` and `site-checks` (empty shells where unused);
   - `.npmrc` / `pnpm-workspace.yaml` settings: `allowBuilds` allowlist with `strictDepBuilds`, `minimumReleaseAge` ≥ 1 day, `blockExoticSubdeps`, `trustPolicy: no-downgrade`, frozen lockfile in CI;
   - TypeScript strict and ESLint;
   - add `npm` for `/ui` to `.github/dependabot.yml`, with a cooldown.
2. **Transpile** (01 §1.3): `cargo xtask transpile` runs `js-component-bindgen` (sync instantiation, no WASI) on `render-core.wasm` and on each module component at install, producing glue plus core wasm under `modules/<id>/<ver>/browser/` and the embedded render-core glue.
3. **`/preview/bundle`** returns the real URLs:
   - render-core glue and core wasm;
   - module glue, core wasm, editor script and libraries;
   - the page runtime and KaTeX (pinned per S11);
   - the snapshot `rev`;
   - the capability prefix.
4. **`ui/preview-worker`** (01 §7.1–§7.3):
   - compile everything in parallel with `compileStreaming`;
   - one long-lived render-core instance holding the snapshot (`snapshot.load`);
   - local edits arrive as `apply-delta`, debounced (~100 ms) and generation-numbered (stale results dropped);
   - external changes arrive as change-feed deltas; a `rev` gap or `{reset}` reloads the snapshot;
   - module instances are fresh for each top-level call, with `parent` wired to the parent instance and calls bracketed with `enter-call`/`exit-call`;
   - output is `{html, diagnostics, numbers}`.
5. **Budget** (01 §4.3, T3.6): a watchdog with the manifest's `deadline-ms` terminates and respawns the worker, with cached modules and snapshot and with respawn backoff. Check memory size after each call (`E-BUDGET-MEMORY`).
6. **Frame** (01 §7.4, M4):
   - `/p/{cap}/frame.html` bootstrap with its CSP, embedded `<iframe sandbox="allow-scripts">` (opaque origin);
   - the host and frame set up a `MessageChannel` with a nonce handshake, never `"*"`;
   - a second `load` re-creates the frame; links open in a `noopener` tab;
   - inbound messages are checked against a schema and `event.source`;
   - the frame writes the HTML into its document, so libraries, KaTeX and the runtime run as they would on the site;
   - media load through cached capability URLs (D6), and new uploads show as blob URLs.
7. **Preview output profile** (01 §7.5): capability URLs instead of page-relative ones, `data-field` attributes, `tx-refresh.js` off, drafts visible. This is a render-core profile flag; the bytes of the code stay identical.
8. **Click-to-edit plumbing:** the frame posts `focus-field` over the channel; the host checks the source and passes it on.
9. **jco determinism smoke** (01 §3.6 4c): a subset of site fixtures and conformance cases rendered in the worker in Chromium, Firefox and WebKit (Playwright) must match wasmtime byte for byte after URL-profile normalization. Add it as a CI job.
10. **Minimal dev page** (unstyled, test-only, not shipped): `ui/preview-worker/dev/index.html` mounts the worker and frame for the Playwright tests.

## Security actions

**M4 (verification):**

- a Playwright test that opens a `/p/` SVG and a pre-flight build page **top-level**: they run with origin `"null"`, and their API calls fail;
- after a link click inside the frame, no further message is delivered;
- no `postMessage(…, "*")` anywhere (a lint rule or grep test).

**M21:** pnpm policies in place; an unapproved build script fails the install (test it with a dummy package if practical, or document it).

## Acceptance criteria

- `pnpm -r lint`, `pnpm -r typecheck` and `pnpm -r test` pass.
- `pnpm --filter preview-worker test:e2e` (Playwright, three engines) passes the M4 tests and a render round trip.
- The jco determinism smoke matches wasmtime for every fixture in the subset.
- An edit-to-render latency measurement is recorded in the PR (target: renders without any server request; check with Playwright request interception that no `/api` call happens during edits, E5).

## Documentation

- `docs/FEATURES.md`: "Live preview" → `in progress`.
- `docs/features/live-preview.md`: create it (status in progress). Cover that previews render locally with no server round trips, what needs the server (opening, saving, media not yet cached), and time budgets.
- CHANGELOG: "Added: in-browser preview using the same render-core.wasm as the site build (E5, DEC-10, DEC-14 D1)."

## Subagents

Use three subagents: the workspace and M21 policies; xtask transpile and `/preview/bundle`; and the jco determinism CI. The worker and the frame protocol stay with you.

## Wrap-up

PROGRESS.md `blocked` (🔒). Run `security-reviewer`. Open the PR. **Stop for 🔒 sign-off.** Remind the user that phase 16 needs **Designs 1, 8, 11 and 14** (🎨).
