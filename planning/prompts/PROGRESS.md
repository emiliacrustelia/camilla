# Progress

Status values: `not started` · `in progress` · `blocked` (waiting on a checkpoint; see the Checkpoint state column) · `in review` (PR open) · `done` (PR merged). Claude updates this file at each step (CLAUDE.md "Progress tracking"). Dates are YYYY-MM-DD.

Checkpoint legend: 🎨 Figma design · ✅ approval · 🔒 security review · 🧪 spike result.

## Iteration 1

| Phase | Title | Depends on | Checkpoints | Status | Checkpoint state | PR | Completed |
|---|---|---|---|---|---|---|---|
| 00 | Repository bootstrap | — | ✅ planning docs synced (DEC-15) | done | ✅ planning docs synced, cleared 2026-12-11 | [#3](https://github.com/emiliacrustelia/camilla/pull/3) | 2026-12-12 |
| 01 | Spikes: wasmtime cross-Store, jco determinism, parser, CSL, cwasm (S04, S05, S13–S15) | 00 | 🧪 | done | 🧪 verdicts accepted and CONFLICTs resolved 2026-12-12 | [#5](https://github.com/emiliacrustelia/camilla/pull/5) | 2026-12-12 |
| 02 | Spikes: Tiptap in shadow DOM, KaTeX pin (S03, S11) | 00 | 🧪 | done | 🧪 verdicts accepted, PROPOSALs accepted and CONFLICTs resolved 2026-12-12; folded into DEC-17 | [#8](https://github.com/emiliacrustelia/camilla/pull/8) | 2026-12-12 |
| 03 | Spikes: GitHub App, repo creation, auto-merge, artifacts, attestation, signatures (S01, S02, S06, S07, S09, S16) | 00 | ✅ sandbox account · 🧪 | done | ✅ sandbox account cleared 2026-12-12 (`fivebluepetals`, personal; `gh` signed in under `GH_CONFIG_DIR=~/.config/gh-sandbox`); plan approved 2026-12-12; 🧪 cleared 2026-12-12: six verdicts accepted (S01, S02 confirmed with changes; S06, S07, S09 confirmed; S16 refuted); S01 manual repo path, S16 drop `required_signatures`, git2 `vendored-openssl` (see Checkpoint log); folded into DEC-18. Test app and both sandbox repos deleted 2026-12-12 | [#10](https://github.com/emiliacrustelia/camilla/pull/10) | 2026-12-12 |
| 04 | Spikes: pre-flight probes, Firefox/WebKit metrics, mobile emulation, metadata stripping (S08, S10, S12, S17) | 00 | 🧪 | blocked | 🧪 S08, S10, S12, S17 verdicts pending (all confirmed with changes; local blocking set unchanged; HEIC strips losslessly, D10 unchanged) | [#12](https://github.com/emiliacrustelia/camilla/pull/12) | |
| 05 | Foundation: `model` and `store` crates | 01 | — | not started | | | |
| 06 | Foundation: render-core core and the WIT package | 05 | — | not started | | | |
| 07 | Foundation: module host, render-core.wasm in wasmtime, determinism | 06 | 🔒 | not started | | | |
| 08 | render-core: annotations and anchors; conformance port | 07 | — | not started | | | |
| 09 | render-core: sanitizer profiles | 06 | 🔒 | not started | | | |
| 10 | render-core: references, citations (CSL, APA groups), excerpt storage | 08, 09, 01 | — | not started | | | |
| 11 | render-core: transclusion embeds and fragments | 08 | — | not started | | | |
| 12 | render-core: page assembly, slots, head, noscript, CSP | 09, 10, 11 | 🔒 | not started | | | |
| 13 | Assets, metadata scan, search index, full site build | 12, 04 | — | not started | | | |
| 14 | Editor service API, session and ingress lockdown | 13 | 🔒 | not started | | | |
| 15 | Preview worker and sandboxed frame; `ui/` workspace | 14 | 🔒 | not started | | | |
| 16 | UI shell, tokens, navigator, preview pane | 15 | 🎨 1, 8, 11, 14 | not started | | | |
| 17 | Module editor widget kit and editor-api | 16 | 🎨 15 | not started | | | |
| 18 | Blog reader: `core.blog` renderer and page runtime | 13, 16 | 🎨 2, 3, 4, 5, 6, 7 | not started | | | |
| 19 | Blog editor (Tiptap) and annotation authoring | 17, 18, 02 | 🎨 12, 13 | not started | | | |
| 20 | Citations UI, references manager, safe fetcher | 19 | 🎨 18 · 🔒 | not started | | | |
| 21 | Default SPA module and WYSIWYG editor | 17 | 🎨 16, 17 | not started | | | |
| 22 | Check harness, probes and workflow templates | 18, 04 | 🔒 | not started | | | |
| 23 | GitHub onboarding, setup and permission step-down | 22, 21, 03 | 🎨 9, 27 · 🔒 | not started | | | |
| 24 | Publish pipeline: commit, PR, auto-merge, Discard | 23 | 🔒 | not started | | | |
| 25 | Save UI, local pre-flight, failed checks, recovery | 24 | 🎨 10 · ✅ sandbox end-to-end | not started | | | |
| 26 | Module management and module authoring CLI | 17 | 🎨 19 | not started | | | |
| 27 | Aggregator, RSS/Atom module and slots UI | 26, 18 | 🎨 20, 22 | not started | | | |
| 28 | Transclusion authoring and runtime refresh | 19, 11 | 🎨 21 | not started | | | |
| 29 | Hardening: STRIDE actions sweep | 20, 21, 25, 27, 28 | 🔒 | not started | | | |
| 30 | Framework-repo DevSecOps | 29 | 🔒 · ✅ repo settings | not started | | | |
| 31 | Installers, signing and update check | 30 | ✅ signing accounts · 🧪 S18 | not started | | | |
| 32 | v0.1 release | 31 | ✅ release | not started | | | |

## Iteration 2

Starts only when phase 32 is `done` and the user says to begin iteration 2.

| Phase | Title | Depends on | Checkpoints | Status | Checkpoint state | PR | Completed |
|---|---|---|---|---|---|---|---|
| 40 | Composite modules (multi-part blog, minibook) | 32 | 🎨 23, 24 · ✅ ID strategy · 🔒 | not started | | | |
| 41 | External excerpts | 32 | 🎨 25 · 🔒 | not started | | | |
| 42 | Browser capture extension | 41 | 🎨 26 · ✅ transport and store accounts · 🔒 | not started | | | |
| 43 | Incremental builds | 32 | ✅ measured need | not started | | | |
| 44 | Site-wide references library | 32 | ✅ spec amendment · 🎨 18 (update) | not started | | | |

## Checkpoint log

Record every checkpoint raised and cleared: date, phase, type, what was asked, the user's answer, who cleared it.

| Date | Phase | Type | Question or need | Answer / outcome | Cleared by |
|---|---|---|---|---|---|
| 2026-12-12 | 01 | 🧪 | Accept the S04, S05, S13, S14 and S15 verdicts (all "confirmed with changes") and decide their PROPOSALs (01 §2.2, §3.1, §3.6, §4.3, §4.4, §7.5; 04 M14). | All five verdicts accepted; all PROPOSALs accepted (see "Decisions during build"). | user, 2026-12-12 |
| 2026-12-12 | 02 | 🧪 | Accept the S03 and S11 verdicts (both "confirmed with changes"), decide their PROPOSALs, and resolve two CONFLICTs: spec §7.7 names both the block anchor and the embed target `anchor`; DEC-7 and spec §3.5 (TeX rendered in the browser) fail DEC-12 check 1 (CLS 0.1) at 390x844. | §7.7 name clash resolved: `anchor_ref` for the embed's target, `anchor_block` for the block anchor (node and model). CLS CONFLICT resolved: (a), pre-render KaTeX at build time. Both verdicts accepted; all PROPOSALs accepted (see "Decisions during build"). | user, 2026-12-12 |
| 2026-12-12 | 01 | CONFLICT | S13: spec §1.6 says GFM `[^x]` is literal text in title, subtitle and body, but in both parsers a body line `[^a]: url` is a link reference definition, so `[^a]` renders as a link. Options: (a) serializer escapes `\[^`; (b) amend the spec; (c) diagnostic for such definitions. | (a): the serializer escapes `\[^` in title, subtitle and body. Spec §1.6 unchanged. | user, 2026-12-12 |
| 2026-12-12 | 01 | CONFLICT | S14: spec §7.3 example collapses repeated APA authors as "Smith, 2020, 2021"; Hayagriva gives "Smith, 2020; 2021" (APA style sets no `cite-group-delimiter`). Options: (a) amend the spec example; (b) set `cite_group_delimiter = ", "` on the loaded APA style; (c) report upstream and wait. | (b): set `cite_group_delimiter = ", "` on the loaded APA style. Spec §7.3 unchanged. | user, 2026-12-12 |
| 2026-12-12 | 03 | ✅ | Sandbox GitHub account for the GitHub spikes (test app, repo creation and deletion). | Personal account `fivebluepetals`. The user does every browser step and signs `gh` in to it for the spike; no credentials shared with Claude. | user, 2026-12-12 |
| 2026-12-12 | 03 | 🧪 | Accept the S01, S02, S06, S07, S09 and S16 verdicts and their PROPOSALs, and decide: (1) S01, 02 J1.4 *New*: (a) manual `github.com/new` + install on that repo becomes the main path and Repository creation is dropped (recommended), or (b) install with "All repositories", create by API, then narrow; (2) S16, 02 §4.7: does `required_signatures` stay? (a) drop it (recommended, 05-simplifications), (b) keep it and create Save commits with `createCommitOnBranch` (CONFLICT with DEC-14 git2 choice and 02 §2.3), (c) keep it and sign Save commits locally with an editor SSH key; (3) S06, 02 §2.3: git2 `https` links Homebrew OpenSSL dynamically on macOS; choose `vendored-openssl` or another TLS setup for release builds (crate feature, 04 M21). Also: `actions/checkout` is v7 now (02 §4.6 says v6). | Partly answered: (1) S01 option (a), the manual path (user, 2026-12-12; first chose (b), then switched to (a) because (b) also needs a manual narrowing step). (2) S16 option (a), drop `required_signatures`. (3) git2 `vendored-openssl` for release builds (crate-feature change OK'd, 04 M21). All six verdicts accepted, with the PROPOSALs in the reports. | user, 2026-12-12 |
| 2026-12-13 | 04 | 🧪 | Accept the S08, S10, S12 and S17 verdicts (all "confirmed with changes") and decide their PROPOSALs. No change to the local blocking set (01 §7.6: 3–10 and 12 block, 1 and 11 advisory, 2 CI-only) and none to D10 (HEIC strips losslessly, no warn-only fallback). To decide: (1) S08, 🔒: the `/p/{cap}/build/…` pre-flight route adds `crossorigin="anonymous"` to the page's scripts and the capability origin next to `'self'` in the page's meta CSP (04 M4, M16); frame laid out under an opaque panel; runner pauses while the tab is hidden; meta-viewport and off-origin lints; (2) S10: CLS approx. threshold 0.11; jank in Firefox/WebKit by a 10 ms timer heartbeat (> 60 ms) instead of rAF gaps; Chromium counts `longtask`, not LoAF; (3) S17: `isMobile` off in all engines, `hasTouch` on tablets and phones; (4) S12: strip field-level (a, recommended) or whole segments (b); author credit (Artist, Copyright, dc:creator/rights, By-line) shown but kept by default; MakerNote stripped by default; JPEG trailers stripped. | pending | |
| 2026-12-11 | 00 | ✅ | Planning docs synced? First check found DEC-13, spec Draft 2, oracle 56/56, no `.claude/` or `.mcp.json`; asked the user to sync. | Synced by PR #2 (9e503a8): DEC-15 present, spec "Draft 3, approved", oracle 94/94; `.claude/` and `.mcp.json` present. | user (re-ran `/phase 00`), 2026-12-11 |
| 2026-12-11 | 00 | precondition | Tools missing: `rustup`/`cargo` (needed for every task) and `pnpm`; Playwright browsers not installed (needed from phase 01). Asked the user to install them. | Installed at the user's request: rustup 1.29.3, cargo/rustc 1.100.1 (stable, rustfmt + clippy); pnpm 12.29.0 via `npm install -g`. Playwright browsers still to install before phase 01. | user, 2026-12-11 |

## Decisions during build

Decisions the user made while answering checkpoints that the planning docs don't yet record. They are candidates for the user to fold into `planning/ARCHITECTURE_NOTES.md`.

| Date | Phase | Decision | Affects |
|---|---|---|---|
| 2026-12-12 | 02 | Plan approved, with installs (pnpm, local to the spike, scripts off): @tiptap/core, pm, starter-kit, extension-mathematics, extension-image 3.35.2; lit 3.3.3; katex 0.18.10 (0.18.11, as approved, is deprecated upstream as "accidentally published with breaking changes"; 0.18.10 is the last non-deprecated release in Tiptap's range); vite 8.4.2; typescript 7.0.2; playwright 1.66.0. | `spikes/02-editor/` |
| 2026-12-12 | 02 | Spec §7.7 CONFLICT (S03): the embed's target attribute is `anchor_ref` and the block-anchor attribute is `anchor_block`, in the Tiptap schema and in the §4.6 model JSON. The spec text (§4.6, §7.7) is folded in by DEC-17. | `planning/design/annotation-syntax.md` §4.6, §7.7; `spikes/02-editor/tiptap/`; folded into DEC-17 |
| 2026-12-12 | 02 | DEC-7 / spec §3.5 vs DEC-12 check 1 CONFLICT (S11): option (a), pre-render KaTeX HTML at build time and ship it with KaTeX's CSS in head (measured CLS at most 0.007 in all three engines). The TeX stays in the MathML annotation. Still to settle before phase 18 (recorded in DEC-17): a JS engine in the build or the editor's browser hands the HTML over. | `planning/ARCHITECTURE_NOTES.md` DEC-7, `annotation-syntax.md` §3.5; phases 18, 19; folded into DEC-17 |
| 2026-12-12 | 02 | S03 PROPOSALs accepted: settle the §4.6 model JSON shapes with render-core's WIT `editor` interface (spike shapes as the starting point); block marks display through `toDOM(mark, inline)` via `extendMarkSchema` or `addMarkView`; StarterKit overrides taken from its `addExtensions` (adding `@tiptap/extension-*` packages directly still needs an M21 OK); DEC-6 drops "tentative": shadow DOM verified, with `injectCSS: false` and ProseMirror's CSS adopted in the shadow root; keep the three-engine selection checks as a phase 19 regression test and pin prosemirror-view; drop the §4.3 `ann: string[]` fallback; mark the adapter half of RT1 verified (§4.7). | DEC-5, DEC-6, spec §4.1, §4.3, §4.6, §4.7, module-editor-ui §6; phases 06, 19; folded into DEC-17 |
| 2026-12-12 | 02 | S11 PROPOSALs accepted: KaTeX pinned at 0.18.10 with `trust: false`, `maxExpand: 1000`, `maxSize: 10`, `strict: "error"`, `throwOnError: false`, `output: "htmlAndMathml"`, `displayMode` per formula, no shared `macros`; configure `BlockMath` and `InlineMath` separately; record the pin and options in 04 M16 and `page-runtime.md`; a render-core formula budget for nesting depth and length with an error code such as `E-MATH-BUDGET`; any remaining page bootstrap guards each render with `try`/`catch` and skips pre-rendered formulas; check 16 counts `.katex-error` as raw LaTeX left. | DEC-7, 04 M16, spec §3.5, DEC-12 checks 1 and 16, `.claude/rules/page-runtime.md`; phases 06, 18, 19; folded into DEC-17 |
| 2026-12-12 | 03 | S01: 02 J1.4 *New* uses the manual path. The editor opens a prefilled `github.com/new` link, the user creates the repo and installs the app on that repo only, and setup continues as *Existing*. Repository creation is dropped from the manifest and the J7 table. The user first chose the API path with "All repositories", then switched, since that path needs a manual narrowing step too. | 02 J1.2, J1.4, J7; 03 Design 9 (folded into DEC-18); phase 23 |
| 2026-12-12 | 03 | S16: drop `required_signatures` from the `site-main` ruleset. After commit A, `main` receives only GitHub-made squash commits, which GitHub signs anyway; the PR rule, no bypass actors and the `integration_id`-bound required check already guard `main`; the rule would block every git2-pushed Save and would not stop a token thief (GitHub signs API-made commits too). Revisit for the hosted editor (E2, SEC4). | 02 §4.7 (folded into DEC-18); phases 22, 23 |
| 2026-12-12 | 03 | git2 TLS (S06): the editor builds git2 with `https` and `vendored-openssl`, so release binaries link OpenSSL statically instead of Homebrew's or the system's `libssl` (user OK for the crate-feature change, 04 M21; `cargo deny check` when the crate is added). | 02 §2.3, §5.3 (folded into DEC-18); phases 24, 31 |
| 2026-12-13 | 04 | Plan approved, with installs: playwright 1.66.0 (pnpm, local to `spikes/04-checks/`, scripts off; browsers already cached); img-parts 0.4.2, kamadak-exif 0.6.2, little_exif 0.6.23, nom-exif 3.8.0, image 0.25.10 (jpeg, png, webp only), sha2 0.11.3 (spike workspace `spikes/04-metadata/`, all pass `cargo deny`); exiftool 13.68 (Homebrew, pulled in `xz`) as the independent writer and checker. | `spikes/04-checks/`, `spikes/04-metadata/` |
| 2026-12-12 | 03 | Plan approved, with installs (cargo, spike-only workspace `spikes/03-github/`): ureq 3, git2 0.21 (vendored libgit2), serde, serde_json, secrecy, zeroize, sha2, base64, getrandom, keyring 4; git2 `https` feature added 2026-12-12 (user OK), which brings openssl-sys and openssl-probe (on macOS libgit2 uses Secure Transport, but openssl-sys is still linked). Second throwaway repo `site-spike-pldu-2` approved for the S01 auto-access test. Network use approved: GitHub REST/GraphQL from the spike binary and `gh` under the sandbox account `fivebluepetals` only (one test app, one repo `site-spike-<rand4>`, Pages and Actions runs there). | `spikes/03-github/` |
| 2026-12-12 | — | `main` ruleset active (PR required, linear history, no force-push or deletion, no bypass). Auto-merge uses squash, because linear history forbids merge commits. | CLAUDE.md "Git workflow", `/phase` step 9 |
| 2026-12-12 | 01 | Markdown parser: pulldown-cmark 0.13.6, with render-core's own §1.8 `$`/`$$` tokenizer plugged in through a two-pass mask, in linear time. No GFM autolink literals; an inline-only rule for title, subtitle and notes; an HTML block is one atom; task-list markers are syntax (S13). | 01 §3.1; phases 06, 08; folded into DEC-16 ([#6](https://github.com/emiliacrustelia/camilla/pull/6)) |
| 2026-12-12 | 01 | `[^x]` in title, subtitle and body: the canonical serializer escapes `\[^` so no footnote definition forms (S13 CONFLICT, option a). | spec §1.6 (unchanged); phase 08; folded into DEC-16 ([#6](https://github.com/emiliacrustelia/camilla/pull/6)) |
| 2026-12-12 | 01 | APA repeated authors: set `cite_group_delimiter = ", "` on the loaded APA style (S14 CONFLICT, option b). | spec §7.3 (unchanged); phase 10; folded into DEC-16 ([#6](https://github.com/emiliacrustelia/camilla/pull/6)) |
| 2026-12-12 | 01 | Hayagriva: reject CSL-JSON date ranges as E-REF-SYNTAX before calling it; map locator labels to CSL locator types; build in only APA and Chicago notes; load styles and locales once per instance; format output in render-core (no inline `style`); ship a CC-BY-SA 3.0 attribution notice for the CSL styles; record `deny.toml` ignores with reasons for quick-xml RUSTSEC-2026-0194/-0195, unsafe-libyaml RUSTSEC-2024-0449, paste RUSTSEC-2024-0436 (S14). | 01 §3.1; phase 10; `deny.toml`; folded into DEC-16 ([#6](https://github.com/emiliacrustelia/camilla/pull/6)) |
| 2026-12-12 | 01 | Module host: the host call stack is the only re-entry guard, and `CannotEnterComponent` means a poisoned Store (reword 01 §4.4 rule 4); after any trap inside render-core, drop and rebuild its Store and reload the snapshot (01 §4.3 "Crash"); reset epoch deadlines at the start of each top-level call; derive epoch ticks from a monotonic clock; use a limiter that records "memory limit hit" for E-BUDGET-MEMORY (S04). | 01 §4.3, §4.4; 04 M9, M14; phase 07; folded into DEC-16 ([#6](https://github.com/emiliacrustelia/camilla/pull/6)) |
| 2026-12-12 | 01 | `.cwasm` cache: key = module sha256 + full wasmtime version + `precompile_compatibility_hash` + editor version, plus `ModuleVersionStrategy::Custom`; extend the M14 Config test; write entries atomically (temp file and rename); drop "unverified" from 01 §2.2 (S15). | 01 §2.2; 04 M14, T4.9; phase 07; folded into DEC-16 ([#6](https://github.com/emiliacrustelia/camilla/pull/6)) |
| 2026-12-12 | 01 | Determinism: matching the browser preview relies on keeping floats and relaxed SIMD out of output, not on NaN canonicalization (reword 01 §3.6 item 4); CI fails if `render-core.wasm` contains relaxed-SIMD instructions; render-core strips a single leading BOM itself (01 §7.5); reuse the S05 harness for the jco CI job and test the `js-component-bindgen` crate (S05). | 01 §3.6, §4.3, §7.5; phases 07, 13, 15, 30; folded into DEC-16 ([#6](https://github.com/emiliacrustelia/camilla/pull/6)) |
| 2026-12-12 | 01 | Update 04 T4.6: comrak CVE-2023-28626 not found in the RustSec snapshot; pulldown-cmark's 2026 DoS advisories need wikilinks and are fixed in 0.13.6 (S13). | 04 T4.6; folded into DEC-16 ([#6](https://github.com/emiliacrustelia/camilla/pull/6)) |
| 2026-12-12 | 01 | Plan approved, with installs: wasmtime 51.0.1, wit-bindgen 0.64.1, pulldown-cmark 0.13.6, comrak 1.4.0, hayagriva 0.10.1, serde/toml, wasm-tools 1.264.0 (cargo install), jco 1.43.0 and Playwright 1.66.0 (npm, local to the spike, scripts off), Playwright browsers. | `spikes/01-wasm/` |
| 2026-12-12 | — | Claude turns on GitHub auto-merge for each PR it opens (merge commit), except while a checkpoint is open; `gh pr merge` stays denied. Requires a `main` ruleset with required checks. | CLAUDE.md "Git workflow", `/phase` step 9 |
| 2026-12-12 | 00 | Install cargo-deny 0.22.3, actionlint 1.7.12, zizmor 1.33.1 and the `gh-actions-lock` v0.5.1 extension locally (user approved, 04 M21). | dev tooling |

## Notes

- 2026-12-12, phase 00: `actions.lock` is generated with `gh actions-lock --no-narrow`, so `uses:` lines keep full SHAs (workflows.md) and lock entries are keyed by SHA. The tool reports a non-blocking `sha-as-ref` warning. Dependabot Actions bumps must regenerate the lock, or `workflow-lint` fails. Phase 30 follow-ups: hash-pin the zizmor install; decide on zizmor online audits with a read-only token; required checks and the `main` ruleset.
