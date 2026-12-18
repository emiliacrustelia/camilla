# 05 · Simplifications and cross-document consistency

Status: design review, 2026-12-11. Reviews 01, 02, 03, 04 and the approved annotation spec (draft 2) against REQUIREMENTS and DEC-1…13. Every simplification below is a **PROPOSAL**. "Sign-off" means that a requirement, a binding decision or the approved spec would change. No other doc was edited.

---

## Part A · Simplifications, ranked by leverage

| # | Simplification | Rec. | Sign-off |
|---|---|---|---|
| S1 | render-core runs as WASM on the server too | adopt | yes (DEC-1 restatement) |
| S2 | Full rebuild on every Save; postpone incremental builds | adopt | no |
| S3 | Contributions declared in the manifest, not a WASM export | adopt | no |
| S4 | Defer composite modules to iteration 2 | adopt if agreed | yes (scope) |
| S5 | One source of truth for module and build metadata | adopt | no |
| S6 | One sanitizer, applied at ingestion; final pass only validates | adopt | no |
| S7 | The workspace is the draft store | adopt | confirm DEC-13 wording |
| S8 | Each Save is one fresh commit on `origin/main`, force-pushed with lease | adopt | no |
| S9 | Long-poll change feed instead of SSE | adopt | no |
| S10 | Smallest draft-3 amendment; one embed node | consider | yes (spec) |
| S11 | Defer excerpt fetch and re-check | consider | yes (EX2, EX3) |
| S12 | Fold overlapping 02/04 controls | adopt | no |
| S13 | One git library (git2) | adopt | no |
| S14 | Fewer crates | consider | no |
| S15 | One UI framework (Lit) | consider | user's 01 Q1 |
| R1 | Build the site in the browser | reject | — |
| R2 | Fewer engines per save, full matrix on a schedule | reject | would need P8 |
| R3 | One workflow file | reject | — |

### S1 · render-core as WASM on the server too
- **Change:** `module-host` runs the worker's `render-core.wasm` component in wasmtime and forwards module imports to its exports. The server loads the SiteIndex through `snapshot.load`, as the browser does, and `engine` keeps only I/O (Store, media copy plan, git tree). The native rlib stays for `cargo test` and `MockHost` and is never shipped. research/wasm-modules.md §3 already names this as the fallback for drift.
- **Removes:** the drift between native and WASM builds; the second way of building the SiteIndex (01 §3.5); most of the byte-parity matrix (native, Node and three browsers; 01 §3.6, 02 §5.1), which shrinks to a smoke suite on identical bytes; the parity sentinel (01 §3.6.5).
- **Cost and risk:** slower than native, but still seconds for a personal site. A spike is needed for forwarding between Stores in wasmtime (the same spike as 01 §4.4 rule 2). Debugging is harder, so tests use the rlib.
- **Touches:** DEC-1 (the restatement says render-core is built natively and to WASM, with golden tests against both), DEC-8, DEC-10, E5; spec §5.8.
- **04:** T4.6 drops to Low, because render-core's loops now run under epoch deadlines and `StoreLimits`, so M9 shrinks to depth and annotation caps. T4.2 narrows: render-core has no file-system access on either side, and only the host executes the copy plan (M8).

### S2 · Full rebuild on every Save
- **Change:** `engine::build` renders every instance on each Save. The CI affected set (02 §4.2) still comes from HTML diffs.
- **Removes:** the dirty set, seven kinds of reverse edge, early cutoff, `cache/build/`, the worker's `deps`, the "incremental == full" test (02 §2.2), and 01 §4.3's "keeps the last good page", which contradicts "any E- blocks the push" (01 §8).
- **Cost:** build time, estimated at 2–4 s for 200 entries (to be measured); media are reused git blobs. Reintroduce incremental builds past about 10 s.
- **Touches:** 02 §2.2; 01 §1.2 `engine`, §3.3.
- **04:** removes the risk of stale output reaching the site (SEC5). Nothing new.

