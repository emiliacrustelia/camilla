# Phase 28 · Transclusion authoring and runtime refresh

**Iteration:** 1 · **Depends on:** 19, 11 · **Branch:** `phase/28-transclusion-ui` · **Plan mode:** recommended
**Checkpoints:** 🎨 Design 21 (start)

## Goal

Complete same-site transclusion (TR1–TR6):

- anchor placement in the blog editor;
- the transclusion picker and the embed node, with status;
- anchor rename and delete warnings;
- the published runtime `tx-refresh.js`, which refreshes fragments in the reader's browser (same-origin only), keeps the build-time copy on network errors, and shows the missing-content message.

External excerpts are **iteration 2** (DEC-15): don't build their UI.

## Read first

- 03 Design **21** (published and editor frames).
- Requirement M1c; TR1–TR6; DEC-15.
- Spec §7.1 (anchors), §7.2 (embeds), §7.7 (the `anchor` mark and block attribute; the `embed` node).
- 01 §3.3 (transclusion, including the `tx-refresh.js` behaviour), §6.1 (move and delete 409s).
- 02 §4.3 criterion 16 (`blog-render-complete`: fragments fill reserved space).
- 04 M7, T4.5, T8.1.
- `.claude/rules/page-runtime.md`.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 21`.

## Tasks

1. **Anchor authoring** (spec §7.7, Design 21):
   - the `anchor{id}` mark for ranges (`excludes: ""`, `inclusive: false`; I2 and I5 apply) and the `anchor` attribute on block nodes;
   - anchor markers with ID labels;
   - creating and renaming anchors (IDs unique per entry);
   - the serializer writes the canonical tokens through render-core (DEC-8).
2. **Rename and delete warnings** (TR6): using the SiteIndex's inbound references (phase 11), warn before renaming or deleting an anchor that other pages use, and list them. Entry move and delete show the API's 409 dependents (phase 16 dialog).
3. **Transclusion picker** (Design 21): site tree, then page, then anchor list with a preview. It inserts the `embed{kind: "tx", entry, anchor}` block atom (§7.7). The embed node in the editor shows its status: valid, missing or stale. **Missing** shows the TR2 message in the editor too.
4. **`tx-refresh.js`** (`ui/page-runtime`; 01 §3.3, TR1, TR3, TR5):
   - resolve `data-tx-src` against `location` and **refuse any other origin** (04 M7);
   - fetch each source's `fragments.json` once, through the HTTP cache;
   - swap the copy only if `data-tx-hash` differs, parsing the fragment HTML with `DOMParser` into an inert document and adopting the nodes (never `innerHTML` on the live DOM);
   - a 404 or a missing anchor shows the TR2 message (with a link to the source page);
   - a network error keeps the copy;
   - no layout shift: the reserved space follows Design 21's update flash, and focus never moves.
5. **Preview profile:** `tx-refresh.js` stays off in the preview (01 §7.5), and the editor shows its own status instead.
6. **Fixtures and tests:**
   - `tests/sites/transclusion/` (a source with range and block anchors; an embedding page; a deleted anchor; a changed source);
   - Playwright in three engines: copy shown at first paint; swap on a hash change; no swap on equal hashes; TR2 message on a 404 or missing anchor; copy kept on a network error; JS off shows the copy (TR5);
   - **hostile tests** (M7): a `fragments.json` holding script and event handlers stays inert (it's sanitized at build, and adoption must not execute it); a `data-tx-src` pointing to another origin is refused;
   - probe 16 passes with a perturbed `fragments.json`.

## Security actions

**M7** (same-origin refresh, no `innerHTML`), **T4.5** (content can't forge `data-tx-*`: phase 09's profiles), **T8.1**.

## Acceptance criteria

- `pnpm --filter page-runtime test` passes, including the transclusion tests in three engines.
- `pnpm --filter core-blog-editor test:e2e` passes: anchor and embed authoring, and the RT1–RT4 tests extended with anchors and embeds.
- `cargo xtask conformance` is still all green.
- `design-reviewer` on Design 21 (reader V7; editor laptop and tablet): no major differences.

## Documentation

- `docs/features/transclusion.md` → **available**: placing anchors, embedding fragments, what readers see (first paint, updates, missing content), renaming and deleting anchors.
- `docs/features/blog-editor.md`: the anchors and embed section.
- `docs/FEATURES.md` row. CHANGELOG: "Added: transclusion authoring (anchors, picker) and in-browser refresh of same-site fragments (requirement M1c, TR1–TR6)."

## Subagents

1. Editor anchors and the picker.
2. `tx-refresh.js` with its tests.

## Wrap-up

PROGRESS.md `in review`. Run `security-reviewer` (page-runtime path). Open the PR. Stop.
