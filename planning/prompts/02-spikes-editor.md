# Phase 02 · Spikes: Tiptap in shadow DOM, annotation marks, KaTeX pin

**Iteration:** 0 (spikes) · **Depends on:** 00 · **Branch:** `phase/02-spikes-editor` · **Plan mode:** recommended
**Checkpoints:** 🧪 at the end (the results may change DEC-6 or the editor mapping, spec §4)

## Goal

Test S03 (Tiptap inside a shadow root, with the annotation model) and S11 (one pinned KaTeX version for the editor and the site) before the blog editor (phase 19) and the reader (phase 18) depend on them.

## Read first

- 00-overview "Early spikes" #3, #11.
- DEC-5, DEC-6, DEC-7.
- research/rich-text-editors.md (Tiptap section, "Open points / caveats").
- research/module-editor-ui.md §1, §6 (shadow DOM pitfalls).
- Spec §4.1–§4.7 (editor mapping, invariants I1–I5, round trip RT1–RT4), §7.7 (draft-3 editor mapping), §3.5 (KaTeX).
- 04 M16, T8.4.

## Preconditions and checkpoints

- Network installs (Tiptap core and extensions, including `@tiptap/extension-mathematics`, Lit, KaTeX, Playwright browsers, Vite) need the user's OK. Ask once, with the list.
- Code goes in `spikes/02-editor/` (its own pnpm project, outside the future `ui/` workspace).

## Tasks

1. **S03a: shadow DOM.**
   - Mount Tiptap inside a Lit custom element with an open shadow root.
   - In Chromium, Firefox and WebKit (Playwright), check: typing, selection across marks, selection via `getComposedRanges` (DEC-5), IME composition (Chromium at least), clipboard paste of rich text, undo/redo, and focus moving in and out of the editor.
   - Note any engine where the selection is wrong.
2. **S03b: annotation model** (spec §4.2–§4.5, §7.7).
   - Implement the `annotation{id}` mark (`excludes: ""`, `inclusive: false`) and node marks on image, blockMath and codeBlock.
   - Implement an `appendTransaction` plugin prototype for I1–I5, including snapping outward over inline code and formulas (I5).
   - Load hand-written Tiptap fixtures equivalent to cases `v02_crossing_ab`, `v03_nesting`, `v14_three_way_overlap`, `v18_cover_inline_code`, `v24_worked_example_1` and `v39_worked_example_3`.
   - For each, check that the editor's cover sets per text run match the oracle's segments: `python3 -I planning/design/annotation_ref/annref.py check <file>` gives `segments` and `focus`.
3. **S03c: adapter half of RT1.** Write a TypeScript adapter between the spec §4.6 model JSON and Tiptap JSON. Show `toPM(fromPM(D)) = D` for the fixtures, allowing only the differences RT1 permits. The render-core half (`parse-entry`/`serialize-entry` in wasm) is tested again in phase 19.
4. **S03d: draft-3 nodes** (spec §7.7): the `anchor` mark and block attribute, the inline atom `citation{key, locator}`, and the block atom `embed{kind}`. Show they coexist with annotation marks.
5. **S11: KaTeX pin.**
   - Choose one KaTeX version, at least 0.16.10 (M16), that satisfies `@tiptap/extension-mathematics`'s peer range.
   - Render a corpus of TeX (spec examples, plus the CVE-2024-28243/-28244 macro corpus) with the options `trust: false`, `maxExpand: 1000`, `maxSize`, `strict`, both through Tiptap's extension and through a plain page script.
   - Compare the HTML output byte for byte. Confirm the macro corpus stays within budget.
   - Measure the layout shift of a page with display math when KaTeX loads late (DEC-12 #1, #16).
6. Reports: `S03-tiptap-shadow-dom` and `S11-katex-pin`, with the `spike-report` skill.

## Security actions

None to implement. Record the KaTeX version and options for M16.

## Acceptance criteria

- Two reports with verdicts and evidence. A Playwright run in all three engines is recorded (command plus a results table).
- The cover-set comparison with the oracle passes for every listed fixture, or each difference is explained.
- Nothing under `crates/` or `ui/` changed.

## Documentation

`planning/spikes/README.md` rows S03 and S11. No feature docs.

## Subagents

S03 and S11 are independent. Use two subagents.

## Wrap-up

PROGRESS.md `blocked` (🧪 S03/S11). Open the PR. **Stop.** If S03 fails in an engine, DEC-6 is "tentative" and the user decides. Options to put to them: drop the shadow root for the blog editor (a light-DOM custom element), use ProseMirror directly, or keep Tiptap with an engine-specific workaround.