### S3 · Declarative contributions
- **Change:** `[[contributions]]` in `module.toml`: `slot`, `item` (`head-link` | `link`), `href = "{instance}/feed.xml"`, `label`, `icon`, `target`, `order`, `requires-js`. render-core expands one set per contributing instance. This is A5's own design note ("a module's manifest declares contributions").
- **Removes:** the `contributor` interface, the `contributing-module` world, the `contribute` stage, 01 §4.4 rule 4, a module call in the worker on every snapshot revision, and the "contributions changed" edge.
- **Cost:** contributions can't depend on site data in v1. None are planned, and A5 already limits v1 to items that render-core renders.
- **Touches:** A4, A5; 01 §2.1, §2.5, §2.7, §4.1.
- **04:** contributions become data, so A5 containment holds by construction.

### S4 · Defer composites
- **Change:** iteration 1 ships tags, `series`, `part`, typed properties and stable IDs (A6a–d), but not `core.multipart` or `core.minibook`. 03 already marks Designs 23–24 LATER.
- **Removes:** `organizer`, `org-write`, `composite-module`, `PATCH /org`, the two-phase build, `member-main`, memoization in the worker, site-unique annotation IDs (B32).
- **Cost:** M3's examples wait. A later `site:module@0.2` adds them as a minor version.
- **Touches:** M3, A6, A7. **04:** T4.10 disappears.

### S5 · One source of truth for metadata
- **Change:** (a) The field schema becomes JSON Schema 2020-12 plus `x-` keywords, with `schema.json` as the only copy: `describe()` and its equality check go, and module-sdk generates typed fields from the file. (b) Capabilities come from the component's imports; `[capabilities] imports` goes. (c) Exemptions live only in the plan; `data-check-exempt` goes. (d) `check-plan.json` folds into `build.json` `pages[*]`. (e) Excerpts are stored as W3C Web Annotation JSON, as EX6 already implies.
- **Removes:** four pairs of copies that must agree, one WIT function and one repo file. Validators come off the shelf (Rust `jsonschema`, ajv) for DEC-4 forms.
- **Cost:** JSON Schema is verbose. Widget mapping is needed anyway.
- **Touches:** M1c, DEC-4, P5, EX6; 01 §2.1, §4.1; 02 §3.3, §4.4.
- **04:** (c) removes a T4.5 gadget outright, and (b) removes a mismatch between manifest and binary.

### S6 · One sanitizer
- **Change:** render-core's `sanitize(html, profile)`, with the profiles `module`, `excerpt` and `svg` (04 M6), runs where bytes enter. That means excerpt capture and SVG upload (stored clean, and cleaned again at render because the repo can be hand-edited) and module output at the host boundary. render-core's own templates aren't re-sanitized, and assembly step 7 becomes `assert_policy` (E-POLICY if it would change anything). In iteration 1 only `excerpt` and `svg` strip reserved vocabulary; `module` allows it (SEC5). Before third-party modules, host markup moves to placeholders (`<site-frag>`, like `<site-slot>`).
- **Removes:** rewriting the same HTML twice (01 §3.2 steps 1 and 7), a separate SVG sanitizer, and conflict B10.
- **Cost:** template bugs become errors instead of being silently patched, which is the behaviour we want.
- **Touches:** SEC5, EX4, A5; 01 §3.1–3.2; 04 M6. **04:** T4.4 and T4.5 keep their coverage.

### S7 · The workspace is the draft store
- **Change:** `workspace/`, a Store namespace written atomically and portable to S3, serves as DEC-13's "server-side draft store". Discard keeps the save commit under `refs/camilla/discarded/<job>`.
- **Removes:** `drafts/<id>/meta.json`, the zstd ring, write-ahead ordering, J8 reconciliation, 01's `Draft` entity, and the double meaning of "draft" (B6, B15).
- **Cost:** no 20-version local history, which no requirement asks for. A 412 merge uses the HEAD blob as its base.
- **Touches:** DEC-13(2), E4; 02 §2.1, J6.4, J8. **04:** fewer copies of unpublished content (T5.5, T5.6).

