---
description: Read planning/prompts/PROGRESS.md, refresh the status of phases in review, pick the next eligible phase and run it with the phase procedure. Use only when the user asks to continue with the next phase.
disable-model-invocation: true
---

# Start the next eligible phase

1. **Refresh.** Read `planning/prompts/PROGRESS.md`. For every row marked `in review` that has a PR link, run `gh pr view <n> --json state,mergedAt`. If the PR has merged, set the row to `done` with the merge date (YYYY-MM-DD). If it was closed without merging, set it to `blocked` and note it.
2. **Resume first.** If a phase is `in progress`, or `blocked` on a checkpoint that the Checkpoint log now shows as cleared, choose that one.
3. **Otherwise choose** the lowest-numbered `not started` phase in the current iteration section whose **Depends on** phases are all `done`.
   - Spike phases 01–04 depend only on 00 and may run in any order.
   - If the chosen phase has a 🎨 checkpoint, check `planning/figma/LINKS.md` for its designs first. If they aren't there yet, say so, and offer the next eligible phase that needs no missing design. Don't start a phase you know will block at once unless the user wants that.
   - Iteration 2 phases (40+) are eligible only after phase 32 is `done` **and** the user says to start iteration 2.
4. **Announce** in one or two lines: which phase, why it's next, and which checkpoints it has.
5. **Run it:** read `.claude/skills/phase/SKILL.md` and follow its procedure with that phase number.

If nothing is eligible, list each blocked phase with what it's waiting for (a PR review, a design number, an approval) and stop.
