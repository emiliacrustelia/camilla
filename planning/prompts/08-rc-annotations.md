# Phase 08 · render-core: annotations and anchors; conformance port

**Iteration:** 1 · **Depends on:** 07 · **Branch:** `phase/08-rc-annotations` · **Plan mode:** recommended
**Checkpoints:** none beyond PR review (spec draft 3 is approved, DEC-15)

## Goal

Implement the approved annotation spec (draft 2 in full, plus the draft-3 token layer) in render-core: tokens, positions, validation, numbering, segments, markup, the canonical serializer, the editor model, and the `editor` exports. Port the conformance suite to Rust, so the `.case` files become render-core's golden tests in both hosts.

## Read first

- Spec §0 (decisions), §1 (source syntax, all subsections), §2 (validation rules), §3.1–§3.5 (rendering model), §3.6 (focus markup contract: what render-core must emit; the script itself is phase 18), §3.8 (accessibility markup), §3.9 (noscript markup belonging to the entry), §4.6 (model JSON and the editor exports), §4.7 (RT1–RT4), §5 (conformance suite: §5.1, §5.2 case format, §5.6, §5.7, §5.8 porting), §7.1 (anchors), §7.7.
- DEC-8; DEC-14 D1, D3; DEC-15.
- 01 §3.1 (Annotations row), §3.5 (`editor` exports).
- 04 M9 (depth and annotation caps).

## Preconditions and checkpoints

- `python3 -I planning/design/annotation_ref/annref.py test` passes (94/94 at DEC-15). If the case count differs from the spec's statement, raise a CONFLICT.

## Tasks

1. **L2 tokens** (spec §1.4, §1.6, §7.1):
   - `[]{ann-start=ID}`, `[]{ann-end=ID}` and `[]{ann-esc}`;
   - anchors `[]{anchor-start=ID}`, `[]{anchor-end=ID}` and `[]{anchor-block=ID}`;
   - the canonical order at shared offsets (v30).

   Tokens are removed before Markdown parsing, and their positions are mapped onto gaps between atoms (spec §1.2, §1.7).
2. **Notes part** (spec §1.5): `[^ID]: …` definitions with the AN4 limited rich text (bold, italic, inline code, links, inline math). Images in notes are E-NOTE-CONTENT, which also blocks citations in notes.
3. **Validation** (spec §2): every E-, W- and N- rule for annotations and anchors, including E-MATH, E-CODE, E-ATOM, E-CROSS-PART, E-EMPTY, E-DISCONTIGUOUS and the pairing rules. The atom rules also cover the reserved-scheme image atoms (`cite:`, `tx:`, `ex:`), which are parsed here and rendered in phases 10–11 (E-EMBED-INLINE, E-EMBED-SYNTAX, E-EMBED-PART belong here).
4. **Numbering** (AN3, AN17): title, then subtitle, then body; by start position; ties go to the shorter span, then ID order.
5. **Segments and markup** (spec §3.1–§3.4): segments with `data-ann="a b"`; numbers at span ends (AN14); spans across blocks (AN13); pictures, display formulas and code blocks whole (AN8, AN16); math passed through intact in `.math` (DEC-7); the notes markup and order; the accessibility attributes (spec §3.8); the anchor-start segment boundary (spec §3.1, draft 3).
6. **Canonical serializer** (spec §1.9) and the **model JSON** (spec §4.6), with `numbers` derived; the data parts are kept verbatim.
7. **`editor` exports** (01 §3.5): `parse-entry`, `serialize-entry` (canonical; refuses invalid models with the spec §4.6 codes) and `render-preview`. Also the host functions `content.markdown`, `content.annotated` and `content.plain-text` (01 §4.1). Remove them from `PENDING_FUNCTIONS` and add host fixtures.
8. **Budgets** (M9): caps on nesting depth and annotations per entry, giving `E-BUDGET`.
9. **Conformance runner (Rust)** in `crates/render-core/tests/conformance/`:
   - Read `planning/design/annotation_ref/cases/*.case` **in place**. Never copy or edit them.
   - Parse the case format (spec §5.2): headers `name`, `covers`, `canonical`, `kind`, `source-file`, `style`; sections `source`, `coverage`, `canonical`, `expect`.
   - Assert every key: warnings, `numbers`, `markers`, `focus`, `segments`, `notes_html`, `notes_order`, `meta`, `anchors`, `html_has` and `html_lacks`; model cases (`m*`); exact error-code sets for invalid cases.
   - Also check automatically on every valid case: RT2 (canonical fixed point), RT3 (normalization), and the AN12 segment self-check (spec §3.1).
   - Keys implemented by later phases (`cites`, `citation_list`, `bibliography`, `excerpts` → phase 10; `fragments` → phase 11) go in a `DEFERRED_KEYS` table naming the phase. Nothing else may be skipped.
   - Print a coverage matrix comparable to the oracle's (spec §5.6).
   - Run it natively (`cargo test -p render-core --test conformance`) and against `render-core.wasm` in wasmtime (`cargo xtask conformance`). The two must agree byte for byte.
10. **Markdown beyond the checker's subset** (spec §5.7: lists, block quotes, tables, setext headings, indented code): render-core-only golden tests in `crates/render-core/tests/golden/markdown/`, including annotations that cross list items and quote blocks. Don't add cases to `planning/` (rule `planning-docs.md`).
11. **Fuzzing:** add `fuzz/` with a cargo-fuzz target for the L1, L2 and L3 parser. It runs nightly from phase 30; run it here locally for a short time if cargo-fuzz is installed (ask first).

## Security actions

- **M9:** depth and annotation caps, plus a quadratic-input corpus test that ends in the deadline or `E-BUDGET`.
- T4.6: the fuzz target exists.

## Acceptance criteria

- `cargo test -p render-core --test conformance --locked`: every case passes for every non-deferred key, and `DEFERRED_KEYS` holds only the keys listed above.
- `cargo xtask conformance` (wasmtime): the same result, and no differences from native.
- RT2 and RT3 hold on every valid case. The Markdown golden tests pass.
- The `spec-conformance` agent's report is attached to the PR.
- `cargo xtask check-imports` still reports 0. `cargo xtask ci` passes.

## Documentation

- `docs/FEATURES.md`: "Annotations and margin notes" → `in progress`.
- `docs/features/annotations.md`: create from the template (status in progress). Cover what the format supports (AN1–AN17), as built. Reader behaviour follows in phase 18, authoring in phase 19.
- CHANGELOG: "Added: annotation parsing, validation, numbering and canonical serialization in render-core (AN1–AN17, spec draft 3)."

## Subagents

1. One subagent writes the conformance runner and case parser alone, against the spec §5.2 format and the oracle's output, in parallel with your implementation work.
2. A second writes the Markdown golden tests.
3. Use `spec-conformance` at the end.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Run `security-reviewer` (render-core path). Stop.
