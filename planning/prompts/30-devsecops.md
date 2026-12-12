# Phase 30 · Framework-repo DevSecOps

**Iteration:** 1 · **Depends on:** 29 · **Branch:** `phase/30-devsecops` · **Plan mode:** recommended
**Checkpoints:** 🔒 at the end (workflow review) · ✅ repository settings (the user applies them)

## Goal

Finish the framework repository's CI and supply-chain controls (02 §5.1, §5.2, 04 M14, M15, M21), so that every guarantee the design relies on is enforced in CI on every PR or nightly.

## Read first

- 02 §5.1 (CI table and the rules that follow it), §5.2 (SBOM, reproducible builds), §4.8 (rules that also apply here).
- 01 §1.2 (`render-core.wasm` imports assertion), §3.6 (golden and determinism suites).
- 04 M14, M15, M21, T12.1, T12.2.
- `.claude/rules/workflows.md`.

## Preconditions and checkpoints

- ✅ (end) The user applies the repository settings listed in task 8. Claude doesn't change repo settings and doesn't create secrets or environments.

## Tasks

1. **CI jobs** (02 §5.1). Complete `.github/workflows/ci.yml`, or split it into `ci.yml`, `nightly.yml` and `release.yml`:
   - **lint:** `cargo fmt --check`, `clippy -D warnings`, `tsc`, ESLint, actionlint and **zizmor** on this repo's workflows **and on every rendered site template**;
   - **build:** Linux, macOS and Windows; `render-core.wasm` for `wasm32-unknown-unknown` with the **zero-imports assertion**;
   - **golden:** the 01 §3.6 suites against `render-core.wasm` in wasmtime; the host-fixture meta-test;
   - **determinism:** repeated builds and three OSes give identical `tests/sites/*` tree ids; the jco smoke subset in Chromium, Firefox and WebKit matches wasmtime;
   - **annotation conformance:** `annref.py test` (the oracle), the Rust conformance (native and wasmtime), and the browser conformance port (three engines), plus the original `browser_check.mjs` where Playwright is available;
   - **harness conformance:** known-good and known-bad pages per criterion × engine × viewport, inside the digest-pinned Playwright image;
   - **templates:** render every variant, lint it, and regenerate and verify each `actions.lock` (a stale lock fails);
   - **supply chain:** `cargo deny check`, `cargo audit`, **`cargo vet`** for new crates (M21; initialize the audits and imports, and ask the user which audit sources to trust), `pnpm audit --prod`, and `--locked` / `--frozen-lockfile` everywhere;
   - **fuzz (nightly):** the parser, sanitizer profiles, TOML header, `.sitemod` unpacking and the metadata stripper, with corpora cached as artifacts;
   - **nightly end-to-end** on a sandbox repo with credentials in an `e2e` environment. The user creates the environment and its secrets (✅). The workflow only references them.
2. **Wasmtime posture** (M14): a daily RustSec job that fails on any advisory against `wasmtime` and opens an issue (needs `issues: write`, scoped to that job only). Document the 7-day release rule in `SECURITY.md`.
3. **Dependabot** (02 §5.1): `cargo`, `npm` (`/ui` and `ui/site-checks`) and `github-actions`, with a cooldown. This is how template pins and the harness lockfile get updated in this repo (D17).
4. **SBOM and provenance** (02 §5.2): CycloneDX for the Rust workspace and `ui/`, attached to releases and attested (`actions/attest` with `sbom-path`), and `cargo auditable` builds. This is wired into the release workflow for phase 31.
5. **Reproducible builds** (02 §5.2): the pinned `rust-toolchain.toml`, `--locked`, `SOURCE_DATE_EPOCH` from the tagged commit, `--remap-path-prefix`, a deterministic Vite build, and pinned wasm-tools and jco. A Linux job builds the release artifacts twice on separate runners and compares hashes.
6. **OpenSSF Scorecard** weekly, with results uploaded as SARIF (`security-events: write` for that job only).
7. **CODEOWNERS** reviewed: `.github/`, `templates/`, `wit/`, `crates/render-core/` and `ui/site-checks/`.
8. **Repository settings for the user to apply** (✅): a ruleset on `main` (PR required; required checks: lint, build, golden, determinism, annotation conformance, harness conformance, templates and supply chain; linear history; no bypass); secret scanning and push protection; private vulnerability reporting on; the `e2e` and `release` environments (the release environment needs a required reviewer and allows `v*` tags only); Actions settings (SHA pinning required; require the lockfile; read-only default token). Write the list as `docs/dev/repo-settings.md` with exact steps.

## Security actions

**M14** (the RustSec gate), **M15** (pins, lockfile and zizmor on this repo), **M21** (cargo-vet, pnpm policies enforced in CI, UI builds in CI), T12.1, T12.2.

## Acceptance criteria

- All CI workflows pass on the PR (the nightly ones triggered manually once with `workflow_dispatch`), with links in the PR.
- `actionlint` and `zizmor` are clean. Every `uses:` is SHA-pinned and `actions.lock` is current.
- `cargo vet` is initialized and passing. `cargo deny check` and `pnpm audit --prod` are clean, or each finding has a recorded decision.
- The reproducible-build job shows identical hashes.

## Documentation

- `docs/dev/ci.md`: what each job proves (map each to its design reference).
- `docs/dev/repo-settings.md`: the settings checklist.
- CHANGELOG: "Internal: complete CI (determinism, conformance, harness, templates, supply chain, fuzzing), SBOMs and reproducible builds."

## Subagents

1. The CI jobs, split by area (conformance and determinism; harness and templates; supply chain and fuzz).
2. SBOM and reproducibility.

## Wrap-up

PROGRESS.md `blocked` (🔒 + ✅). Run `security-reviewer` on the workflows. Open the PR. **Stop.** Ask the user to apply `docs/dev/repo-settings.md` and confirm.
