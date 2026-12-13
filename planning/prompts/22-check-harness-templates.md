# Phase 22 · Check harness, probes and workflow templates

**Iteration:** 1 · **Depends on:** 18, 04 (S08, S10, S17) · **Branch:** `phase/22-check-harness` · **Plan mode:** recommended
**Checkpoints:** 🔒 at the end (workflows and templates review)

## Goal

Build the responsive-check harness (Playwright, three engines, every page × seven viewports), the in-page probes for DEC-12 criteria 1–16 (shared with the local pre-flight runner), `verify.mjs`, and the **site templates v1**: `site-checks.yml`, `site-deploy.yml`, `actions.lock` and the vendored harness. Everything is tested locally and in framework CI without GitHub credentials.

## Read first

- P3–P8; DEC-11, DEC-12; DEC-14 D16, D17, D18.
- 02 §3.1 (repo tree), §3.3 (`verify.mjs`), §3.4, §4.1 (Playwright; where the harness lives), §4.2 (`site-checks.yml`), §4.3 (measuring criteria 1–16: number ↔ id table, retries, approximations), §4.4 (module checks, waivers, non-waivable checks), §4.5 (report check run format), §4.6 (`site-deploy.yml`), §4.8, §4.9 (owned files, `templates.json`, drift states).
- 01 §7.6 (local runner reuses the probes), §8 (check plan).
- `planning/spikes/S08-*.md`, `S10-*.md`, `S17-*.md`, `S09-*.md`, `S16-*.md`.
- 04 M15, T7.1–T7.8.
- `.claude/rules/workflows.md`.

## Preconditions and checkpoints

- 🧪 S08, S10 and S17 accepted 2026-12-13 (DEC-19): the local blocking set is unchanged; CLS > 0.11 and timer-heartbeat gap > 60 ms "approx." in Firefox and WebKit; `isMobile` off in every engine. The S08 and S10 fixtures and probes in `spikes/04-checks/` are the starting point. S09 and S16 accepted 2026-12-12 (DEC-18): attest `subject-path: ${{ runner.temp }}/artifact.tar` from the pinned `upload-pages-artifact`; no `required_signatures` in the ruleset; `actions/checkout` at v7.
- Ask before adding packages (Playwright, pinned to one version; the matching Playwright Docker image digest is looked up with permission).

## Tasks

1. **`ui/site-checks`** (TypeScript, built to a single `harness.mjs`):
   - `plan`: read `.site/check-plan.json`, and output a matrix of 3 engines × shards of about 100 page-viewport pairs, at most 10 shards per engine (D16, 02 §4.2);
   - `run --engine --shard`: a static server that behaves like Pages (`dir/` → `index.html`, `dir` → 301, 404s, MIME types, other origins aborted and recorded); a fresh context per page × P6 viewport, using the S17 emulation set-up (viewport and DPR from P6, `hasTouch` on tablets and phones, `isMobile` off; DEC-19); load, then wait for fonts, KaTeX-ready and tx-refresh; a scripted scroll, a resize and an orientation swap; then the probes;
   - retry policy: 2 of 3 failing fails; 1 of 3 is **flaky**;
   - `report --results`: aggregate the results and create the **`site-checks report`** check run: `output.summary` as a grid per engine; `output.text` as JSON `site-checks-report/1` (≤ 65,535 characters with a `truncated` flag), each finding with page, entry ID, engine, viewport, criterion id and number, waivable, value, threshold, selector and screenshot names; at most 50 annotations per request, on `_source/<path>.md` (02 §4.5).
2. **Probes** (02 §4.3, one file per criterion, pure in-page `(ctx) => Finding[]`):
   - criteria 1–12: Chromium native for 1 (`layout-shift` session windows) and 11 (`longtask` entries over 50 ms; LoAF only for attribution), and the S10 approximations in Firefox and WebKit (CLS > 0.11; 10 ms timer heartbeat, gap > 60 ms), labelled "approx." (DEC-19);
   - static lints: a missing meta viewport under 6, off-origin URLs under 12; a swap whose `resize` never arrives is inconclusive (9); probes detect touch with `(pointer: coarse)` (DEC-19);
   - `core.blog` probes 13–16 shipped in `modules/core.blog/checks/` (P5b, 02 §4.4); 16 uses a perturbed `fragments.json`.

   Build one **probe bundle** that CI injects with `addInitScript` and that the local runner (phase 25) injects through `/p/{cap}/build/…` (01 §7.6).
