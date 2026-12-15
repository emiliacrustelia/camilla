# Phase 10 · render-core: references, citations (CSL, APA groups), excerpt storage

**Iteration:** 1 · **Depends on:** 08, 09, 01 (S14) · **Branch:** `phase/10-rc-citations` · **Plan mode:** recommended
**Checkpoints:** none beyond PR review

## Goal

Render citations and bibliographies from each entry's `references` part with Hayagriva and the official CSL styles. This covers Chicago b-numbers and **merged APA groups** (DEC-15), and the `excerpts` storage format: read, validate and render stored captures. External-excerpt acquisition (fetching, selectors, re-check, editor UI) is **iteration 2** (DEC-15, phase 41).

## Read first

- Spec §7.3 (citations: syntax, style, numbering N-CITE, **adjacent citations N-CITE-GROUP**, markup table, pop-up markup, DOM order), §7.4 (`references` part), §7.5 (`excerpts` part: fields, required fields, placement, attribution, media; "Status (DEC-15)"), §2 (E-REF-*, E-EX-*, W-REF-UNUSED, W-EX-UNUSED, N-CITE, N-CITE-GROUP), §6.3 (worked example 3).
- B1, B4, B5, B6; EX1–EX6 (storage only); DEC-15.
- 01 §3.1 (Citations row), §5.2 (references per entry).
- `planning/spikes/S14-hayagriva-csl.md`.

## Preconditions and checkpoints

- 🧪 S14 accepted, which gives the Hayagriva mapping and cluster approach.
- The spec defines N-CITE-GROUP with cases v40–v43. If those cases are missing from `planning/design/annotation_ref/cases/`, stop (CONFLICT: the planning docs aren't synced).

## Tasks

1. **`references` part** (spec §7.4): parse the TOML form of CSL-JSON, validate it (E-REF-SYNTAX), report unused references (W-REF-UNUSED) and missing keys (E-REF-MISSING). Map it to Hayagriva input (S14).
2. **Style** (B4): `citation-style = "chicago" | "apa"` in site config, never per entry. Use the bundled official CSL styles (APA 7, Chicago notes-bibliography).
3. **Chicago** (B5, N-CITE):
   - b-numbers in body order, separate from annotation numbers;
   - the same key **and** the same locator reuse a b-number; a new locator gets a new one;
   - the first note is full, later ones short;
   - the marker, the "Citations" list (05 B31) and the bibliography markup exactly as the spec §7.3 table;
   - without JS, a marker is a link to its endnote.
4. **APA** (B6):
   - in-text "(Author, Year, locator)" markers per the table;
   - **adjacent groups** (spec §7.3 "Adjacent citations", N-CITE-GROUP): adjacency is decided by the four conditions (same block; only whitespace between; the same inline element path and annotation cover set; no range-anchor boundary between);
   - a group renders as **one parenthetical** through a CSL citation cluster (the style decides order and collapsing), with per-member markup and pop-up targets as the spec defines;
   - Chicago keeps one b-number per member, with the whitespace kept.
5. **Formatted text.** CSL output replaces the checker's stand-in strings (spec §5.8, §7.3). In the conformance runner, `cites`, `citation_list` (keys, locators, b-numbers, note form) and `bibliography` (order) are compared **structurally**; exact formatted strings are checked by render-core's own CSL golden tests (`crates/render-core/tests/golden/csl/`), built from the CSL test-suite fixtures that cover our two styles. Take `cites`, `citation_list` and `bibliography` out of `DEFERRED_KEYS`.
6. **Host function** `content.bibliography` and the `refs` parameter of `content.markdown`/`content.annotated` (01 §4.1). Add host fixtures, and shrink `PENDING_FUNCTIONS`.
7. **`excerpts` part** (spec §7.5, storage only):
   - parse;
   - required fields (E-EX-SYNTAX);
   - a media item for every `img`/`video`/`audio`/`source` (E-EX-MEDIA);
   - `html` must already pass the `excerpt` profile (E-EX-UNSAFE, using phase 09's `assert_policy`);
   - `ref` must name an item in `references` (E-REF-MISSING, case e44);
   - placement `![](ex:ID)` alone in a body paragraph (E-EMBED-INLINE, E-EX-MISSING), and W-EX-UNUSED.
8. **Render stored excerpts** (spec §7.5 markup):
   - the `figure.ex` with a `blockquote`;
   - automatic attribution: the text-fragment link `#:~:text=` built and percent-encoded exactly as specified; the title, else the URL; the archive link; the "as of" date as the UTC date part in `<time>`;
   - media `copy` rewritten to the local file (added to the copy plan in phase 13), and `omit` replaced by the `ex-omitted` span;
   - **never hotlink** (v36).

   Take `excerpts` out of `DEFERRED_KEYS`. **Not in this phase (DEC-15 → phase 41):** fetching, selector capture, sanitizing new captures at ingestion, re-checks, the `state/excerpts/` status, and any editor UI.
9. Make worked example 3 (`v39`) pass in full, apart from `fragments` (phase 11).

## Security actions

- 04 M6 use: E-EX-UNSAFE relies on `assert_policy(excerpt)`.
- T8.6: no hotlinked media, enforced by tests v36 and v39.

## Acceptance criteria

- `cargo test -p render-core --test conformance --locked`: every case passes, with `DEFERRED_KEYS` = {`fragments`} only. Cases v32–v37, v39 (except fragments), v40–v43 and v45 (DEC-23: the `reftext-KEY` ids) pass in both styles where they apply.
- `cargo test -p render-core --test csl --locked` passes (CSL golden tests).
- `cargo xtask conformance` (wasmtime) matches native. `cargo xtask check-imports` = 0 (Hayagriva inside the component).
- The `spec-conformance` report is attached.

## Documentation

- `docs/FEATURES.md`: "Citations and references" → `in progress`.
- `docs/features/citations.md`: create it. Cover the citation syntax as written by the editor; APA vs Chicago output; b-number reuse; merged APA groups; the bibliography. Note that the reader pop-ups come in phase 18 and the authoring UI in phase 20.
- CHANGELOG: "Added: citations and bibliographies in APA and Chicago notes-bibliography, with merged adjacent APA citations (B4–B6, DEC-15)." and "Added: render stored external excerpts; acquiring excerpts is planned for 0.2 (EX storage, DEC-15)."

## Subagents

1. One subagent writes the CSL golden tests from the CSL test-suite fixtures.
2. One builds excerpt-storage parsing and rendering (spec §7.5).
3. You build the citations core and N-CITE-GROUP.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Stop.
