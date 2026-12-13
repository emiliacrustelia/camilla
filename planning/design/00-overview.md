# Design package overview (2026-12-11)

Status: **decisions D1–D18 taken (DEC-14, all recommendations accepted); resolution pass applied to 01–04.** **Spec draft 3 is approved (DEC-15).**

| Doc | What it covers | Status |
|---|---|---|
| [01-system-architecture.md](01-system-architecture.md) | Crates and packaging; module system and manifest; `render-core` (one `render-core.wasm` for server and browser); the WIT host API; data model; editor service API (long-poll change feed); preview and local pre-flight runner; Iteration 2 section for composites | Revised in the resolution pass; DEC-15 applied (`.md` suffix and per-entry references decided; excerpt service parts iteration 2). Open: spikes |
| [02-edit-render-publish-and-github.md](02-edit-render-publish-and-github.md) | User journeys; full-rebuild pipeline; one fresh commit per Save; local pre-flight; Discard and 30-day recovery; permission step-down and re-request; what's stored in GitHub; the `site-checks` and `site-deploy` workflows with a lockfile; rulesets; DevSecOps | Revised in the resolution pass; DEC-15 applied (excerpt re-check iteration 2; confirmed Push anyway). Open: spikes |
| [03-figma-design-requests.md](03-figma-design-requests.md) | 27 numbered Figma design requests: 23 for iteration 1, 3 for iteration 2 (composites 23–24, excerpts 25), 1 later | Revised in the resolution pass (Design 10 rewritten, Design 27 new) |
| [04-stride-threat-model.md](04-stride-threat-model.md) | STRIDE assessment: 68 iteration 1 threats (76 with the iteration 2 ones) across 14 trust boundaries, **3 High / 28 Medium / 37 Low** in iteration 1 (8 excerpt threats tagged iteration 2); actions M1–M21 (6 adopted by DEC-14, 1 reduced, 14 open) | Revised in the resolution pass; counts and top 10 recomputed |
| [05-simplifications.md](05-simplifications.md) | Simplifications ranked by leverage, plus 36 cross-document inconsistencies with proposed resolutions | Applied by the resolution pass, except B30 (resolved differently, PROPOSAL), B33 excerpts half (S11 undecided) and B34 (needs the user) |
| [06-fact-check.md](06-fact-check.md) | Independent check of 56 external claims (41 confirmed, 8 partly, 1 incorrect, 6 unverifiable); corrections applied to 01, 02 and 04 | Unchanged |
| [annotation-syntax.md](annotation-syntax.md) | Approved annotation spec (draft 3) | **Approved (DEC-15):** anchors (TR6), image-form citations, per-entry `references`/`excerpts` parts, editor-API names |

