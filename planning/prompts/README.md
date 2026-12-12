# Driving the build with Claude Code

The project is built phase by phase. Each phase has a prompt file here (`NN-<slug>.md`) that Claude Code runs on its own branch. Each one ends with tests passing, feature docs updated and a PR for you to review. `PROGRESS.md` is the status board.

## Before the first phase

1. Unzip this package at the repo root. It adds `CLAUDE.md`, `.claude/`, `.mcp.json`, `docs/`, `CHANGELOG.md`, `planning/prompts/`, `planning/figma/` and `planning/spikes/`.
2. Make sure `planning/` is current: `planning/ARCHITECTURE_NOTES.md` contains **DEC-15**, and `planning/design/annotation-syntax.md` says "Draft 3, approved". Phase 00 checks this.
3. Install the tools phase 00 asks for. It needs at least `git`, `gh` (signed in), Rust via `rustup`, Python 3.11+, Node LTS with `pnpm`, and Playwright browsers for the UI and spike phases.
4. Start `claude` in the repo. Trust the folder, so the committed permissions in `.claude/settings.json` apply. Approve the `figma` MCP server, then run `/mcp`, choose `figma` and **Authenticate** (see `planning/figma/README.md`).

## Running phases

| Command | What it does |
|---|---|
| `/phase NN` | Runs `planning/prompts/NN-*.md`: checks dependencies and checkpoints, creates `phase/NN-<slug>`, does the tasks, verifies, documents, updates `PROGRESS.md`, opens a PR, stops. |
| `/next-phase` | Refreshes `PROGRESS.md` (marks merged PRs `done`), picks the next eligible phase and runs it. |
| `/figma-checkpoint NN [NN…]` | Checks that the named designs are available and complete; writes `planning/figma/reports/`. |
| `/document-feature <slug>` | Updates a feature doc, `docs/FEATURES.md` and `CHANGELOG.md`. |
| `/spike-report S<NN> <slug>` | Writes a spike findings report. |

**Your part of each phase:** answer checkpoints and review the PR. Claude turns on GitHub auto-merge for each phase PR, so it merges once the required checks on `main` pass. A PR with an open checkpoint (for example a 🔒 sign-off) waits until you clear it. Claude never runs `gh pr merge` and never pushes to `main`. Then run `/next-phase`.

**Plan mode for big phases.** Phases marked "Plan mode: recommended" begin with a plan that you approve before any edits. You can also start such a session in plan mode yourself: press Shift+Tab, type `/plan`, or run `claude --permission-mode plan`.

**One phase per session.** Start a fresh session (or `/clear`) for each phase, which keeps context small. Everything a phase needs is in its prompt file, `CLAUDE.md` and the docs it names. Use git, not `/rewind`, to undo work: `/rewind` doesn't track Bash-only or subagent edits.

**Parallel work.** Phases whose dependencies are all `done` may run in parallel in separate worktrees or clones, for example the spike phases 01–04. Inside a phase, Claude uses subagents for independent tasks.

## Checkpoints

| Mark | Meaning | What you do |
|---|---|---|
| 🎨 | Figma design needed | Add the link to `planning/figma/LINKS.md` (or exports), then reply. Claude runs `/figma-checkpoint`. |
| ✅ | Your approval or a decision | Answer the question. Claude records it in `PROGRESS.md` "Checkpoint log". |
| 🔒 | Security review | Read the `security-reviewer` summary in the PR and accept it, or ask for fixes. |
| 🧪 | Spike result may change the design | Read the report in `planning/spikes/`. Accept the verdict, or decide the design change it proposes. |

At a checkpoint Claude stops, summarizes, lists exactly what it needs, and waits. Only your own reply clears a checkpoint.

## Order

| Section | Phases |
|---|---|
| Bootstrap | 00 |
| Early spikes (iteration 0) | 01–04 (S01–S17) |
| Foundation | 05–07: model and store, render-core core and WIT, module host and determinism |
| render-core features | 08–13: annotations, sanitizer, citations and excerpt storage, transclusion, page assembly and slots, assets and the full build |
| Editor service and preview | 14–15 |
| UI | 16–21: shell, editor kit, blog reader, blog editor, references, default SPA |
| Publishing | 22–25: check harness and templates, GitHub setup, publish pipeline, Save UI |
| Modules, feeds, transclusion UI | 26–28 |
| Hardening and release | 29–32: STRIDE sweep, DevSecOps, installers, v0.1 |
| Iteration 2 | 40–44: composites, external excerpts, capture extension, incremental builds, references library |

The dependency for each phase is in `PROGRESS.md` and at the top of each prompt.

## Decisions already taken (no checkpoint needed)

DEC-15 (2026-12-11) settled the questions left open by the design package:

- **Annotation spec draft 3 is approved.** This includes image-form citations `![locator](cite:key)` and the adjacent-APA-citation merge (N-CITE-GROUP; cases v40–v43).
- **References are per entry.** A site-wide library comes in iteration 2 (phase 44).
- **External excerpts are iteration 2** (phase 41). Iteration 1 only reads, validates and renders the `excerpts` storage format.
- **Entry files** are `_source/path/to/entry.md`.
- **Drafts:** media used only by drafts stay local; marking a live entry as draft takes it offline at the next Save.
- **Images:** always emit width and height, lazy-load images further down the page, and warn about large files.
- **Local pre-flight:** after local findings, offer a **confirmed** "Push anyway".

## Running headless (optional)

Phases can run non-interactively, for example on a build machine. Checkpoints still stop the run, and pushes and PRs still need permission. Allow them explicitly, or review and push yourself afterwards.

```sh
# run one phase; stop at the first checkpoint
claude -p "/phase 05" \
  --permission-mode acceptEdits \
  --allowedTools "Read,Edit,Write,Grep,Glob,Bash(cargo *),Bash(git status *),Bash(git diff *),Bash(git add *),Bash(git commit *),Bash(git switch *)" \
  --output-format json > target/phase-05.json

# continue the same session after answering a checkpoint
claude -p --continue "Checkpoint answer: <your decision>. Continue the phase."
```

Don't use bypass modes. `.claude/settings.json` deliberately doesn't set one, and project settings ignore `bypassPermissions`.
