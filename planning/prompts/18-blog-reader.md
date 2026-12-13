# Phase 18 · Blog reader: `core.blog` renderer and page runtime

**Iteration:** 1 · **Depends on:** 13, 16 · **Branch:** `phase/18-blog-reader` · **Plan mode:** recommended
**Checkpoints:** 🎨 Designs 2, 3, 4, 5, 6, 7 (start)

## Goal

Ship the built-in `core.blog` module's renderer, and the published-site reader experience:

- the margin notes and notes list;
- annotation focus and dimming;
- the narrow-screen behaviour;
- math, pictures and code;
- citation pop-ups (including merged APA groups);
- the noscript notice.

Each part is built from the Figma designs and checked in three browser engines.

## Read first

- 03 Designs **2, 3, 4, 5, 6, 7** (and Design 1 tokens).
- B1, B3, B5, B6, AN7, AN9–AN20; requirement M7; DEC-7; DEC-15.
- Spec §3.1–§3.10 (rendering model, focus script §3.6, narrow screens §3.7, accessibility §3.8, noscript §3.9, repaint §3.10), §7.3 (markup and `cite-popup.js`, including groups).
- 01 §2.7 (`core.blog` row), §2.1 (manifest), §3.2.
- `planning/design/annotation_ref/ann-focus.js`, `cite-popup.js` and `browser_check.mjs` (the reference implementations: 74 browser checks at DEC-15).
- `planning/spikes/S11-katex-pin.md`.
- 04 M7, M16, T8.1, T8.4.
- `.claude/rules/page-runtime.md`.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 2 3 4 5 6 7`. Interactions in Designs 3, 4 and 6 must have prototype flows or notes.

## Tasks

1. **`modules/core.blog`** (built-in; `id = "core.blog"`, its own semver starting at 1.0.0):
   - manifest: `requires-js = true` (AN20), `format = "blog-entry/1"`, capabilities `content`, `site`, `assets`, `transclusion`, `diagnostics`, libraries, header fields;
   - renderer: `content.annotated` → header, body, notes, citations list, bibliography; `page.head` from the header (title, description, image) and `plain-summary` (spec §3.9 meta);
   - built in wasmtime with `module-sdk`;
   - `cargo xtask dist` packs the built-ins as `.sitemod` files embedded in the binary, installed read-only (01 §1.3).
2. **`ui/page-runtime`:**
   - `ann-focus.js`: a port of the reference (spec §3.6) as an ES module. Click or tap only, never hover (AN10); focus from a number (AN11); overlap (AN12); everything outside the span dims, including the title and subtitle, while the notes list stays undimmed; cleared by Escape or a click elsewhere (AN18); out-of-order numbers (AN14); narrow screens scroll to the note (AN19, spec §3.7).
   - `cite-popup.js`: a port of spec §7.3, including **merged APA groups** (a pop-up per member, keyboard reachable, DEC-15). Hover, tap and focus open it; Escape and a tap elsewhere close it; the page never scrolls.
   - KaTeX bootstrap: the pinned version (S11), vendored with checksums, options `trust: false`, `maxExpand: 1000`, `maxSize`, `strict` (M16), rendering early, with space reserved (spec §3.10, DEC-7).
   - All DOM writes are text-only or cloned nodes (M7). The scripts are content-hashed into `shared/rt/`.
3. **Reader CSS** from Designs 2–7, using only `--site-*` tokens (`ui/page-runtime/css/` or `modules/core.blog/lib/`, wherever the library model puts it, 01 §2.1 `[[libraries]]`):
   - the margin column and its collapse point (Design 2);
   - lit and dimmed states plus markers (Design 3);
   - the notes list and back-links (Design 4);
   - math, figures, code and scroll containers (Design 5);
   - citation markers, pop-up placement from `--cite-x`/`--cite-y`, the "Citations" list and the bibliography (Design 6);
   - the noscript notice (Design 7);
   - `font: inherit` on `button`, `input`, `select` and `textarea`: WebKit's 11 px default otherwise trips check 6 (DEC-19, spike S08).
4. **Site fixture** `tests/sites/blog/`: the spec's worked examples 1 and 3 as entries, a long entry with 12 notes, wide formulas, code, pictures, and both citation styles (two site variants).
5. **Port `browser_check.mjs`:** `ui/page-runtime/tests/conformance.spec.ts` runs the same 74 assertions against **pages built by render-core** (not by `annref.py page`), in Chromium, Firefox and WebKit. Wire the command `pnpm --filter page-runtime test:conformance`.
6. **Hostile-input tests** (M7): crafted endnote content and bibliography entries can't inject markup through the pop-up.
7. **No-JS test:** with JS disabled, the notice shows and the article is hidden; with JS on, the notice never appears; if the scripts fail to load, the article stays readable (spec §3.9).
8. **Preview parity:** the same pages render in the editor preview (phase 15 frame), and the runtime works inside the sandboxed frame.

## Security actions

**M7** (text-only DOM; meta CSP honoured: no inline script), **M16** (pinned KaTeX, options, checksums, the macro corpus test), **T8.1** and **T8.4** tests.

## Acceptance criteria

- `pnpm --filter page-runtime test:conformance` passes 74/74 (or the current oracle count) in **each** of the three engines.
- `cargo test -p engine --locked` passes, with the blog fixtures byte-for-byte.
- `design-reviewer` for Designs 2–7 at all V7 viewports: no major differences.
- The KaTeX macro corpus renders within budget, and the pinned version matches the editor's (S11).
- The `spec-conformance` report is attached (oracle, Rust, browser).

## Documentation

- `docs/features/annotations.md`: reader behaviour (focus, narrow screens) → mark it **available** for reading if the reader is complete. Authoring follows in phase 19, so the feature row stays `in progress`.
- `docs/features/math.md`: create it (KaTeX, pinned version, what readers see while it loads and without JS).
- `docs/features/citations.md`: reader pop-ups, the Citations list, the bibliography.
- `docs/features/noscript.md`: the blog entry behaviour.
- `docs/FEATURES.md` rows. CHANGELOG: "Added: blog reader with margin notes, annotation focus, citation pop-ups (including merged APA groups), math and noscript notice (AN7–AN20, B3, B5, B6, DEC-7, DEC-15)."

## Subagents

1. `ann-focus.js` and notes (Designs 2, 3, 4).
2. `cite-popup.js` and citations (Design 6).
3. Math, code and pictures with KaTeX (Design 5) and noscript (Design 7).
4. The browser conformance port.

You build the module and the fixture site.

## Wrap-up

PROGRESS.md `in review`. Run `security-reviewer` (page-runtime path). Open the PR. Stop. Next: phase 19 needs **Designs 12 and 13**; phase 22 (harness) can start now.