**Top risks after the resolution pass** (04 §3): T3.2 (a `/p/` resource opened top-level runs at the editor's origin), T5.1 (token leaks), T12.2 (compromised npm package), T2.2 (buggy module editor corrupts host state), T3.1 (draft HTML posted to a navigated preview frame).

## Decided since (DEC-15, 2026-12-11)

- Spec draft 3 approved: citations `![locator](cite:key)`, references per entry, adjacent APA citations merge.
- External excerpts (EX1–EX6) are iteration 2; iteration 1 still parses and validates the `excerpts` part per the spec.
- Entry files are `_source/path/to/entry.md`. Draft-only media stay local; a live entry marked draft goes offline at the next save.
- Image width/height, lazy loading and large-file warnings confirmed. A confirmed "Push anyway" follows local pre-flight findings.

## Decisions (DEC-14, 2026-12-11: all recommendations accepted)

**Architecture (01, 05)**
- D1. **Decided:** `render-core` runs as WASM on the server too (wasmtime); one artifact everywhere; no native build or native-vs-WASM golden tests; a determinism test stays (01 §3.5–3.6).
- D2. **Decided:** Vue 3 for the host UI (01 §1.1).
- D3. **Decided and approved (DEC-15):** annotation spec draft 3 (anchors, citation markers, references/excerpts parts), checker cases first.
- D4. **Decided:** composite modules deferred to iteration 2 (01 §10, 03 Designs 23–24, 04 §5.5).
- D5. **Decided:** full rebuild on every Save; incremental builds only once measured as slow (02 §2.2).
- D6. **Decided:** preview media from the local server through cached URLs (01 §7.4).
- D7. **Decided:** the default portfolio page works without JavaScript (01 §2.7, 03 Design 16).
- D8. **Decided:** the repo stores a module lockfile, not packages (01 §2.2).

**Privacy and publishing (04, 02, 05)**
- D9. **Decided:** `draft` entries never leave the machine; R3 narrowed (01 §5.1, 02 §2.3).
- D10. **Decided:** warn about photo location/camera metadata and offer a lossless strip; R7 amended (01 §3.4, 02 J3). *DEC-19 (2026-12-13): lossless in all four formats, HEIC included; the strip is field-level (spike S12).*
- D11. **Decided:** failed saves visible in the PR are accepted; responsive checks also run locally before pushing (01 §7.6, 02 J5, 04 RR2). *DEC-19 (2026-12-13): the local blocking set is confirmed (spike S08).*
- D12. **Decided:** each Save is one fresh commit, force-pushed with lease to the save branch; amends DEC-13 step 3 (02 §2.4).
- D13. **Decided:** Discard also reverts local edits, recoverable for 30 days (02 J6).

**GitHub permissions and CI (02, 04)**
- D14. **Decided:** Administration, Workflows, Pages and Repository creation dropped after setup and requested again when needed; amends DEC-2/R5 (02 J7, 03 Design 27, 04 M13). *Amended by DEC-18 (2026-12-12): Repository creation is no longer requested at all (spike S01).*
- D15. **Decided:** Actions: read for failed-check screenshots (02 §4.5).
- D16. **Decided:** every page checked on every Save while the site is small (02 §4.2).
- D17. **Decided:** Dependabot does not update editor-owned workflow files; the editor updates its templates (02 §4.8–4.9).
- D18. **Decided:** no CI rebuild check in iteration 1; hash verification only (02 §3.3).

## Technical choices (accepted with DEC-14)
- git2 for all git work.
- Page-relative URLs everywhere.
- Slot contributions declared in the module manifest.
- One sanitizer with profiles, applied where content enters; the final pass validates only.
- Security-release update check on by default; other update notices opt-in.
- Workflow lockfile (`.github/workflows/actions.lock`) shipped with each template; the publish job has timeouts ending in "couldn't complete".
- **Status updates: long-polling** (`GET /api/v1/changes`), not SSE (decided in the resolution pass; 01 §6.3).

## Still to decide (user)
Nothing from this list is open: DEC-15 settled excerpt scope, the `.md` suffix, references storage and spec draft 3 approval.

## Early spikes (iteration 0)
1. Creating a personal repo with a GitHub App user token and the Repository creation permission; fallback is manual creation.
2. App manifest flow with a localhost return address.
3. Tiptap inside shadow DOM, plus the Markdown/annotation round trip through `render-core.wasm`.
4. wasmtime: forwarding module imports to the `render-core.wasm` instance in another Store, and parent calls across Stores.
5. jco vs wasmtime on identical bytes (determinism smoke test in three engines).
6. Auto-merge after a writer's force-push to the save branch.
7. Actions: read is enough to download the check artifacts (screenshots).
8. Local pre-flight probes in a sandboxed frame: which criteria agree with CI closely enough to block.
9. Attesting the Pages artifact (path and action).
10. Measuring layout shift and jank in Firefox and WebKit (Chromium is native).
11. KaTeX rendering and the pinned-version match between editor and site.
12. Lossless removal of location/camera metadata for JPEG, PNG, WebP and HEIC.

## Next steps
1. Fold DEC-14's consequences into REQUIREMENTS and ARCHITECTURE_NOTES where the resolution pass recommends it (DEC-1 restatement, DEC-13 draft store and Discard, A5 slot names).

## Revision 2026-12-11 (resolution pass)

- D1–D18 marked as decided (DEC-14) with pointers to where each is applied; technical choices marked accepted; long-polling recorded as decided.
- Doc table gained a Status column: 01–04 revised; 03 now has 27 requests (24 iteration 1, 2 iteration 2, 1 later); 04 counts are 3 High / 29 Medium / 44 Low with the new top 5; 05's open items named.
- "Still to decide" lists what DEC-14 left open (S11, B34, B30, draft-3 approval). Spikes updated for D1, D11, D12, D15 and D10.

## Revision 2026-12-11 (DEC-15)

- Added "Decided since (DEC-15)"; spec status set to approved; "Still to decide" cleared; counts for 03 (23/3/1) and 04 (3 / 28 / 37) updated.

## Revision 2026-12-12 (DEC-18)

- D14 note: Repository creation is no longer requested (spike S01). Early spikes 1, 2, 6, 7 and 9, and S16, are reported in `planning/spikes/` (phase 03).

## Revision 2026-12-13 (DEC-19)

- D10 and D11 notes: the metadata strip is lossless in all four formats and field-level (S12); the local blocking set holds (S08). Early spikes 8, 10 and 12, and S17, are reported in `planning/spikes/` (phase 04).
