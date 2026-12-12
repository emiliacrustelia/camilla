# Phase 21 · Default SPA module and WYSIWYG editor

**Iteration:** 1 · **Depends on:** 17 · **Branch:** `phase/21-default-spa` · **Plan mode:** recommended
**Checkpoints:** 🎨 Designs 16, 17 (start)

## Goal

Ship `core.spa`, the site's front page (S1, W1): hero, layout-based content area, and "how to reach me" footer. It works fully **without JavaScript** and is enhanced when scripts run (DEC-14 D7). Build its WYSIWYG editor (D3). Also add the seed root entry that setup creates.

## Read first

- 03 Designs **16** and **17**.
- S1, D1, D2, D3, W1, requirement M7, A5 (no JS-requiring contributions on non-JS pages); DEC-14 D7.
- 01 §2.7 (`core.spa` row), §5.2 (parts `hero`, `layout` (JSON), `footer`), §3.2 step 2 (dropped contributions).
- 02 J2 (building the site from the default SPA), J1.5.7 (first Save of the seed).
- `.claude/rules/page-runtime.md`, `ui-frontend.md`.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 16 17`. Design 16 must include the **no-JS frames**.

## Tasks

1. **`modules/core.spa`** (built-in, own semver):
   - manifest with `requires-js = false` (D7), libraries `spa-hero`, `spa-layout` and `spa-footer` (D2), capabilities, and the parts `hero`, `layout` and `footer`;
   - renderer: hero (heading, tagline, graphic slot with a static fallback), layout grid and blocks (1-, 2-, 3-column and mixed), project cards, contact footer (text links, never icon-only), site navigation;
   - every element is usable as static HTML.
2. **Libraries** (Design 16 interactions): the hero animation, layout interactions and footer interaction as progressive enhancement. Each has a no-JS equivalent or is decorative, respects `prefers-reduced-motion`, writes DOM text-only (M7), and adds no layout shift (DEC-12).
3. **WYSIWYG editor** `core-spa-editor` (Design 17):
   - hero editing (fields, graphic choice);
   - layout editor (add, move, resize and delete blocks; column controls; block palette; insert-here marker);
   - footer contact editor;
   - drag **and keyboard** moves with live announcements;
   - undo and redo through `services.history`;
   - an empty layout state.

   Use `ek-layout-controls` and the kit widgets.
4. **Seed entry** (W1, 02 J1.5.7): a function in `engine` that writes `_source/index.md` (`module = "core.spa@1"`, minimal hero and footer) and `_source/_site/config.toml` with defaults. Setup (phase 23) calls it, and tests use it. Don't add a new CLI subcommand for it: 01 §1.2 lists the CLI, so a new subcommand would be a PROPOSAL for the user.
5. **Site fixture** `tests/sites/spa/`: the full page, plus a page with a JS-requiring test contribution that must be **dropped** with a warning (A5).
6. **Tests:**
   - Playwright with **JavaScript disabled**: hero, layout and footer readable and usable; no notice; no hidden content (Design 16 no-JS frames);
   - with JS enabled: the enhancements run;
   - reduced motion respected;
   - editor end-to-end: build a page, reorder blocks by keyboard, undo, preview at V7 widths.

## Security actions

**M7** for the SPA libraries (text-only DOM). A5 containment (the dropped-contribution warning).

## Acceptance criteria

- `cargo test -p engine --locked` passes, with the SPA fixtures byte-for-byte.
- `pnpm -r test` passes, and the SPA end-to-end tests (JS on and off) pass in three engines.
- `design-reviewer` on Design 16 (all of V7, including the no-JS frames) and Design 17 (laptop, tablet): no major differences.

## Documentation

- `docs/features/default-spa.md`: create it (status available, if complete). Cover the hero, layout and footer; editing; what visitors without JavaScript see.
- `docs/features/noscript.md`: the SPA behaviour (works without JS, D7).
- `docs/FEATURES.md` rows. CHANGELOG: "Added: default single-page site module with hero, layout and contact footer, usable without JavaScript, and its WYSIWYG editor (S1, D1–D3, W1, DEC-14 D7)."

## Subagents

1. The renderer and libraries (published side, Design 16).
2. The editor (Design 17).

## Wrap-up

PROGRESS.md `in review`. Open the PR. Run `security-reviewer` (page-runtime path). Stop.
