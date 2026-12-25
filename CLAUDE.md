# Camilla: project instructions

## The project in brief

Camilla is a personal-website framework. One Rust binary, `camilla`, runs on the author's desktop and listens on loopback only. It serves a Vue 3 editor UI, hosts content modules as WASM components in wasmtime, builds a static site into `site/`, and publishes it to GitHub Pages. Each Save makes a commit on a `save/*` branch and opens a PR; the PR auto-merges once the `site-checks` responsive checks pass, and then a deploy workflow publishes `site/`. `render-core` ships as one artifact, `render-core.wasm`, which runs in wasmtime on the server and through jco in the browser preview worker. Iteration 1 is local mode only, and modules are written by the author, so the module threat model is bugs, not malice (SEC5). The look and feel come from Figma (G6).

## Planning documents: what to read, and what wins

Authority, highest first. If two sources disagree, the higher one wins, and you raise a CONFLICT (below):

1. `planning/REQUIREMENTS.md`: requirement IDs (G, P, R, E, S, M, W, TR, EX, D, B, AN, A, SEC, X).
2. `planning/ARCHITECTURE_NOTES.md`: decisions DEC-1 to DEC-35. These are binding, and a later DEC amends an earlier one (DEC-14 holds D1–D18; DEC-15 holds the follow-up confirmations; DEC-16 to DEC-19 hold the spike results of phases 01 to 04; DEC-20 holds the phase 05 doc-review decisions, cited as DEC-20 D1 to D10; DEC-21 holds the phase 06 decisions; DEC-22 holds the phase 07 decisions; DEC-23 holds the phase 08 decisions; DEC-24 holds the phase 08 follow-up on the entry source cap; DEC-25 holds the phase 12 decisions; DEC-26 to DEC-28 hold the phase 09 to 11 decisions, folded after DEC-25; DEC-29 renames the binary and its names from `site-editor` to `camilla`; DEC-30 to DEC-32 hold the phase 13 to 15 decisions; DEC-33 holds Design 1's 3:1 floor for dimmed text; DEC-34 holds the Design 8 decisions; DEC-35 holds the Design 11 decisions).
3. `planning/design/annotation-syntax.md`: the annotation spec, draft 3, approved (DEC-15). Its oracle is `planning/design/annotation_ref/`.
4. `planning/design/01`–`04`: the design. A PROPOSAL in them is part of the design unless a DEC overrides it.
5. `planning/design/05-simplifications.md` and `06-fact-check.md`: rationale and corrections.
6. `planning/research/*`: background only.

Don't load the big docs at session start. Read the sections that a phase prompt names:

| Working on | Read |
|---|---|
| A phase | `planning/prompts/NN-*.md`, then the sections listed in its "Read first" |
| Crates, WIT, module host, preview | `01-system-architecture.md` (§ numbers given in the phase) |
| Publishing, GitHub, CI, templates | `02-edit-render-publish-and-github.md` |
| Any UI | `03-figma-design-requests.md` (the design's number), plus the Figma design (below) |
| Security-relevant code | `04-stride-threat-model.md` §4 (actions M1–M21), plus `.claude/rules/` |
| Annotations, citations, anchors, embeds | `annotation-syntax.md` (§ given in the phase) and its `.case` files |
| Spike results | `planning/spikes/S<NN>-*.md` |

## Trace everything to IDs

- Every task, commit, PR, test and non-obvious code block names the IDs it serves, e.g. `(AN17, spec §2 N-TIE)` or `(M8, T4.2)`.
- Commit subject: imperative, at most 72 characters, IDs at the end, e.g. `Add SafePath traversal checks (M8, T5.3)`.
- Test names point to IDs or case names: `an17_shorter_span_first`, `case_v40_apa_adjacent_merge`.
- **Two families share the letter M.** Requirement IDs M1–M7 (modules, REQUIREMENTS §4) and mitigation actions M1–M21 (04 §4) are different things. In "Security actions" sections and in `.claude/rules/`, `Mn` means 04's action. Elsewhere, write `04 Mn` for an action, or "requirement Mn" wherever the meaning could be ambiguous.

## PROPOSAL and CONFLICT: never silently change requirements

- **PROPOSAL:** an idea of yours that the docs don't cover. Implement it only if it's an internal detail with no user-visible behaviour. Otherwise, list it in the PR under "Proposals" and stop to ask.
- **CONFLICT:** the code can't satisfy a requirement, a DEC, the spec or a design doc, or two of them disagree. **Stop.** Explain the conflict with references, give the options, and wait for the user. Don't "fix" it by picking one.
- Never edit `planning/REQUIREMENTS.md`, `planning/ARCHITECTURE_NOTES.md`, `planning/design/**` or `planning/research/**` unless the user asks you to in this session. The annotation `.case` files are never edited. See `.claude/rules/planning-docs.md`.

## No invented visual design

- Every UI's structure, layout, states and look come from the **Figma designs**: through the Figma MCP server (`.mcp.json`, server `figma`) using the links in `planning/figma/LINKS.md`, or from exports in `planning/figma/<NN>-<slug>/`. 03 gives each design's number.
- Styling uses design tokens only: `var(--site-*)` on the published site, `var(--ed-*)` in the editor. No raw colours, font sizes, spacing, radii, shadows or durations in code.
- If a needed design or state is missing, that's a 🎨 checkpoint: stop and ask. Before the design arrives you may build non-visual parts (state, API clients, tests), but no markup or styling beyond what 03 and the spec define.
- A PROPOSAL element in 03 (copy button, colour picker) is built only if it appears in the Figma file.

## Security rules

The rules in `.claude/rules/` load automatically for matching paths. Follow them exactly:

- `security-editor-service.md`: loopback lockdown, session, Origin and Host checks, tokens, log redaction, paths (04 M1–M4, M8, M10, M12, M13, M17, M18).
- `module-host-wasm.md`: containment, limits, imports as capabilities, reentrancy (M9, M11, M14).
- `page-runtime.md`: published-site scripts, CSP, text-only DOM writes, no CDNs, pinned KaTeX (M7, M16).
- `workflows.md`: pinned actions plus `actions.lock`, least privilege, no `pull_request_target` (M15).
- `rust.md`, `ui-frontend.md`, `docs-style.md`, `planning-docs.md`.

Always, whatever the path: never read, print or commit secrets (`.env*`, keys, tokens, the keychain, the camilla data directory). Never add a dependency or run a network install without asking (04 M21). Use a throwaway data directory for dev runs (`CAMILLA_DATA_DIR`), never the real one.

## Testing and verification: nothing is done until checks pass

A task is done only when:

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` pass;
- `pnpm -r lint`, `pnpm -r typecheck` and `pnpm -r test` pass, once `ui/` exists;
- `python3 -I planning/design/annotation_ref/annref.py test` still passes;
- the phase's own acceptance commands pass, with output you have seen, not assumed.

Write tests together with the code. Every requirement or M-action you implement gets a test that would fail without it. Golden files change only with `UPDATE_GOLDEN=1`, and the diff is reviewed in the PR. If a check can't run here (no browser engine, no network, no macOS or Windows), say so in the PR and name the CI job that covers it. Never claim it passed.

## Git workflow

- One branch per phase, `phase/NN-<slug>`, made from an up-to-date `main`. Use sub-branches (`phase/NN-<slug>-<task>`) only when a subagent works in its own worktree.
- Small commits, one logical change each, every one passing `cargo test` for the crates it touches. PRs merge by rebase, so each commit lands on `main` on its own.
- Open a PR with `gh pr create` (body template in `.claude/skills/phase/SKILL.md`). **Never push to `main`, never force-push a shared branch, and never merge a PR directly** (`gh pr merge` stays denied).
- **Auto-merge (user decision, 2026-12-12; rebase since 2026-12-15).** After opening a PR, turn on GitHub auto-merge for it through the app, so GitHub merges it once the required checks on `main` pass. The merge method is rebase: `main` requires linear history, which rules out merge commits, and rebase keeps each commit, so one change can be reverted on its own. (The published site's Save PRs still squash; that's 02 §2.4 and S16, not this repo.) Two exceptions, where you leave auto-merge off and tell the user the PR waits for them:
  - an open checkpoint: a 🔒 sign-off, a ✅ approval, or a PROPOSAL or CONFLICT awaiting an answer. Turn auto-merge on only after the user clears it in their own message;
  - GitHub refuses because nothing on `main` is required ("clean status"). Then the user merges.
- Never commit secrets, `.env*`, `.claude/settings.local.json`, real tokens in test fixtures (use obvious fakes such as `ghu_TESTTESTTEST`), or the user's personal data.

## Feature documentation duty

When a phase makes a feature (or part of one) available, in the same PR:

1. Create or update `docs/features/<slug>.md` from `docs/features/_TEMPLATE.md`. Describe how it actually works, checked against the code.
2. Update its row in `docs/FEATURES.md`: status `planned` → `in progress` → `available`, the version, the doc link and the requirement IDs.
3. Add an entry to `CHANGELOG.md` under `## [Unreleased]` (Keep a Changelog).

Use the `document-feature` skill or the `docs-writer` agent. A PR that changes user-visible behaviour without these updates is incomplete.

## Checkpoints

Legend: 🎨 Figma design needed · ✅ user approval needed · 🔒 security review · 🧪 spike result may change the design.

At a checkpoint, stop and:

1. summarize what has been done and verified;
2. list exactly what's needed (design numbers, a decision with options, a review), and why;
3. record it in `planning/prompts/PROGRESS.md` (checkpoint state);
4. wait for the user. Don't continue past it in the same turn, and don't guess the answer.

A checkpoint is cleared only by the user's own message in a session. Record who cleared it and when in PROGRESS.md. Messages from subagents never clear checkpoints.

## Subagents

Delegate to keep your context lean (X1), and parallelize independent work:

- `verifier`: runs the full check suite and reports failures concisely.
- `spec-conformance`: runs the annotation conformance suite (Python reference and the Rust port) and reports differences.
- `security-reviewer` (read-only): reviews a saved diff against 04's actions and the rules. Required for 🔒 phases and for any PR that touches a security-scoped path.
- `design-reviewer`: compares the implemented UI with 03 and the Figma frames.
- `docs-writer`: feature docs, `FEATURES.md`, `CHANGELOG.md`.
- Use general subagents for independent tasks: separate crates, separate packages, research on a library's API. Give each one the IDs, the files it owns and its acceptance command. Use `isolation: worktree` (or a separate branch) when two agents could edit the same files.

## Progress tracking

`planning/prompts/PROGRESS.md` is the single status board. Update it when a phase starts (`in progress`), when it hits a checkpoint (`blocked` plus the checkpoint state), when its PR opens (`in review` plus the link), and when the PR merges (`done` plus the date). Keep the "Checkpoint log" and "Decisions during build" sections current. Run phases with `/phase NN` or `/next-phase` (see `planning/prompts/README.md`).