3. **Plan semantics** (02 §4.4):
   - page-wide waivers and scoped exemptions come only from the plan;
   - findings are *waived*, *exempt* or *failing*;
   - `blank-screen` (2) and `broken-resources` (12) are hard-coded non-waivable; a plan that waives them fails as `invalid-waiver`;
   - module probes run per the plan.
4. **`verify.mjs`** (02 §3.3, Node built-ins plus `git` only):
   - provenance: `HEAD:_source` and `HEAD:site` tree ids equal `build.json`;
   - integrity: the `modules.lock` and `check-plan.json` hashes, and plan ↔ page one-to-one;
   - policy lint: scripts only from hashed `shared/`, no `on*` or `javascript:`, internal URLs resolve, no off-origin subresources, file types and sizes, dotfiles only in `site/.well-known/`;
   - a `--deploy` mode with the `has_site` and `well_known` outputs.
5. **Templates v1** in `templates/v1/` (02 §4.2, §4.6, §4.8, §4.9):
   - `site-checks.yml`;
   - `site-deploy.yml` (no build step; `include-hidden-files` from verify; `actions/attest` with the S09 subject; a **private-repo variant** without attest);
   - `actions.lock` (regenerated and verified with GitHub's tool; see the rules);
   - the vendored `.github/site-checks/` (compiled `harness.mjs`, `verify.mjs`, probes, a `package.json` and npm `package-lock.json` with only `playwright`);
   - `.gitattributes` (02 §3.1); `README.md`;
   - header comments `# Managed by site-editor (template <id> v1)`;
   - the parameters: visibility, harness version, Playwright version and image digest.
6. **`templates.json`** generation (exact sha256 per owned file), and the drift classifier in Rust (`in sync`, `behind`, `modified`, `missing`: 02 §4.9). The upgrade-PR flow is phase 24.
7. **Harness conformance suite** (02 §5.1): known-good and known-bad fixture pages per criterion × engine × viewport (extending the S08/S10 fixtures), calibrating 1 and 11.
8. **Framework CI:** render every template variant, then `actionlint` + `zizmor`, lockfile verification, and the harness conformance job inside the digest-pinned Playwright image.

## Security actions

**M15** (SHA pins, `actions.lock`, digest-pinned image, `npm ci --ignore-scripts`, GitHub-owned actions only), the 02 §4.8 hardening table, and T7.2, T7.3, T7.5, T7.6 (the required check `site-checks`; `integration_id` is set at setup).

## Acceptance criteria

- `pnpm --filter site-checks test` passes (unit tests and harness conformance, three engines). Every criterion has at least one good and one bad fixture.
- `node ui/site-checks/dist/harness.mjs run --engine chromium --shard 0` on `tests/sites/blog` (built by `site-editor build`) reports no failures. An intentionally broken fixture fails with the expected criterion ids.
- `actionlint` and `zizmor` are clean on every rendered template variant. Lockfile verification passes.
- `verify.mjs` detects a hand-edited `site/` file (provenance mismatch) in a test.

## Documentation

- `docs/features/responsive-checks.md`: create it (status in progress). Cover the 16 criteria (number and name), the viewports (P6), the engines (P8), waivers and exemptions (P5), the non-waivable checks, and the approximations in Firefox and WebKit.
- `docs/FEATURES.md`: "Responsive checks" → `in progress`.
- CHANGELOG: "Added: responsive check harness for Chromium, Firefox and WebKit with criteria 1–16, and site workflow templates v1 (P3–P8, DEC-12)."

## Subagents

1. Probes 1–12 with the conformance fixtures.
2. The `core.blog` probes 13–16.
3. The templates and the lockfile/CI rendering.
4. `verify.mjs`.

You build the harness runner and the report.

## Wrap-up

PROGRESS.md `blocked` (🔒). Run `security-reviewer` on the workflows and templates. Open the PR. **Stop for 🔒 sign-off.** Next: phase 23 needs **Designs 9 and 27** and the S01/S02 results.