### S8 · One fresh commit per Save
- **Change:** compose the tree (02 §2.3) as one commit on `origin/main`, `push --force-with-lease` it to the open save branch, and re-enable auto-merge with the new `expectedHeadOid`. A PR that falls behind under strict checks recovers the same way. DEC-13(3) holds: a new commit on the same branch. **Spike:** auto-merge survives a writer's force-push.
- **Removes:** the three rules for choosing a parent, two-parent commits, recomposing after a non-fast-forward push, and separate handling of a branch that has fallen behind (02 §2.4–2.5).
- **Cost:** the PR timeline shows force-pushes, which the squash discards anyway. **04:** T6.3 is unchanged.

### S9 · Long-poll instead of SSE
- **Change:** `GET /api/v1/changes?since=<rev>&wait=25` returns snapshot deltas, diagnostics, and job, auth and setup state from one versioned log.
- **Removes:** the SSE endpoint, `Last-Event-ID`/replay/`resync`, the EventSource exception in 01 §6.4, and 04's "SSE ticket".
- **Cost:** one idle request every 25 s. Local edits never used this channel (DEC-10). It also fits E4's serverless model better than a stream does.
- **Touches:** 01 §1.1, §6.3, §7.2. **04:** T1.4 is closed uniformly by a header secret on every GET.

### S10 · Smallest draft-3 amendment; one embed node
- **Change:** anchors are the only new L2 tokens (`[]{anchor-start=ID}`, `[]{anchor-end=ID}`). Transclusions, excerpts and citations reuse the indivisible image atom with reserved schemes: `![](tx:<entry-id>#<anchor>)`, `![](ex:<capture-id>)`, `![](cite:<ref-id>?loc=…)`. Alone in a paragraph, such an atom is a block, like a picture. Annotations cover it whole (E-ATOM inside), and images are already E-NOTE-CONTENT, which enforces AN4's "no citations in notes". Transclusions and excerpts share one editor node and picker (03 Designs 21, 25) but keep separate data and refresh rules (TR3 refreshes live; EX3 re-checks on save).
- **Removes:** three new grammar constructs, their checker cases, and one of two Tiptap nodes.
- **Cost:** image syntax is overloaded (acceptable under AN5), and GitHub previews show broken images (harmless, per spec §1.6).
- **Touches:** TR6, B4–B6, EX1, AN4; spec §1.7, §3; 01 §3.1, §3.3, §5.2.
- **04:** neutral. Full unification is **rejected**: storing transclusion copies in the source would freeze them (against TR1), and excerpt HTML would reach the transclusion runtime (T4.5).

### S11 · Defer excerpt fetch and re-check
- **Change:** iteration 1 offers manual paste only: sanitized, attributed and dated "as of". Server fetch, the EX3 re-check and EX5 move to iteration 2. 03 already marks Design 25 LATER.
- **Removes:** the fetcher, M18, T9.1–T9.3, and the J5 re-check step together with its CONFLICT. **Cost:** sources aren't re-checked until iteration 2. **04:** removes the Medium SSRF risk (T9.1). T4.5 remains.

### S12 · Fold overlapping 02/04 controls
- **Workflow lockfile replaces SHA pins** (verified: `.github/workflows/actions.lock`, the "Require lockfile" policy, Dependabot updates entries, Free plans included). Workflows keep tags and match their templates byte for byte, so the `@PIN` normalization goes.
- **Drop `actions/attest` from `site-deploy`.** Nothing verifies it. This removes one action, two grants on `package`, and the public/private template variant.
- **Drop M15's "deploy refuses non-PR commits"**: the ruleset (no bypass actors) already enforces it.
- **Drop `required_signatures`** (a 02 proposal pending a spike): low value, and another way to block auto-merge.
- **Use the digest-pinned Playwright image** instead of setup-node, the cache and `install --with-deps`.
- One step-down list (B11); M10 becomes a test (B2). **04:** a smaller T7.1 surface; RR4 unchanged.

