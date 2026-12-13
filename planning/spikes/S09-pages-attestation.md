# S09 · Attesting the Pages artifact

Phase: 03 · Date: 2026-12-12 · Verdict: confirmed

## Question

02 §4.6, Attestation: "`actions/attest` v4 with `subject-path` is documented, but GitHub's docs don't describe attesting the Pages artifact specifically, and `deploy-pages` does not verify attestations. **Spike:** verify the artifact path (`${{ runner.temp }}/artifact.tar` is an implementation detail of `upload-pages-artifact`; pin it from the action's source or use the `artifact_id` output)." The phase adds: verify the result with `gh attestation verify`. (00-overview early spike #9.)

## Why it matters

- **Phase 22** writes the `site-deploy.yml` template.
- **Phase 23** turns on Pages and the `github-pages` environment (J1.5.5).
- **DEC-11** makes `site-deploy.yml` the only path to Pages.
- **04's supply-chain actions** rely on the attestation to tie the deployed bytes to the workflow on `main`.

## Setup

- **Repo:** sandbox repo `site-spike-pldu` (public, owner `fivebluepetals`). Pages was turned on with `POST /repos/{o}/{r}/pages {"build_type": "workflow"}` (201).
- **Workflow:** `spikes/03-github/site/.github/workflows/site-deploy.yml`, shaped like 02 §4.6:
  - top-level `permissions: {}`;
  - a `package` job with `contents: read`, `id-token: write`, `attestations: write`;
  - a `deploy` job with `pages: write`, `id-token: write` and `environment: github-pages`;
  - a verify step that sets `has_site=false` when there's no `site/index.html` (bootstrap commit A).
- **Actions, pinned by SHA:**
  - `actions/checkout` v7.0.1 `3d3c42e5…`
  - `actions/upload-pages-artifact` v5.0.0 `fc324d35…`
  - `actions/attest` v4.2.2 `1e69f48a…` with `subject-path: ${{ runner.temp }}/artifact.tar`
  - `actions/deploy-pages` v5.0.1 `368f8252…`
- **Checks:** both workflows pass actionlint and zizmor.
- **Local tools:** `gh` 2.106.1, signed in as the sandbox account under a separate `GH_CONFIG_DIR`.

## Method

1. Read `upload-pages-artifact` v5.0.0's `action.yml` at the pinned SHA, to find where the tar is written and what `artifact_id` is (`research-notes.md` §7).
2. Push commit A (no `site/`) to `main`, then watch the `site-deploy` run.
3. Merge a PR that adds `site/index.html` (S06 PR #1, squash commit `df84741`), then watch the `site-deploy` run.
4. `GET https://fivebluepetals.github.io/site-spike-pldu/`.
5. `gh run download <run> -n github-pages`, which unpacks the stored zip into `artifact.tar`.
6. `gh attestation verify artifact.tar -R fivebluepetals/site-spike-pldu --format json`.
7. `GET /repos/{o}/{r}/environments` and `…/environments/github-pages/deployment-branch-policies`.

## Results

| Step | Observation |
|---|---|
| 1 | The tar is written with `-cvf "$RUNNER_TEMP/artifact.tar"` (`action.yml` line 36) and uploaded from `${{ runner.temp }}/artifact.tar` (line 87). `artifact_id` is the Actions artifact id, **not a digest**, so it can't be an attestation subject. The stored artifact is a zip that contains `artifact.tar`. |
| 2 | The `site-deploy` run on commit A concluded `success` (has_site false). Job-level conclusions weren't recorded. |
| 3 | Run `49062031174` on `df84741`: `success`. A later run on PR #2's merge commit `5bb4f10` also passed. |
| 4 | **200** `text/html; charset=utf-8` at `https://fivebluepetals.github.io/site-spike-pldu/` |
| 5 | `artifact.tar`, 10,240 bytes, entries `./` and `./index.html`; sha256 `8d7b4483…2b53` |
| 6 | **exit 0**. Predicate `https://slsa.dev/provenance/v1`; subject digest `sha256:8d7b4483…2b53` (matches step 5); signer `…/site-spike-pldu/.github/workflows/site-deploy.yml@refs/heads/main`, source ref `refs/heads/main`, run `…/actions/runs/49062031174/attempts/1` |
| 7 | GitHub **created `github-pages` itself** when Pages was turned on: `custom_branch_policies: true`, `protected_branches: false`, one policy `{name: "main", type: "branch"}` |

## Verdict

**Confirmed.** `actions/attest` with `subject-path: ${{ runner.temp }}/artifact.tar` attests exactly the tar that `deploy-pages` publishes. `gh attestation verify` on the downloaded tar passes, and names the deploy workflow on `main` as the signer.

The path is an implementation detail of `upload-pages-artifact`, but the action is pinned by SHA, so the path is fixed for that pin. `artifact_id` can't replace it.

Turning on Pages with `build_type: workflow` already limits `github-pages` to `main`, so J1.5.5 needs no extra call.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 02 §4.6 | Confirmed: keep `subject-path: ${{ runner.temp }}/artifact.tar` and drop the "use the `artifact_id` output" alternative (it's not a digest). The template comment cites the line numbers in the pinned `action.yml`. A template upgrade that bumps `upload-pages-artifact` re-checks the path. If it moved, `attest` fails because the file is missing, so the failure is loud. | PROPOSAL | 22 |
| 02 J1.5.5 | Pages with `build_type: workflow` creates `github-pages` limited to `main`. The editor **verifies** the branch policy (`GET …/deployment-branch-policies`) instead of setting it. | PROPOSAL | 23 |
| 02 §4.6 | `actions/checkout`'s current release is **v7** (v7.0.1); the template's comment says v6. Pin v7 in `actions.lock` at phase 22. | PROPOSAL | 22 |
| 02 §4.6 | The spike printed the tar's sha256 in the log, which makes debugging easier. Optional for the template. | PROPOSAL (internal detail) | 22 |

## Fallback (if refuted)

Not needed.

## Follow-ups

- **Phase 22:** with no `site/`, check that the `deploy` job is *skipped* and not failed. The spike saw the run as `success` but didn't record the job conclusions.
- **Private repos:** attestations need Enterprise Cloud there, as 02 §4.6 already says. Not tested.

## Sources

- https://github.com/actions/upload-pages-artifact/blob/fc324d3547104276b827a68afc52ff2a11cc49c9/action.yml
- https://github.com/actions/attest (v4.2.2)
- https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations
- https://cli.github.com/manual/gh_attestation_verify
- `spikes/03-github/research-notes.md` §7
