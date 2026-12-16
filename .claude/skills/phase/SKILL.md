---
description: Run one numbered phase prompt from planning/prompts (for example "/phase 08"). Checks dependencies and checkpoints, works on a phase branch, verifies, documents features, updates PROGRESS.md and opens a PR, then stops for review. Use only when the user asks to run a phase.
argument-hint: <NN>
disable-model-invocation: true
---

# Run phase $0

Follow these steps in order. Stop at the first checkpoint you can't clear, as CLAUDE.md "Checkpoints" describes.

## 1. Locate and read

1. Find the phase file: `planning/prompts/$0-*.md`. If no file or more than one matches, stop and list what exists.
2. Read the phase file in full, then its row in `planning/prompts/PROGRESS.md`.
3. Read only the sections listed under **Read first**. Use subagents to summarize long sections if your context is filling up.

## 2. Check eligibility

1. Every phase under **Depends on** must have status `done` in PROGRESS.md. If one is `in review`, check its PR with `gh pr view <n> --json state,mergedAt`; if it has merged, update the row to `done` with the merge date. Otherwise stop and name the blocking phases.
2. If this phase is already `in progress`, resume it: read the branch's commits (`git log main..HEAD --oneline`) and continue from the first unfinished task.

## 3. Clear the start checkpoints

For each item under **Preconditions and checkpoints**:

- 🎨 **Figma:** follow `.claude/skills/figma-checkpoint/SKILL.md` for the listed design numbers. If any design is missing or incomplete, stop.
- ✅ **Approval:** look for a recorded approval in PROGRESS.md "Checkpoint log". If there is none, stop and ask the exact question the phase gives, with its options.
- 🧪 **Spike:** check that the named `planning/spikes/S<NN>-*.md` files exist and that their verdict was accepted in the Checkpoint log. If a verdict changed the design, check that the phase file's assumptions still hold; if not, raise a CONFLICT.
- Other preconditions (tools, accounts, files): verify them with a command where possible.

## 4. Branch and plan

1. `git fetch origin`, then create or switch to `phase/$0-<slug>` from the current `origin/main`. Never work on `main`.
2. Mark the phase `in progress` in PROGRESS.md.
3. If the phase says **Plan mode: recommended**, write a plan before editing anything: tasks, then files, then tests, with IDs. Present it and wait for approval. (The user can also start the session in plan mode with Shift+Tab or `/plan`.)

## 5. Execute

1. Do the **Tasks** in order. Hand independent tasks to subagents as the phase's **Subagents** section suggests. Give each subagent the IDs, its files and its acceptance command.
2. Commit after each task: small commits, IDs in the subject.
3. Implement each item in **Security actions**, with the verification test named in 04 §4.
4. A PROPOSAL or CONFLICT stops you, as CLAUDE.md describes.

## 6. Verify

1. Run every command in **Acceptance criteria**, plus the standing checks in CLAUDE.md. Use the `verifier` agent for the full suite, and `spec-conformance` when render-core or the spec cases are involved.
2. Everything passes, or you stop and report. Don't weaken a test to make it pass.

## 7. Reviews

- If the phase has 🔒, or the diff touches a path covered by `security-editor-service.md`, `module-host-wasm.md`, `page-runtime.md` or `workflows.md`: save the diff with `git diff origin/main...HEAD > target/review/phase-$0.diff`, then run the `security-reviewer` agent on it. Fix its findings, or list them in the PR for the user's decision.
- If the phase builds UI, run the `design-reviewer` agent on each screen it changed.

## 8. Document

For each feature in **Documentation**, follow `.claude/skills/document-feature/SKILL.md` (or delegate to `docs-writer`): the feature doc, the `docs/FEATURES.md` row and the `CHANGELOG.md` entry.

## 9. Wrap up

1. Update PROGRESS.md: status `in review`, checkpoint state, PR link (after step 3 below), and notes.
2. Push the branch. This asks permission: say what you're pushing.
3. Open the PR with `gh pr create --base main --title "Phase $0: <title>" --body-file target/review/pr-$0.md`, using the template below.
4. Turn on auto-merge for the PR through the app (merge method: rebase, so each commit lands on `main` on its own; `main` requires linear history), unless a checkpoint is still open (🔒 sign-off, ✅ approval, PROPOSAL or CONFLICT). If it stays off, or GitHub refuses it, say that the PR waits for the user (CLAUDE.md "Git workflow").
5. Stop. Summarize for the user: what was built, the test results, the checkpoints left (for example a 🔒 sign-off), and what the next phase needs (especially Figma designs).

## PR body template

```markdown
## Phase NN: <title>

**Goal:** <one sentence>

### What changed
- <bullets, each with IDs>

### Traces
Requirements: <IDs> · Decisions: <DEC/D IDs> · Spec: <§> · Designs: <NN> · Threats/actions: <T/M IDs>

### Verification
| Command | Result |
|---|---|
| `cargo test --workspace --locked` | pass (N tests) |

Not run here (and the CI job that covers it): <list or "none">

### Security review
<security-reviewer summary, or "not required">

### Docs
<feature docs, FEATURES.md rows, CHANGELOG entries>

### Proposals / conflicts
<list or "none">

### Checkpoints
<cleared and open>
```