### S13 · git2 only
- **Change:** git2 (libgit2) handles fetch, objects, tree building, and push through an in-process credential callback. gix still lists push as unfinished (verified).
- **Removes:** two libraries with separate caches over one `.git`, and 02's CONFLICT. **Cost:** a C dependency, covered by cargo-deny. Revisit gix once it can push. **04:** unchanged; the M2 canary test covers the callback.

### S14 · Fewer crates (13 → 6)
`render-core` (absorbing `model`), `render-core-wasm`, `module-sdk`, `camilla` (lib + bin; api, engine, host, store, github, excerpts as modules), `xtask`, plus `ui/`. render-core stays separate because the crate boundary enforces its no-I/O rule. **Cost:** weaker layering inside the service (use `pub(crate)` and a dependency lint). 04: names only.

### S15 · One UI framework
Use Lit for the host UI as well as the kit and module editors. **Removes** Vue, its interop with custom elements, and its npm tree (T12.2 is High). **Cost:** less app scaffolding. Candidate A's "Vue or React" isn't a decision.

### Rejected
- **R1 · Build the site in the browser.** Contradicts DEC-1 (the backend runs modules in wasmtime), Candidate A and DEC-10; Save would need an open tab, and CLI and CI builds would break (02 §3.3). S1 gets the parity benefit without this.
- **R2 · Fewer engines per Save.** P8 requires each engine's checks before the merge, and the per-engine probe code exists either way, so only runner time is saved. If Saves feel slow, ask the user about pruning engine × viewport pairs (sign-off on P6, P8).
- **R3 · One workflow file.** It would put jobs with `pages: write` and `id-token` into a file triggered by PRs, to save one template entry.

---

## Part B · Consistency check (36 findings)

