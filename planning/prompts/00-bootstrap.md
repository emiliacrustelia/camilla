# Phase 00 · Repository bootstrap

**Iteration:** 1 · **Depends on:** — · **Branch:** `phase/00-bootstrap` · **Plan mode:** optional
**Checkpoints:** ✅ planning docs synced (start)

## Goal

Turn the repo (MIT LICENSE, Rust `.gitignore`, `planning/`, this prompt package) into an empty but buildable Cargo workspace with CI for lint, tests and the annotation oracle, plus the project hygiene files. No product code yet.

## Read first

- `CLAUDE.md` (already loaded).
- 01 §1.2 (workspace layout: crates, `wit/`, `modules/`, `ui/`, `xtask`).
- 02 §5.1 (framework CI table), §5.5 (`SECURITY.md`), §4.8 (hardening rules, which also apply to this repo).
- 04 M21 (dependency hygiene).
- `.claude/rules/workflows.md`, `.claude/rules/rust.md`.

## Preconditions and checkpoints

- ✅ **Planning docs synced.** Check that:
  - `planning/ARCHITECTURE_NOTES.md` contains "DEC-15";
  - the status line of `planning/design/annotation-syntax.md` reads "Draft 3, approved";
  - `python3 -I planning/design/annotation_ref/annref.py test` ends with `N/N cases pass` (94/94 at DEC-15).

  If any check fails, stop and ask the user to copy the current planning docs into `planning/`.
- Tools present (report versions; ask the user to install what's missing): `git`, `gh` (`gh auth status`), `rustup`/`cargo`, `python3` ≥ 3.11, `node` LTS, `pnpm`. Playwright browsers are needed from phase 01; just note whether they're installed.

## Tasks

1. **Ignore files.** Append to `.gitignore` (keep the existing content): `.claude/settings.local.json`, `.env`, `.env.*`, `*.pem`, `*.key`, `node_modules/`, `dist/`, `coverage/`, `/out/`, `*.cwasm`, `/.site-editor-dev/` (dev data dirs, CLAUDE.md "Security rules"), `/spikes/**/target/`.
2. **Toolchain.** `rust-toolchain.toml` pinned to the current stable version (record it), with components `rustfmt` and `clippy` and target `wasm32-unknown-unknown`.
3. **Workspace.** Root `Cargo.toml`:
   - `members = ["crates/*", "xtask"]`, `exclude = ["spikes"]`;
   - `[workspace.package]` with edition 2024, `license = "MIT"` and `repository`;
   - `[workspace.lints]` with `unsafe_code = "forbid"` (crates opt out per `rust.md`) and the clippy baseline.

   Create `crates/` (empty, plus a `.gitkeep`), `wit/`, `modules/`, `tests/`, `templates/`, `spikes/` and `docs/dev/`.
4. **xtask.** `xtask/` with `.cargo/config.toml` alias `xtask = "run --package xtask --"` and the subcommand `cargo xtask ci`, which runs fmt, clippy, test and the annotation oracle in order and stops at the first failure. Later phases add `build-wasm`, `check-imports`, `conformance`, `dist` and `test-modules`.
5. **Supply chain.** `deny.toml` for cargo-deny:
   - licenses: allow MIT, Apache-2.0, BSD-2/3-Clause, ISC, Zlib, Unicode-3.0, MPL-2.0;
   - sources: crates.io only;
   - advisories: deny.

   Ask before installing `cargo-deny`.
6. **CI** `.github/workflows/ci.yml` (02 §5.1 subset), following `workflows.md`:
   - jobs `lint` (fmt, clippy), `test` (`cargo test --workspace --locked` on ubuntu-24.04), `annotation-oracle` (the Python checker), and `workflow-lint` (actionlint + zizmor);
   - `permissions: {}`, per-job `contents: read`, SHA-pinned actions with version comments, `persist-credentials: false`, timeouts.

   Look up the SHAs with `gh api` (asks permission). Generate `.github/workflows/actions.lock` with GitHub's documented lockfile tooling (see 02 §4.8 Sources; verify the exact command first). If the tooling isn't available, note it as a follow-up for phase 30. Don't invent a format.
7. **Dependabot** `.github/dependabot.yml`: `cargo`, `github-actions` (and `npm` for `/ui` once it exists, phase 15), each with a cooldown (02 §5.1). This is the framework repo; D17's "no Dependabot" applies only to site repos.
8. **Ownership and policy.**
   - `.github/CODEOWNERS` covering `.github/`, `templates/`, `wit/` and `crates/render-core/`, owned by the repo owner's login (`gh repo view --json owner`).
   - `SECURITY.md` per 02 §5.5: private vulnerability reporting, 7-day acknowledgement, 90-day disclosure, the latest minor release supported, scope.
9. **README.md** (root, short): what Camilla is, the current status ("in development; see `planning/prompts/PROGRESS.md`"), and links to `planning/README.md`, `docs/FEATURES.md` and `CHANGELOG.md`. No visual claims.
10. **Package check.** Validate `.claude/settings.json` and `.mcp.json` with `python3 -I -m json.tool`. Confirm the skills appear (`/phase`, `/next-phase`, `/figma-checkpoint`, `/document-feature`, `/spike-report`) and the agents are listed. Tell the user how to authenticate the `figma` MCP server (`planning/figma/README.md`).
11. **Settings advice** (the user applies these; Claude doesn't change repo settings). In the PR body, list the recommended `main` ruleset for this framework repo (PR required, CI checks `lint`, `test` and `annotation-oracle` required, linear history, no bypass), plus secret scanning and push protection. Phase 30 finalizes this.

## Security actions

- M21 (start): `--locked` everywhere; cargo-deny config; Dependabot cooldown.
- M15 (framework repo): SHA pins, the lockfile, least-privilege CI.

## Acceptance criteria

- `cargo xtask ci` passes (fmt, clippy `-D warnings`, test, oracle 94/94 or the current count).
- `cargo build --workspace --locked` passes, and `Cargo.lock` is committed.
- `actionlint` and `zizmor .github/workflows` are clean (or the CI job is green after the push; say which).
- `python3 -I -m json.tool .claude/settings.json` and `python3 -I -m json.tool .mcp.json` succeed.
- `git status` shows no ignored secrets and no `settings.local.json`.

## Documentation

- `CHANGELOG.md` (Unreleased → Changed): "Internal: repository scaffolding, CI and security policy."
- `docs/FEATURES.md`: no status changes.
- `planning/prompts/PROGRESS.md`: phase 00 row.

## Subagents

None needed. Use `verifier` for the final check.

## Wrap-up

Update PROGRESS.md (`in review`, PR link). Push and open the PR (title "Phase 00: Repository bootstrap"). Stop. Remind the user that phases 01–04 (spikes) can run next in any order, and that phase 03 needs a sandbox GitHub account (✅).
