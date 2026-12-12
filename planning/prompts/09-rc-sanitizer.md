# Phase 09 · render-core: one sanitizer with profiles

**Iteration:** 1 · **Depends on:** 06 · **Branch:** `phase/09-rc-sanitizer` · **Plan mode:** optional
**Checkpoints:** 🔒 at the end

## Goal

Build the single sanitizer, `sanitize(html, profile)`, with the `module`, `excerpt` and `svg` profiles, the reserved runtime vocabulary, and the validating final pass (`assert_policy`, E-POLICY). It's applied where bytes enter (DEC-14 technical choice, 05 S6). This phase can run in parallel with 07 and 08.

## Read first

- 01 §3.1 (Sanitizer row), §3.2 step 1 and step 7, §3.4 (uploaded SVG).
- 04 M6 (profiles in detail), T4.4, T4.5, T8.3, T8.7.
- EX4; SEC5; spec §7.5 (E-EX-UNSAFE: the `excerpt` profile's policy check).
- 05 S6, B10.

## Preconditions and checkpoints

- Ask before adding crates (`html5ever`, `ammonia` or an equivalent). The library must:
  - build for `wasm32-unknown-unknown` with **no imports**;
  - be at a version with RUSTSEC-2025-0071 fixed (check the advisory database).

## Tasks

1. **The API** in render-core: `sanitize(html, Profile) -> Html` and `assert_policy(html, Profile) -> Result<(), Diagnostic>` (E-POLICY if sanitizing would change anything).
2. **Base allowlist:** standard elements, ARIA attributes, and `data-*` only where the profile allows. Never `script`, `style`, `on*` attributes, `iframe`, `object`, `embed`, `javascript:` or `data:` URLs except `data:` images where the policy allows. URL attributes are limited to http(s), mailto and page-relative URLs.
3. **Profiles** (04 M6):
   - `module` (module output at the host boundary): allows the custom elements the manifest declares in `custom-elements`. In iteration 1 it **allows** the reserved runtime vocabulary, because module output embeds render-core's annotation markup (SEC5, 05 B10). Document the Pre-3P change: host markup moves to placeholders, and `module` strips the vocabulary too.
   - `excerpt`: no custom elements, `svg`, `math`, forms, `id`/`name` or `data-*`. Media only from local copies. http(s) and mailto links only. Strips the reserved vocabulary.
   - `svg` (uploads): a safe SVG subset, with no scripts, event handlers, `foreignObject` or external references. Strips the reserved vocabulary. Captured SVG is refused outright.
4. **Reserved runtime vocabulary:** `data-tx-*`, `data-ann*`, `data-requires-js`, `data-field`, the classes `tx`, `ann-*` and `math`. The list lives in one constant, shared with the page runtime's docs.
5. **Idempotence:** `sanitize(sanitize(x)) == sanitize(x)` for every profile.
6. **Gadget corpus** `crates/render-core/tests/sanitizer/` covering:
   - mXSS via SVG/MathML namespace confusion;
   - `<noscript>` and `<template>` parsing differentials;
   - DOM clobbering via `id`/`name` (T8.7);
   - the `tx` script gadget (T4.5: `<div class="tx" data-tx-src="https://evil/…">`);
   - entity and encoding tricks;
   - nested `javascript:` URLs.
7. **Reparse differential:** a Playwright test that loads each sanitized output with `DOMParser` in Chromium, Firefox and WebKit, re-serializes it, and checks the parse tree's element and attribute sets match render-core's view. Put it in `tests/sanitizer-differential/` (a small Node project, outside `ui/` until phase 15; ask before installing Playwright if it isn't present). If no browsers are available here, mark it as a CI job for phase 30.
8. **Fuzz target** `fuzz/sanitize_<profile>`, asserting idempotence and the policy invariant.

## Security actions

**M6** (adopted; build the verification): profiles, reserved vocabulary, gadget corpus, idempotence, reparse differential. T4.4, T4.5, T8.3, T8.7.

## Acceptance criteria

- `cargo test -p render-core --test sanitizer --locked` passes. Every gadget is neutralized by every profile it applies to.
- The idempotence property test passes (≥ 10,000 generated cases).
- The reparse differential passes in three engines, or is recorded as the CI job pending phase 30.
- `cargo xtask check-imports` still reports 0.

## Documentation

- CHANGELOG (Security): "Added: one HTML sanitizer with module, excerpt and SVG profiles (04 M6, EX4)."
- No feature doc. A sanitizer section goes in `docs/features/modules.md` under "Security notes".

## Subagents

One subagent builds the gadget corpus and the reparse differential, while you build the sanitizer.

## Wrap-up

PROGRESS.md `blocked` (🔒). Run `security-reviewer`. Open the PR with its summary. **Stop for 🔒 sign-off.**