| # | Where | What differs | Resolution |
|---|---|---|---|
| B1 | 01 §1.2, §5.3; 02 §2.3; 04 T5.1 | 01 pushes with gix, which can't push. 02 adds git2 for push, and 04 assumes git2 | git2 for all git operations (S13); fix 01 |
| B2 | 02 §2.4, §2.5, §4.7; 04 T6.3, M10, §5.4 | 04 doubts that auto-merge accepts `expectedHeadOid`, citing the GHES 3.7 schema | Verified: github.com's `EnablePullRequestAutoMergeInput` has `expectedHeadOid`. 02 is right; M10 becomes a mock-GitHub test; fix 04's source |
| B3 | 02 §4.8–4.9, §3.1, J1.5.1; 04 M15 | 02 pins SHAs and normalizes `@PIN`, and neither commit A nor the owned files include `actions.lock`. A stale lockfile causes `startup_failure`, so `site-checks` never reports and 02's job waits forever | Ship `actions.lock` per template in commit A, the owned files and `templates.json`. Enable "Require lockfile" in J1.5.3. Add "no `site-checks` after N min" → *couldn't complete* |
| B4 | 02 §5.4; 04 T11.2, M20 | Update notice: opt-in vs on by default | Security-release check on by default (one unauthenticated GET a day, opt-out); other notices opt-in |
| B5 | 04 T6.4, M12a, §5.4; 02 §2.3; 01 §5.1; R3; DEC-13 | 01's `draft` field has no defined behaviour; 02 commits all of `_source/`; 04 keeps drafts local; R3 commits source with output; DEC-13 leaves failed saves in a public PR | Define `draft = true` as "excluded from the Publish SiteIndex and output" (fixes T4.7). **Ask the user:** draft source local (M12a, recommended) or committed (R3 literally); accept RR2 for failed saves, or use a private repo |
| B6 | DEC-13; 01 §5.1; 02 §2.1, J3.5; 03 Designs 10, 11 | "Draft" names the autosave store, the header flag and a UI state; "unpublished" is a fourth term | S7 removes the store. States: *unsaved*, *changed since live*, *in review*, *draft* |
| B7 | 01 §3.1, §3.3, §5.2, Q3; spec §1.3, §1.7, §1.10 | Draft 2 rejects `[]{anchor-…}` (E-LEX) and `references`/`excerpts` parts (E-ENV). `[@id]` isn't an atom. No body syntax places a transclusion or excerpt, yet 03 Design 12 has toolbar buttons for both. The spec example lacks `id`/`module`, and its `slug` is derived in 01 | One draft-3 list (S10), with cases added to `annref.py` first (spec §5.8), then user approval |
| B8 | spec §4.6; 01 §3.5 | `parse/serialize/page/render` vs `parse-entry/serialize-entry/render-preview`. The spec's `page()` "used by the site build" vs 01's module `render` path | Use 01's names and build path in draft 3; drop `page()` |
| B9 | 01 §3.2 step 5, §3.3; 04 M7; 02 J1 | Root-absolute `/shared/…` and `data-tx-src="/blog/…"` (01), and "same-origin `/…` paths only" (04), break under `<login>.github.io/<repo>/`. 02 uses page-relative URLs | Page-relative URLs everywhere. M7: resolve against `location` and require the same origin |
| B10 | 04 M6; 01 §3.2 steps 1, 4, 7, §2.7; spec §3.2, §3.9 | M6 strips `data-ann*`, `data-requires-js` and `.math` from module output, which contains render-core's own annotation markup. 01 triggers noscript from the attribute, the spec from the manifest | S6. render-core adds `data-requires-js` from the manifest |
| B11 | DEC-2; 02 J7.3–7.4, J1.5.8, §4.9; 04 M13 | Step-down: 02 drops only Administration, later; 04 drops four permissions in iteration 1. Both steps are manual on github.com. Dropping Pages blocks domain changes; dropping Workflows blocks template upgrades | One list in 02 J7: drop Administration and Repository creation after setup; keep Workflows and Pages unless the user chooses a strict mode |
| B12 | 01 §2.1; 02 §4.3–4.4; DEC-12; 03 Design 19 | Checks are named in kebab case in 01 and by number in 02 | One number ↔ id table in 02 §4.3 |
| B13 | 01 §3.2 step 8, §8; 02 §4.4; 04 M6 | Exemptions are recorded both as an attribute and in the plan | Plan only (S5) |
| B14 | 01 §5.1; 02 J5.2, §3.2 | Excerpt `last-checked`/`status`: in the entry vs in `state/excerpts/` | Adopt 02 |
| B15 | 01 §5.1; 02 §2.1 | `Draft` {base ETag} vs `meta.json` {base blob, workspace ETag, `in_job`} | S7, or align 01 to 02 |
| B16 | 01 §6.3; 02 J5.3, J6.5; 03 Design 10 | 01 lacks *live*, *couldn't complete* and per-engine progress. 03 wants per-viewport progress (runs report per job), lacks *Run again*, and offers a commit message 02 ignores | One state list in 01 §6.3: build, commit, push, pr, checks{engine,shard}, merged, deployed, live, failed{findings}, couldnt-complete |
| B17 | 03 Design 10; 02 J6.1 | The grid is 7 viewports × criteria, without the engine and page axes | Add engine and page |
| B18 | DEC-13(4); 02 J6.4, OQ2; 03 Design 10; 04 M12c | 02 also reverts entries on Discard. 03's dialog says neither that nor that pushed content stays public | Keep DEC-13 unless OQ2 is answered; the dialog warns about PR refs |
| B19 | 02 J1.5; 03 Design 9 | 03 sets up the domain before Pages, and its setup "writes `site/`" | 03 follows 02: Pages, ruleset, first Save, then domain |
| B20 | 01 §1.3, §2.3; 02 §3.4 | The lock records `builtin@<editor>`, while build.json shows `core.blog@1.2.0` | Built-ins keep their own semver; lock row `{version, source="builtin", editor}` |
| B21 | 02 §4.1–4.2, §3.1; 01 §1.2; 04 M15, M21 | The harness is "TS in `ui/`" (not in 01's workspace) and installed with npm, with a cache vs an image. M21's pnpm policy doesn't reach the site repo | Add `ui/site-checks`. Site CI: `npm ci --ignore-scripts`, a lockfile and the digest-pinned image |
| B22 | 01 §1.4; 02 §5.3–5.4; 04 M20 | Signed `.deb`/`.rpm` repos: v1 in 04, later in 02. winget appears only in 02 | v1 ships attested `.deb`/`.rpm` files; repos and winget come later |
| B23 | 01 §6.4; 04 T1.4, §4.1 | Cookie-only GETs vs a header secret plus an SSE ticket | Header secret on all GETs; S9 removes the ticket |
| B24 | REQ A5; 01 §2.1, §3.2; 03 Designs 2, 22 | A "feed links" slot vs the `header`/`entry-header` slots | 03 uses the `header` slot; 01 lists the standard slots once |
| B25 | 01 §2.1; spec §3.9 | `requires-js` vs `needs-js` | `requires-js` everywhere |
| B26 | 01 §2.6, §3.1, §3.3; 04 M8 | `index.json` and `fragments.json` are both module aux files and host outputs | Reserve the host names; aux validation refuses them |
| B27 | 01 §4.3 | Server: 2 s (raisable to 10 s) and 256 MiB. Worker: 5 s and no memory cap. A render can pass the preview and fail the publish | One budget, taken from the manifest, in both hosts (S1) |
| B28 | 03 Design 19; 01 §2.1; P5 | 03 edits waivers; 01 keeps them in a hash-locked manifest | Read-only, except for `module link` dev modules |
| B29 | 03 Designs 12–13; spec §4.5 | 03 refuses an annotation over math or code; the spec snaps outward. 03 shows an "orphan note warning", which I3 makes impossible | 03 shows the snapping; orphans appear only in the raw-source view (RT4) |
| B30 | 01 §3.1, §5.1, §6.1; 03 Design 18 | References per entry vs a site-wide manager with DOI/URL import and no fetch route | PROPOSAL: `_source/_site/references.json` (CSL-JSON); imports go through the M18 fetcher |
| B31 | 03 Design 6b; spec §3.2; B5 | The Chicago list and the annotations aside are both labelled "Notes" | Label the Chicago list "Citations" |
| B32 | spec §1.4; 01 §2.7 | IDs are unique per entry (spec) vs minted site-unique (01); old entries can collide on composite pages | S4, or prefix DOM IDs per member |
| B33 | 01 §2.7; 02 J5.2; 03 Designs 23–25 | Composites and excerpts are iteration 1 in 01/02 and LATER in 03 | User decides (S4, S11) |
| B34 | 01 §5.1; R4 | The `.md` suffix is still unconfirmed | Keep it; ask the user |
| B35 | 02 J6.5, §2.3 | "Run again" pushes an empty commit, but "an unchanged tree produces no commit" | Make an explicit exception |
| B36 | 04 §3, M15 | 04's top-10 breaks its own "score, then impact" order. The deploy-side check in M15 lacks the data it needs | Reorder the list; drop the check (S12) |

## Sources

- Inputs: REQUIREMENTS.md, ARCHITECTURE_NOTES.md, design/01–04, design/annotation-syntax.md, research/wasm-modules.md, research/localhost-security.md.
- GitHub GraphQL, `EnablePullRequestAutoMergeInput`: https://docs.github.com/en/graphql/reference/pulls
- Workflow lockfiles GA: https://github.blog/changelog/2026-10-28-github-actions-workflow-lockfiles-are-generally-available ; operational notes (works alongside SHA pinning, `startup_failure`): https://dev.classmethod.jp/en/articles/github-actions-lockfile-ga-operations/
- gitoxide status (push unchecked): https://raw.githubusercontent.com/GitoxideLabs/gitoxide/main/README.md

## Revision 2026-12-17 (DEC-29)

The binary and its names are `camilla`, not `site-editor` (DEC-29, asked by the user); the crate list in B21 and the S7 note use the new name.
