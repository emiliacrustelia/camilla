# Phase 16 · UI shell, tokens, navigator, preview pane

**Iteration:** 1 · **Depends on:** 15 · **Branch:** `phase/16-ui-shell` · **Plan mode:** recommended
**Checkpoints:** 🎨 Designs 1, 8, 11, 14 (start)

## Goal

Build the Vue 3 host UI that wraps every editor:

- the design-token pipeline from Figma Variables to CSS custom properties;
- the app shell (Design 8);
- the site and entry navigator with entry headers (Design 11);
- the preview pane with diagnostics (Design 14).

Everything is wired to the phase 14 API and the phase 15 preview.

## Read first

- 03 "Conventions used in every request", Designs **1**, **8**, **11**, **14**, and "How to hand designs over".
- research/module-editor-ui.md §3 (theming, the Figma-to-CSS pipeline).
- E1, E5, R4, A7; DEC-5; DEC-14 D2, D6, D9; DEC-15 (draft notes).
- 01 §1.1 (host UI), §5.1 (entry states, draft), §6.1–§6.4 (API, change feed, session), §7.
- 02 J3 (creating and editing; 412 conflict choices).
- 04 M3, M5 (token in a closure).
- `planning/figma/reports/01-*.md`, `08-*`, `11-*`, `14-*` (written at the checkpoint).
- `.claude/rules/ui-frontend.md`.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 1 8 11 14`. All four must be **complete**, or **usable with gaps** with the user's go-ahead recorded.
- Ask before adding packages: Vue 3, Vue Router, Pinia (only if needed), a DTCG token transformer (Style Dictionary or Terrazzo; pick one and say why), `eslint-plugin-vue`, and an axe-core Playwright integration for accessibility checks.

## Tasks

1. **Token pipeline** (Design 1, module-editor-ui §3):
   - get the Variables through the Figma MCP server (or from the export's `tokens.json`) as DTCG JSON, and commit it to `ui/tokens/source/`;
   - transform it into `ui/tokens/dist/site.css` (`--site-*`), `ed.css` (`--ed-*`) and TS constants;
   - semantic tokens only; names map one-to-one (`site/color/text` → `--site-color-text`);
   - Figma modes become `[data-theme]` selectors, **only if** a Dark mode exists in the file;
   - `cargo xtask tokens` regenerates them; CI checks the generated files are current.
2. **Host app `ui/host`:**
   - Vue 3 + Vite + TS;
   - boot flow (`/boot` swap);
   - the API client, with the session header token in a closure (M5);
   - the long-poll loop (`/changes`) with reset handling;
   - the entry store fed by snapshot deltas;
   - the worker bridge from phase 15.
3. **App shell** (Design 8): top bar (site name; Save button placeholder with its states, wired in phase 25; save status; account menu), left navigator, central editor area with an entry tab strip, resizable splitter (keyboard-operable), side panel, bottom status bar, toasts, dialogs, banners (server unreachable; signed out; **"Setup permissions still granted"** as a hook for phase 23), landmarks and a skip link. A command menu or keyboard overlay only if Design 8 includes it.
4. **Navigator and headers** (Design 11):
   - tree of folders and entries with a module icon and state badge (*unsaved*, *changed since live*, *in review*, *draft*; never "unpublished", 05 B6);
   - new-entry path editor with validation (R4: lowercase, unique, no leading `_`), and conflict when the path exists;
   - move and rename dialog with a references warning (409 with dependents from the API);
   - delete with an incoming-references warning; empty-site and search states;
   - entry header editor: title, subtitle, date, tags, `series`, `part`, free-form key/value rows, null fields shown empty (A7);
   - the **Draft switch** with the exact notes from 03 Design 11, including "Turning this on takes the page off the site at the next Save" for live entries (D9, DEC-15);
   - tree role with arrow-key navigation, and drag alternatives.
5. **Preview pane and diagnostics** (Design 14):
   - side-by-side preview frame (phase 15);
   - viewport switcher with the V7 widths (P6, width only, 01 §7.4);
   - reload; loading, stale and error states (module failed or over budget);
   - diagnostics list (severity, code, message, location link, jump to source) with live-region counts;
   - "No problems" empty state;
   - **server unreachable:** the preview still renders, and uncached images show placeholders (D6);
   - open the preview in a new tab only if Design 14 has it, and then through a `noopener` capability URL.
6. **Autosave and conflicts** (02 J3.3): a debounced `PUT` with `If-Match`; a 412 asks "mine, theirs, or merge against the `main` version" in a Design 8 dialog.
7. **Embed:** `cargo xtask dist-ui` builds `ui/host` and embeds it with rust-embed (01 §1.3). It is served under the M3 CSP, with no inline scripts.
8. **Tests:**
   - Vitest for the stores and the API client (header present on every call; token unreachable from `window`);
   - Playwright end-to-end against `site-editor serve` with fixture workspace `tests/sites/basic`: open, navigate, edit the header, toggle draft, see the preview update **without** an `/api` call, see diagnostics, and simulate the server going down;
   - axe checks on each screen;
   - the M3 test: inject `<img onerror>` into a module diagnostic and an entry title, and confirm nothing executes.

## Security actions

- **M3:** `vue/no-v-html` set to error; module strings rendered as text; CSP compliance; Trusted Types report-only.
- **M5 (part):** the token in a closure.

## Acceptance criteria

- `pnpm -r lint typecheck test` passes, and `pnpm --filter host test:e2e` passes in Chromium, Firefox and WebKit.
- `cargo xtask tokens` produces no diff. A grep finds no raw colour or px values in `ui/host/src/**/*.{vue,css,ts}`, apart from the token files (add this as a lint rule).
- `design-reviewer` reports for Designs 1, 8, 11 and 14: no **major** differences at the laptop, 1280 and 768 sizes.
- `cargo run -p site-editor -- open` shows the shell with a fixture workspace.

## Documentation

- `docs/features/editor-service.md`: add "Using the editor" (the shell, navigator, preview).
- `docs/features/entries-and-drafts.md`: create it (status in progress, or available if creating, moving, deleting, headers and drafts all work end to end). Cover paths (R4, `.md` files, DEC-15), headers (A7), entry states, and drafts (what stays local, and taking a live entry offline).
- `docs/features/live-preview.md`: viewport switcher and diagnostics.
- `docs/FEATURES.md`: update the rows.
- CHANGELOG: "Added: editor shell, site navigator, entry header editor with draft switch, and live preview pane with diagnostics (Designs 8, 11, 14)."

## Subagents

1. The token pipeline (independent).
2. The navigator and headers.
3. The preview pane and diagnostics.
4. Then `design-reviewer` per design.

The shell layout and API client stay with you.

## Wrap-up

PROGRESS.md `in review`. Open the PR with the design-review summaries. Stop. Next, phase 17 needs **Design 15**, and phase 18 needs **Designs 2–7**.
