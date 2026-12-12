# Design package overview (2026-12-11)

| Doc | What it covers |
|---|---|
| [01-system-architecture.md](01-system-architecture.md) | Crates and packaging; module system and manifest; `render-core`; the WIT host API exposed to modules; data model; editor service API; preview path |
| [02-edit-render-publish-and-github.md](02-edit-render-publish-and-github.md) | User journeys; edit → render → publish pipeline; what's stored in GitHub; the `site-checks` and `site-deploy` workflows; rulesets; DevSecOps for the site repo and the framework repo |
| [03-figma-design-requests.md](03-figma-design-requests.md) | 26 numbered Figma design requests (22 for iteration 1), with components, states, interactions and viewports |
| [04-stride-threat-model.md](04-stride-threat-model.md) | STRIDE assessment: 76 threats across 14 trust boundaries; mitigation actions M1–M21 |
| [05-simplifications.md](05-simplifications.md) | Simplifications ranked by leverage, plus 36 cross-document inconsistencies with proposed resolutions |
| [06-fact-check.md](06-fact-check.md) | Independent check of 56 external claims (41 confirmed, 8 partly, 1 incorrect, 6 unverifiable); corrections applied to 01, 02 and 04 |
| [annotation-syntax.md](annotation-syntax.md) | Approved annotation spec (draft 2); draft 3 amendment pending (D3 below) |

## Decisions needed from the user

Each has a recommendation in brackets. "Accept all recommendations" is a valid answer.

**Architecture (01, 05)**
- D1. Run `render-core` as WASM on the server too (wasmtime), so one artifact is used everywhere. This restates DEC-1 and removes native-vs-wasm drift. [Yes]
- D2. Host UI framework: Vue 3 or React? [Vue 3]
- D3. Write annotation spec draft 3, adding anchors (TR6), citation markers (B5, B6) and the references/excerpts parts, with checker cases added first. [Yes]
- D4. Composite modules (minibook, multi-part blog): defer to iteration 2? If kept in iteration 1, no composite inside another composite. [Defer]
- D5. Full rebuild on every save; incremental builds only once measured as slow. [Yes]
- D6. Preview loads media from the local server through cached URLs, rather than packing it into the snapshot (E5). [Yes]
- D7. The default portfolio page works without JavaScript and enhances when it's available. [Yes]
- D8. The repo records modules in a lockfile (versions and hashes), not the module packages themselves. [Lockfile]

**Privacy and publishing (04, 02, 05)**
- D9. Entries marked `draft` never leave your machine; only published content is committed (narrows R3). [Yes]
- D10. The editor warns about photo location/camera metadata and offers to strip it (amends R7). [Yes]
- D11. In a public repo, a failed save is visible in its PR branch even after Discard. Accept, and run the checks locally before pushing to reduce failures; or use a private repo (needs a paid plan for Pages). [Accept + local pre-flight]
- D12. Each save as one fresh commit, force-pushed to the save branch, instead of stacking commits (amends DEC-13 step 3). [Yes]
- D13. Discard also reverts local edits, recoverable for 30 days. [Yes]

**GitHub permissions and CI (02, 04)**
- D14. Drop the broad permissions (Administration, Workflows, Pages, Repository creation) after setup, and request them again when the editor needs them. [Yes]
- D15. Add Actions: read so the failed-check panel can show screenshots. [Yes]
- D16. Per-save checks cover affected pages only, with a weekly full-site run; or every page every time? [Every page, while the site is small]
- D17. Let Dependabot update action pins in the editor-owned workflow files? [No: the editor updates its own templates, to avoid drift fights]
- D18. A CI rebuild of `site/` as a required check? [Not in iteration 1; hash verification only]

## Technical choices Claude will make unless the user objects
- git2 for all git work (gitoxide can't push yet).
- Page-relative URLs everywhere, so the site works at `<login>.github.io/<repo>/` before the custom domain is set.
- Slot contributions (A5) declared in the module manifest rather than a WASM export.
- One sanitizer with profiles, applied where content enters; the final pass validates only.
- The security-release update check is on by default; other update notices are opt-in.
- The workflow lockfile (`.github/workflows/actions.lock`) ships with each workflow template, and the publish step has a timeout that ends in "couldn't complete" rather than waiting forever.
- Long-polling vs SSE for status: decided in the resolution pass.

## Early spikes (iteration 0)
1. Creating a personal repo with a GitHub App user token and the Repository creation permission; fallback is manual creation.
2. App manifest flow with a localhost return address.
3. Tiptap inside shadow DOM, plus the Markdown/annotation round trip through `render-core` WASM.
4. Running module components in the browser via jco, at parity with wasmtime.
5. Attesting the Pages artifact (path and action).
6. Measuring layout shift and jank in Firefox and WebKit (Chromium is native).
7. KaTeX rendering and the pinned-version match between editor and site.

## Next step after the decisions
A resolution pass: apply the decisions and the 36 consistency fixes across 01–04, write spec draft 3 (for approval), and update REQUIREMENTS and ARCHITECTURE_NOTES.
