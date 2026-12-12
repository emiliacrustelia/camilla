# Phase 11 · render-core: transclusion embeds and fragments

**Iteration:** 1 · **Depends on:** 08 · **Branch:** `phase/11-rc-transclusion` · **Plan mode:** optional
**Checkpoints:** none beyond PR review

## Goal

Same-site transclusion in render-core:

- anchors become fragments;
- `![](tx:ENTRY#ANCHOR)` embeds produce a build-time fallback copy with a hash and a page-relative source;
- source pages emit `fragments.json`;
- a missing source gives the TR2 message.

The runtime refresh script and the authoring UI come in phase 28.

## Read first

- TR1–TR6; requirement M1c.
- Spec §7.1 (anchors: kinds, coverage), §7.2 (transclusion embeds), §6.3 (worked example 3), §5.2 (`fragments` key).
- 01 §3.3 (transclusion), §2.6 (reserved host outputs), §3.5 (`transclusion.embed`).
- 04 T4.5, M7 (same-origin rule; the script is phase 28).

## Preconditions and checkpoints

None.

## Tasks

1. **Anchor coverage** (spec §7.1): range anchors and block anchors; IDs unique per entry; recorded in the SiteIndex with their part and gap range (01 §5.1 Anchor entity).
2. **Fragment profile** (01 §3.3): render an anchored range with no annotation wrappers, numbers or note links. Math passes through, citations become text, and an excerpt becomes its blockquote copy (spec §7.5 last line).
3. **`transclusion.embed(source, anchor)`** (WIT, 01 §4.1):
   - returns `<div class="tx" data-tx-src="<page-relative URL>" data-tx-anchor="…" data-tx-hash="sha256-…">COPY</div>` (TR5);
   - a missing entry or anchor returns the TR2 message markup plus `W-TX-MISSING`, visible in the editor too;
   - sources are entry IDs only, so they are same-site by construction (TR4).

   Remove it from `PENDING_FUNCTIONS` and add host fixtures.
4. **Body embeds** (spec §7.2): `![](tx:ENTRY#ANCHOR)` blocks rendered through `embed`. An annotation may cover an embed whole.
5. **`fragments.json`** host output for each page that has anchors: `{anchor: {hash, html}}`, with deterministic key order. `fragments.json` is a reserved name (01 §2.6).
6. **Inbound references** in the SiteIndex: which entries embed which `(entry, anchor)`. They feed the editor's warning before an anchor is renamed or deleted (TR6, phase 28), and `409` with the dependents on `move`/`delete` (01 §6.1, phase 14).
7. **Conformance:** take `fragments` out of `DEFERRED_KEYS`. **The table must now be empty.** Cases v28–v31 and v39 pass in full.

## Security actions

- Prepares for M7: `data-tx-src` is always page-relative and always points to an entry of this site. The `excerpt` and `svg` profiles strip `data-tx-*` (phase 09), so content can't forge an embed (T4.5).

## Acceptance criteria

- `cargo test -p render-core --test conformance --locked`: **all cases pass, and `DEFERRED_KEYS` is empty**.
- `cargo xtask conformance` (wasmtime) matches native.
- New tests:
  - the `fragments.json` shape;
  - a hash change when the source text changes;
  - the missing-source message and diagnostic;
  - inbound-reference queries.
- `cargo xtask ci` passes.

## Documentation

- `docs/FEATURES.md`: "Same-site transclusion and anchors" → `in progress`.
- `docs/features/transclusion.md`: create it (status in progress). Cover how fragments work at build time and what readers without JavaScript see (TR5). The runtime refresh and UI come in phase 28.
- CHANGELOG: "Added: same-site transclusion with build-time fallback copies (TR1, TR2, TR4–TR6)."

## Subagents

Not needed. The work is sequential and small.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Stop.
