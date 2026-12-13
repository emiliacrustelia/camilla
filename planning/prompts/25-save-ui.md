# Phase 25 · Save UI, local pre-flight, failed checks, recovery

**Iteration:** 1 · **Depends on:** 24 · **Branch:** `phase/25-save-ui` · **Plan mode:** recommended
**Checkpoints:** 🎨 Design 10 (start) · ✅ sandbox end-to-end run with the user (end)

## Goal

Build the author-facing Save flow (Design 10):

- the Save button and dialog with the public notice and the metadata warnings;
- the **local pre-flight runner** in the author's browser, with **Keep editing** and a **confirmed "Push anyway"** (DEC-15);
- the progress sheet;
- the success view and the failed-check panel with screenshots;
- Discard and Recently discarded with Restore;
- Couldn't complete with Run again.

Wire setup step 7 (the first Save), and prove the whole loop on a real sandbox repo.

## Read first

- 03 Design **10** (every frame, including the exact notice text and the Discard confirmation text).
- P2, P3, P5–P8; R7; DEC-12, DEC-13; DEC-14 D9–D13, D15; DEC-15 ("Push anyway" confirmed).
- 01 §7.6 (local pre-flight runner), §6.3 (job states).
- 02 J5, J6, §2.6.
- `planning/spikes/S08-*.md` (which criteria block locally).
- 04 M12(c, d), RR2.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 10`.
- ✅ (at the end) The user runs, or watches, the sandbox end-to-end run (task 7) on their sandbox account. Claude prepares the script and checklist. The user does the GitHub-side steps.

## Tasks

1. **Save button and dialog** (Design 10):
   - the changed entries;
   - **live entries that will go offline** because they are now drafts;
   - a count of drafts and unused files that **stay on this computer** (D9, DEC-15);
   - location and camera warnings per image with **Strip** / **Keep** / **Strip all** (D10);
   - large-file warnings (R7);
   - the **public notice**, verbatim: "Saving publishes this version to your public GitHub repository now, before the checks finish. If the checks fail, it stays visible in the pull request, even after Discard." The private-repo variant drops "public" (04 M12c, RR2);
   - **no** commit-message field;
   - **no excerpt re-check row** (DEC-15: excerpts are iteration 2).
2. **Local pre-flight runner** (01 §7.6, D11):
   - for each changed page, a hidden `sandbox="allow-scripts"` frame loads `/p/{cap}/build/<build-id>/<path>/` at each of the seven P6 widths. The frame is laid out in the viewport under an opaque panel, not off-screen or `visibility: hidden` (DEC-19, S08);
   - the route injects phase 22's probe bundle, adds `crossorigin="anonymous"` to the page's `<script src>` tags and the capability origin next to `'self'` in the page's meta CSP (DEC-19, 🔒); findings come back over a `MessageChannel`;
   - criteria 3–10, 12 and module checks **block**; 1 and 11 are advisory; 2 runs in CI only (confirmed by S08, DEC-19). Pages for 1 and 11 run one frame at a time, and Chromium's native layout shift counts only when the approximation agrees;
   - the runner pauses while the tab is hidden, reruns pages that overlapped a hidden period, and shows the paused state of Design 10 (DEC-19);
   - progress "checking N pages at 7 widths in this browser";
   - the results panel (page × width × criterion, advisory items marked, the note "only checked in this browser");
   - **Keep editing** (default) ends the job `stopped-locally`;
   - **Push anyway** opens a **confirmation step** (DEC-15) stating that CI's checks are authoritative and that the version becomes public at once. Only after the confirmation does it post `local-results: push`;
   - all clear: continue automatically.
3. **Progress sheet:** build, local checks, commit, push, PR, checks per engine with shard progress ("WebKit 3 of 8"), merging, deploying, live, announced in a live region.
4. **Results:**
   - **Success:** a link to the live page and the time.
   - **Failed-check panel:** the grid page × engine × viewport × criterion, filterable; failure cards with screenshots (from Actions artifacts) or the text-only variant; waivable vs non-waivable; the run link; "the live site is untouched"; **Keep editing** or **Discard**. Each finding links to its entry and its P6 preview preset.
   - **Discard confirmation** with the exact text from 03 Design 10.
   - **Recently discarded:** date, entries, days left, preview, **Restore**, restore conflicts (mine / theirs / merge), and a restored toast.
   - **Couldn't complete:** the reason, the run link and **Run again**.
   - A network failure while saving. A note that cancelling once pushed isn't offered.
5. **Entry states:** after a Save the navigator shows *in review* for the entries in an open save, then clears it when the save goes live (05 B6).
6. **Setup step 7:** connect the onboarding wizard's "first Save" step (phase 23) to this flow. The seed site must go **live** before setup continues (02 J1.5.7).
7. **Sandbox end-to-end** (✅ with the user). Write `tests/e2e/sandbox/README.md`, a checklist and a script the user runs with their sandbox account:
   - J1: setup from scratch, first Save live, step-down;
   - J3/J5: create a blog entry with an annotation, citations and a picture with GPS (Strip); Save → live;
   - a local finding → Keep editing → fix → Save;
   - push anyway with a deliberately failing page → CI fails → panel with screenshots → Discard → Restore → fix → Save → live;
   - publish works with the **reduced** permission set (M13 verification);
   - J8.4 connect from a second data directory.

   Record the results (no secrets) in the PR.
8. **Tests:**
   - Playwright against the mock GitHub for every Design 10 flow (happy path; local findings → keep; local findings → **push anyway confirmation**; CI fail → keep → resave → pass; CI fail → discard → restore);
   - the public-notice text asserted verbatim;
   - accessibility (live regions, table semantics, text alternatives for screenshots).

## Security actions

**M12(c)** (the notice) and **M12(d)** (local pre-flight before any push); **M4** (pre-flight frames use the capability route and a `MessageChannel`); **M13** verification (publishing with reduced permissions).

## Acceptance criteria

- `pnpm -r test` passes, and the Save end-to-end tests pass in three engines against mock GitHub.
- `design-reviewer` on Design 10 (laptop, tablet): no major differences.
- ✅ The sandbox end-to-end checklist is completed and recorded, and the user confirms it in the Checkpoint log.

## Documentation

- `docs/features/save-and-publish.md` → **available**. Describe the full flow as built, the dialog, pre-flight, Push anyway, failures, Discard and Restore.
- `docs/features/responsive-checks.md`: local pre-flight vs CI.
- `docs/features/github-setup.md` → **available** (the first Save works).
- `docs/FEATURES.md` rows. CHANGELOG: "Added: Save dialog, local pre-flight checks with a confirmed Push anyway, failed-check panel with screenshots, Discard and 30-day restore (P2, P3, DEC-13, DEC-14 D9–D13, DEC-15)."

## Subagents

1. The local pre-flight runner.
2. The failed-check panel and Discard/Restore UI.
3. The sandbox checklist and script.

You build the dialog and progress sheet.

## Wrap-up

PROGRESS.md `blocked` (✅ sandbox end-to-end). Open the PR. **Stop.** After the user confirms the sandbox run, set the phase to `in review` or `done`.
