# Phase 29 · Hardening: STRIDE actions sweep

**Iteration:** 1 · **Depends on:** 20, 21, 25, 27, 28 (all iteration-1 features) · **Branch:** `phase/29-hardening` · **Plan mode:** recommended
**Checkpoints:** 🔒 at the end (the user's security sign-off for iteration 1)

## Goal

Go through every iteration-1 mitigation action in 04 §4 (M1–M21) and check, with evidence, that each is implemented, tested by its "Verification" test, and documented. Close the gaps. Write the security documentation, including the accepted residual risks.

## Read first

- 04 in full: §0 (rating), §1 (trust boundaries), §2 (threat tables), §3 (top 10), §4 (actions with Status and Verification), §4.1 (cheap now), §4.2 (accepted lows), §5 (assumptions, residual risks RR1–RR8, hosted-editor notes).
- 02 §2.6, §4.8, §5.5.
- `.claude/rules/*`.

## Preconditions and checkpoints

None at the start. Every feature phase must be `done`.

## Tasks

1. **Mitigation matrix** `docs/security/mitigations.md`: one row per action M1–M21 with the threats it addresses, When (It1, Pre-3P, Later), the status in the code (done, partial, not applicable in It1, deferred), **the test names that verify it** (from 04 §4's Verification column), the files, and the residual. Use subagents to collect the evidence boundary by boundary.
2. **Close the gaps.** For every It1 action that's partial or untested, implement or test it now. At minimum, check:
   - **M1:** the matrix test on Linux **and Windows** (the Windows pipe DACL, `PIPE_REJECT_REMOTE_CLIENTS`); a second OS user;
   - **M2:** the full canary run (logs, `state/`, `.git/config`, dumps, argv, the change feed, panic output) across setup, publish and logout;
   - **M3:** `vue/no-v-html`; Trusted Types report-only; the injection end-to-end test;
   - **M4:** top-level `/p/` resources run with origin `"null"`; no message after the frame navigates; pre-flight frames too;
   - **M5 (It1 part):** a test module calling `/api/v1/publish` fails; `services` clones;
   - **M6:** the gadget corpus, idempotence, the reparse differential in three engines;
   - **M7:** a CSP violation fails check 12; hostile `index.json` and `fragments.json`; `cite-popup` clones only;
   - **M8:** the traversal corpus including Windows; a symlinked-clone fixture;
   - **M9:** the quadratic corpus hits the deadline or `E-BUDGET`;
   - **M10:** a mismatched head is refused (mock);
   - **M11:** a tampered `.sitemod` is refused; `core.*` reserved; hash at every load;
   - **M12:** the draft fixture is absent everywhere; GPS is stripped losslessly; the notice text; pre-flight before push;
   - **M13:** `doctor` flags elevated permissions; publishing works with the reduced set;
   - **M14:** the `Config` assertion test; the RustSec gate (wired into CI in phase 30);
   - **M15:** zizmor and actionlint clean; the lockfile-staleness check;
   - **M16:** the macro corpus within budget; checksums of the vendored KaTeX;
   - **M17:** `doctor` checks DNS and verification;
   - **M18:** the SSRF suite;
   - **M20 (It1 part):** the banner test (built in phase 31; mark it pending here if needed);
   - **M21:** an unapproved build script fails the install; the cargo-vet set-up is pending phase 30;
   - **M19:** not applicable in iteration 1 (EX5 is iteration 2).
3. **Cheap-now items** (04 §4.1): confirm the audit log (T1.5), the 0700 directories (T5.5), serializable `editor-api` messages, and the MessageChannel protocol.
4. **Fuzzing:** confirm the fuzz targets exist (parser, sanitizer profiles, TOML header, `.sitemod` unpacking, the image metadata stripper; 02 §5.1). Run each for a short local session if cargo-fuzz is available (ask first). Nightly CI comes in phase 30.
5. **Full-tree review:** run `security-reviewer` on the diff from the first commit to `HEAD`, split by boundary (TB1–TB14 groups), and fix or record each finding.
6. **Security documentation:**
   - `docs/security/README.md`: the threat model summary (the boundaries, the top risks after mitigation), the assumptions (04 §5.1, including the recommended **dedicated browser profile**), and the **residual risks RR1–RR8 accepted** (RR2: Save is public at once, accepted by D11);
   - **RR6:** install no third-party modules until the Pre-3P actions ship (the module docs say so too);
   - what's deferred (SEC1, the hosted editor's differences, 04 §5.3).
7. **Update `SECURITY.md`** if the supported versions or scope changed.

## Security actions

All iteration-1 actions M1–M18, M20 and M21 (M19 is iteration 2): verified, or completed and verified.

## Acceptance criteria

- `docs/security/mitigations.md` exists. Every It1 action is "done" with at least one named, passing test, or "deferred" with the user's agreement recorded.
- `cargo test --workspace --locked` and `pnpm -r test` pass; the Windows M1 and M8 tests pass in CI (or name the job).
- `security-reviewer` over the whole tree: no High or Medium findings left without a decision.

## Documentation

- `docs/security/README.md` and `docs/security/mitigations.md` (new).
- Each feature doc's "Security notes" checked against the final controls.
- CHANGELOG (Security): one line per control added or fixed in this phase.

## Subagents

Evidence collection splits by boundary group:

- TB1–TB3 (ingress, editors, preview);
- TB4 (wasm);
- TB5–TB7 (secrets, GitHub, Actions);
- TB8–TB9 (runtime, fetch);
- TB11–TB14 (installers, supply chain, local, LAN).

Each subagent reports the actions, tests and gaps for its group. You decide the fixes.

## Wrap-up

PROGRESS.md `blocked` (🔒). Open the PR with the matrix and the review summary. **Stop for the user's 🔒 sign-off.** Any residual risk the user rejects becomes a task before release.
