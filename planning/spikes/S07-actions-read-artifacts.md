# S07 · Actions: read is enough to download check artifacts

Phase: 03 · Date: 2026-12-12 · Verdict: confirmed

## Question

02 §4.5: "With **Actions: read** (DEC-14 D15, kept after setup, J7) it downloads the `results-*` artifacts: screenshots, the full JSON and traces, for the failed-check panel. **Spike:** confirm the artifact endpoints and that Actions: read suffices (06 #9 unverifiable)." (00-overview early spike #7.) The phase asks for a token that holds only the kept permissions from the J7 table.

## Why it matters

DEC-14 D15 keeps Actions: read after setup only for this purpose. Two phases depend on it:
- **Phase 24** downloads the artifacts.
- **Phase 25** shows them in the failed-check panel (DEC-13).

If Actions: read weren't enough, the panel would fall back to the text report, or the editor would need a broader permission.

## Setup

- **Repo:** sandbox repo `site-spike-pldu`. `site-checks.yml` uploads `results-chromium` (`report.json` and `shot.png`, retention 1 day) with `actions/upload-artifact` v7.0.2 (`cf430e03…`).
- **Permissions:** the installation had been stepped down to the kept set (S02 appendix B): `actions: read`, `checks: read`, `contents: write`, `metadata: read`, `pull_requests: write`, `statuses: read`.
- **Token:** the same user access token, verified by the 403 on an Administration call just before.
- **Spike binary:** `spikes/03-github/`, `gh-spike artifact <owner>/<repo> <id>`. It requests the zip with redirects turned off. It then fetches the `Location` itself, with no `Authorization` header, and only after logging the target host.

## Method

1. `GET /repos/{o}/{r}/actions/runs/{run_id}/artifacts` for the passing `site-checks` run on PR #1's second head.
2. `GET /repos/{o}/{r}/actions/artifacts/{artifact_id}/zip`, with redirects off.
3. Fetch the `Location` URL without the token. Check the zip magic, and compare the file's sha256 with the artifact's `digest` from step 1.
4. List the zip's entries.

## Results

| Step | Observation |
|---|---|
| 1 | **200**, `x-accepted-github-permissions: actions=read`. `total_count: 1`; one artifact with `size_in_bytes: 443`, `expired: false`, `expires_at` 1 day ahead, `digest: sha256:491ba45a…0758` |
| 2 | **302**. `Location` points to `productionresultssa13.blob.core.windows.net/actions-results/…/….zip?<SAS query, redacted>`, not a GitHub host. |
| 3 | **200**, 443 bytes, zip magic present, **sha256 `491ba45a…0758` = the API's `digest`** |
| 4 | `report.json` (164 bytes), `shot.png` (70 bytes) |

Per GitHub's docs (`research-notes.md` §6), the redirect URL expires after 1 minute, and an expired artifact returns `410 Gone`. Neither case was tested.

## Verdict

**Confirmed.** A user token whose installation holds only the kept permissions can list and download a run's artifacts. Actions: read is the permission GitHub names for both endpoints.

The download goes to a non-GitHub blob host through a short-lived signed URL. The editor must follow that redirect without the token. Its query string grants access, so treat it as a secret in logs.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 02 §4.5 | Confirmed: drop the "Spike" note. The endpoints are `GET …/actions/runs/{run_id}/artifacts` and `GET …/actions/artifacts/{id}/zip`. | PROPOSAL | 24 |
| 02 §4.5, 04 M2 | Follow the 302 by hand, sending no `Authorization` to the blob host. Redact the `Location` query string in logs, because it's a bearer URL valid for 1 minute. | PROPOSAL (internal detail) | 24 |
| 02 §4.5 | Check the downloaded zip's sha256 against the artifact's `digest` before unpacking. Unpack it with path checks, because it's untrusted input from CI (04 M8). | PROPOSAL (internal detail) | 24, 25 |
| 02 §4.5 | `410 Gone`, or a redirect fetch that fails, means the panel shows the text report and the run link, as designed. | none | 25 |

## Fallback (if refuted)

Not needed.

## Follow-ups

- **Phase 22:** the harness names its artifacts `results-<engine>`. The spike used `results-chromium`.

## Sources

- https://docs.github.com/en/rest/actions/artifacts
- https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps#repository-permissions-for-actions
- `spikes/03-github/research-notes.md` §6
- Redacted log: `spikes/03-github/out/log.md` (git-ignored), section `S07 artifact download`
