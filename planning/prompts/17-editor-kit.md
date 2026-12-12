# Phase 17 · Module editor widget kit and editor-api

**Iteration:** 1 · **Depends on:** 16 · **Branch:** `phase/17-editor-kit` · **Plan mode:** recommended
**Checkpoints:** 🎨 Design 15 (start)

## Goal

Build `@site/editor-kit`, the Lit custom elements every module editor uses, together with the `editor-api` v1 contract, the instance-scoped `services` handle, and the Vue `<ModuleEditorHost>`. Generated, mixed and custom editors are all first-class (DEC-4).

## Read first

- 03 Design **15** (and Design 1 tokens).
- research/module-editor-ui.md §1–§6 (contract, events, lifecycle, theming, kit, iframes, pitfalls).
- Requirement M1a; DEC-4, DEC-5; DEC-14 D10.
- 01 §1.1 (module editors), §2.1 (`[editor]` manifest section), §2.4 (inheritance of editor elements), §4.3 (the editor runs in the host realm in v1).
- 04 M5, T2.1–T2.4.
- `planning/figma/reports/15-*.md`.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 15` (complete, or the go-ahead recorded).
- Ask before adding Lit.

## Tasks

1. **`ui/editor-kit`**, Lit elements styled only with `--ed-*` tokens and shared through one constructable stylesheet (`adoptedStyleSheets`):
   - `ek-text-field` (single and multi-line, hint, error);
   - `ek-markdown-field` (with annotation and math hooks, completed by phase 19);
   - `ek-media-picker`, with the **large-file** and **location/camera data** warnings and the **Strip** action (D10, DEC-15), which calls `/entries/{id}/assets/{name}/strip-metadata`;
   - `ek-reference-picker`;
   - `ek-layout-controls`;
   - `ek-form` (schema-driven: field wrapper with label, help, error and required);
   - select, checkbox, radio, switch, number, list/repeater (add, remove, reorder by keyboard and drag), toolbar, dialog, toast, tabs, disclosure;
   - a colour field only if Design 15 includes it.

   Each element has the states from Design 15: standard, empty, loading, error, read-only, invalid, dirty, warning. Expose the `::part()` names `control`, `label`, `hint` and `error`, as the frame notes document.
2. **`editor-api` v1** (module-editor-ui §2):
   - properties `schema`, `value` (an immutable snapshot), `readonly`, `locale`, `colorScheme`, `services`;
   - events `module-change` (path and value, or a JSON patch), `module-validity`, `module-dirty`, `module-ready` and `module-error`, all `bubbles` and `composed`;
   - methods `focusField`, `validate` and `flush`;
   - lifecycle tolerant of moves.

   Publish `custom-elements.json` and the TypeScript types.
3. **`services`** (module-editor-ui §4, M5):
   - promise-based and versioned;
   - `assets.upload/list`, `media.pick`, `site.query` (read-only A2), `site.resolveFragment`, `history.group/undo/redo` (the host owns the undo stack), `notify.toast`, `render.preview(value)` (through the worker), `log`;
   - **instance-scoped**, capability-scoped by the manifest, and every value `structuredClone`d;
   - postMessage-serializable, so a future frame shim works.
4. **`<ModuleEditorHost>`** (Vue):
   - mounts the effective editor element: the module's own, the parent's, or the generated `<ek-form>` (01 §2.4);
   - one-way data flow (`module-change` → host store → worker `apply-delta` → `value` pushed back);
   - error boundary showing a fallback on `module-error` (SEC5);
   - modes `generated`, `generated+widgets` and `custom` (DEC-4);
   - refuses an unsupported `editor-api`.
5. **Tag policy:** a module's custom-element tags must carry its id prefix, and `ek-*` is reserved. Check it at install (module-host) and at define time (host).
6. **Fixture modules:**
   - `tests/modules/t.form` (all field kinds, generated form);
   - `t.widgets` (generated plus one custom widget);
   - `t.custom` (a custom element using only kit widgets);
   - `t.child-editor` (subclasses its parent's element, M5).
7. **Tests:**
   - Vitest per widget (states, a11y attributes, `label-for`, `described-by`);
   - Playwright: forms for the fixture modules render, edit, validate and undo;
   - **M5 test:** a test module that tries `fetch('/api/v1/publish')` and reads `window` for the token; both fail;
   - a test that `services` returns clones (mutating them doesn't affect host state, T2.2).

## Security actions

**M5** (now part): token in a closure, instance-scoped and cloned `services`, prefixed tags, serializable messages. **T2.2** and **T2.4** tests.

## Acceptance criteria

- `pnpm -r lint typecheck test` passes, and `pnpm --filter editor-kit test:e2e` passes in three engines.
- The M5 tests pass.
- `design-reviewer` on Design 15: no major differences, with the form width tested from 360 to 1280 px.
- No raw style values in `ui/editor-kit` (lint).

## Documentation

- `docs/features/module-authoring.md`: create it (status in progress). Cover how a module's editor works: generated forms from the manifest schema, custom widgets, custom elements, the `editor-api` contract, `services`, theming with `--ed-*` tokens and `::part()`. Command-line authoring comes in phase 26.
- `docs/FEATURES.md`: "Writing your own module" → `in progress`.
- CHANGELOG: "Added: editor widget kit and module editor contract (editor-api 1) with generated, mixed and custom editors (requirement M1a, DEC-4)."

## Subagents

Widgets split well: three subagents (fields; pickers and media; containers and feedback). You build the contract, `services` and the host.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Run `security-reviewer` (ui/host paths). Stop.
