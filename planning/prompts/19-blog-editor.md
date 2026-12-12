# Phase 19 · Blog editor (Tiptap) and annotation authoring

**Iteration:** 1 · **Depends on:** 17, 18, 02 (S03, S11) · **Branch:** `phase/19-blog-editor` · **Plan mode:** recommended
**Checkpoints:** 🎨 Designs 12, 13 (start)

## Goal

Build the `core.blog` editor element: Tiptap (DEC-6) inside the module-editor contract, loading and saving **only through render-core.wasm** (DEC-8), with math, pictures and code, plus annotation authoring with crossing and nested spans and the notes panel. Citation insertion arrives in phase 20, anchors and transclusion in phase 28. Excerpts are iteration 2 (DEC-15).

## Read first

- 03 Designs **12** and **13**.
- B1, B2, AN1–AN5, AN7, AN8, AN12–AN17; DEC-6, DEC-7, DEC-8; DEC-14 D10; DEC-15.
- Spec §4.1–§4.7 (schema, annotation mark, node marks, notes section, invariants I1–I5, loading and saving, RT1–RT4), §7.7 (draft-3 nodes).
- research/rich-text-editors.md (Tiptap); research/module-editor-ui.md §2.
- `planning/spikes/S03-tiptap-shadow-dom.md`, `S11-katex-pin.md`.
- 01 §3.5 (`editor` exports), §7.2–§7.3 (worker).
- 02 J3 (media warnings, autosave).

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 12 13`. Note: Design 12's toolbar includes citation, transclusion and excerpt buttons. Build **citation** in phase 20 and **transclusion** in phase 28. The **excerpt** button isn't built in iteration 1 (DEC-15); tell the user it will be hidden.
- 🧪 S03's verdict decides the hosting: a shadow root or a light-DOM custom element. Follow the decision in the Checkpoint log.
- Ask before adding the Tiptap packages (versions pinned per S03 and S11).

## Tasks

1. **`modules/core.blog/editor/`**: the custom element `core-blog-editor` (prefixed tag), following `editor-api` v1, mounting Tiptap with the S03 set-up.
2. **Schema** (spec §4.1, §4.3):
   - title, subtitle and body;
   - paragraphs, headings, lists, blockquote, links, inline code, code block with language, image (block), inline math and block math (Mathematics extension, KaTeX pinned per S11);
   - the `annotation{id}` mark (`excludes: ""`, `inclusive: false`) and node marks on block atoms.
3. **Notes section** (spec §4.4): notes keyed by ID, edited as limited rich text (AN4) in the notes panel, rendered in the margin (AN7).
4. **Invariants** (spec §4.5): an `appendTransaction` plugin enforcing I1–I5:
   - `annotate(range)` snaps outward over code and formulas, with the hint from Design 13;
   - `setExtent(id, range)`;
   - `removeAnnotation(id)`;
   - copies get fresh IDs.
5. **Load and save through render-core** (spec §4.6, DEC-8):
   - the editor calls `parse-entry`, `serialize-entry` and `render-preview` on the worker's render-core instance (01 §3.5);
   - a thin TS adapter maps the model JSON to and from Tiptap JSON, and knows no syntax;
   - **RT4:** a source with errors never loads into the WYSIWYG view; show the **raw-source view** with diagnostics instead (Design 13: orphan notes appear only there);
   - autosave goes through `module-change` → host → `PUT` (phase 16).
6. **Annotation authoring UI** (Design 13):
   - the "Add note" bubble on a selection;
   - the notes panel (ordered by number; long list; empty state "No notes yet");
   - the note editor;
   - span highlights (single, crossing, nested, over a picture or formula), with the number at the end;
   - span-end handles plus **keyboard** resizing;
   - delete with confirmation and an undo toast;
   - a focus preview that reuses `ann-focus.js` logic in the editor;
   - out-of-order numbering allowed (AN14), with no reordering of notes;
   - live-region announcements.
7. **Media** (Design 12, D10, DEC-15): picture insert with alt text; the large-file warning; the location/camera warning with **Strip** and **Keep** (calls the strip endpoint). Images are block pictures only (spec A3).
8. **Math** (Design 12): inline math popover with live KaTeX preview and an error underline; display math editing; arrow keys into and out of atoms; atomic selection.
9. **Round-trip tests** (spec §4.7):
   - **RT1** property tests: generate editor documents satisfying I1–I4, run `fromPM` → `serialize-entry` → `parse-entry` → `toPM`, and check equality modulo the allowed differences;
   - **RT2** on every canonical `.case` source (opening and saving gives byte-identical output);
   - **RT3** on the non-canonical cases;
   - **RT4** on every invalid case (the raw view is shown, nothing is repaired).

   Run them in Playwright in Chromium, Firefox and WebKit.
10. **Editor-level checks:** crossing spans (v02), three-way overlap (v14), a span over a picture (v06), a span over inline code (v18), a selection starting inside a formula snaps outward, and typing at span edges doesn't extend the span (`inclusive: false`).

## Security actions

- 04 M5 compliance (the editor uses only `services`, and its tags are prefixed).
- Pasted HTML is converted through the schema (Tiptap) and never inserted raw. Notes render as text plus allowed marks only.

## Acceptance criteria

- `pnpm --filter core-blog-editor test` passes, and `test:e2e` passes in three engines, including RT1–RT4.
- `cargo xtask conformance` is unchanged (still all green).
- `design-reviewer` for Designs 12 and 13 (laptop, tablet; the notes drawer below 1024 px): no major differences.
- A manual scenario is recorded in the PR: create an entry, add three annotations (crossing and nested), add a formula and a picture with GPS data → Strip; the preview updates live; reopening the entry gives an identical source.

## Documentation

- `docs/features/blog-editor.md`: create it. Cover writing, formatting, math, pictures (warnings and Strip), code, raw-source view, autosave and conflicts.
- `docs/features/annotations.md`: the authoring section. If reading (phase 18) and authoring are both complete, set the feature to **available**.
- `docs/features/math.md`: the editing section.
- `docs/features/media.md`: the editor warnings.
- `docs/FEATURES.md` rows. CHANGELOG: "Added: blog editor with annotations, notes panel, math, pictures and code; entries load and save through render-core (B1, B2, AN1–AN17, DEC-6, DEC-8)."

## Subagents

1. The schema, invariants and adapter, with RT tests.
2. The annotation authoring UI (Design 13).
3. Math and media UI (Design 12).

Coordinate on the schema first. Use `isolation: worktree` if their files overlap.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Stop. Next: phase 20 needs **Design 18**.
