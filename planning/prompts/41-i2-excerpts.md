# Phase 41 · Iteration 2: external excerpts

**Iteration:** 2 · **Depends on:** 32 · **Branch:** `phase/41-i2-excerpts` · **Plan mode:** recommended
**Checkpoints:** 🎨 Design 25 (start) · 🔒 at the end (TB9: fetching hostile content)

## Goal

Let authors excerpt passages from other websites into blog entries (EX1–EX4, EX6):

- a server fetch with a manual-paste fallback;
- text-quote selectors;
- sanitized copies;
- media copied only by explicit per-item choice;
- automatic attribution, and a reference added;
- a re-check of sources on Save and on demand ("check sources").

The storage format and rendering already exist (phase 10). This phase adds acquisition and the UI that DEC-15 deferred.

## Read first

- EX1–EX4, EX6 (§4.2 of REQUIREMENTS); DEC-15.
- Spec §7.5 (the excerpts part: fields, required, placement, attribution, media; "Status (DEC-15)"), §7.7 (the `embed{kind: "ex"}` node).
- 01 §1.2 (`excerpts` crate), §3.1 (`excerpt` sanitizer profile), §5.1 (Excerpt capture entity; status in `state/excerpts/`), §6.1 (`/excerpts/fetch`, `/excerpts/recheck`).
- 02 J5.2 (the EX3 re-check PROPOSAL: scope, budget, outcomes), §2.6 (never blocking).
- 05 S11, B14.
- 04 TB9 (T9.1–T9.4), M18, M6, RR7.
- 03 Design **25**, and Design 10's excerpt-results row.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 25`, and check that Design 10 has the excerpt-results row in the Save dialog. If not, ask.

## Tasks

1. **`crates/excerpts`:**
   - fetch through the phase 20 **safe fetcher** (M18);
   - parse HTML (html5ever) and locate the passage by the **text quote** (exact + prefix + suffix), with an element-ID fallback (EX2);
   - compute the text-position and structural-range selectors and the document metadata (title, canonical, DOI and citation tags) (EX6);
   - sanitize the copy with the `excerpt` profile **at ingestion** (EX4);
   - list the media elements for the per-item choice;
   - a manual-paste path (the author pastes HTML or text; it's sanitized the same way) for script-built or paywalled pages (EX2).
2. **Auto-reference** (EX1): create or reuse a `references` item from the metadata (CSL-JSON), and set the capture's `ref`.
3. **Media** (EX4): per item, **copy** (download through the safe fetcher into the entry's directory; the size and type checks of phase 13) or **omit**. Never hotlink.
4. **Re-check** (EX3; 02 J5.2):
   - on Save, re-check excerpts in the entries the Save changes (parallel, rate-limited per host, a 10 s budget, the rest queued for "check sources");
   - outcomes *changed* (a diff, with Update or Keep), *disappeared* (Keep or Remove) or *fetch error*;
   - **never blocks**; Update edits the entry before the commit;
   - status lives in `state/excerpts/` (05 B14), so re-checks never change the source;
   - the "check sources" action re-checks on demand.
5. **API:** `POST /api/v1/excerpts/fetch` and `/excerpts/recheck`, replacing the 501 stubs.
6. **UI** (Design 25, Design 10):
   - capture by URL and selection;
   - manual paste with a sanitization preview (rendered in the sandboxed preview frame, M3);
   - per-item media choice;
   - metadata fill-in;
   - the `embed` node in the editor;
   - re-check notifications with a diff view;
   - the Save dialog's excerpt-results row.

   Show the excerpt toolbar button in the blog editor (Design 12).
7. **Tests:**
   - fetch fixtures (stored offline);
   - the selector algorithm against W3C text-quote examples;
   - sanitization of hostile pages (the gadget corpus);
   - SSRF via redirects from an excerpt URL (M18);
   - gzip-bomb and huge-DOM caps (T9.2);
   - the re-check outcomes;
   - media copy and omit (no request to the source origin from the published page);
   - the conformance cases v36, v37 and v39 still pass.

## Security actions

**M18** (excerpt URLs and their redirects), **M6** (`excerpt` profile at ingestion), T9.1–T9.4. **RR7** documented (excerpts of paywalled pages go into a public repo).

## Acceptance criteria

- `cargo test -p excerpts -p api --locked` passes, including the SSRF suite and the hostile-page sanitization tests.
- The excerpt end-to-end tests pass in three engines.
- `design-reviewer` on Design 25: no major differences.
- `security-reviewer`: no High findings.

## Documentation

- `docs/features/excerpts.md` → available: capturing, pasting, media choices, attribution, "as of" dates, checking sources, copyright note (RR7).
- `docs/features/save-and-publish.md`: the excerpt results in the Save dialog.
- `docs/FEATURES.md` row. CHANGELOG.

## Subagents

1. The fetch, selectors and metadata.
2. The re-check.
3. The UI.

## Wrap-up

PROGRESS.md `blocked` (🔒). Open the PR. **Stop for 🔒 sign-off.**
