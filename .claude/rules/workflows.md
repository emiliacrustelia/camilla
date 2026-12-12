---
paths:
  - ".github/**"
  - "templates/**"
  - "ui/site-checks/**"
---

# GitHub Actions rules (framework repo and site templates)

Sources: 02 §4.1–§4.9, §5.1; 04 M15, T7.1–T7.8; DEC-11; DEC-14 D16–D18. Two kinds of workflow live here: the framework repo's own CI (`.github/workflows/`) and the **site templates** the editor writes into users' repos (`templates/v<N>/`). Both follow these rules. Templates have extra rules, listed at the end.

## Least privilege

- Top level: `permissions: {}`. Grant per job, at most what 02 §4.8 lists:

  | Job | Permissions |
  |---|---|
  | `plan`, `responsive` | `contents: read` |
  | `site-checks` | `contents: read`, `checks: write` |
  | `package` | `contents: read`, `id-token: write`, `attestations: write` |
  | `deploy` | `pages: write`, `id-token: write` |

  For framework CI jobs, give `contents: read` unless more is needed, with the reason in a comment.
- `actions/checkout` always with `persist-credentials: false`.
- Every job has `timeout-minutes`. Use concurrency groups where runs can be superseded.

## Pinning (M15)

- Every `uses:` is pinned to a full 40-character commit SHA, with a version comment (`# v6`).
- Ship and keep the workflow lockfile `.github/workflows/actions.lock` current. Each template version ships its own `actions.lock`. Regenerate and verify the lock after any `uses:` change; a stale lock fails the run at startup.
- Site templates use **GitHub-owned actions only**. Framework CI may use a third-party action only with a reason in the PR and a `security-reviewer` pass.
- Container images are pinned by digest (`mcr.microsoft.com/playwright:v<ver>-noble@sha256:…`). The image's Playwright version equals the harness lockfile's.
- `npm ci --ignore-scripts` in the harness. No `actions/cache` of browsers.

## Triggers and inputs (T7.3)

- **Never** use `pull_request_target` or `workflow_run`. Site templates use no repository secrets.
- Untrusted values (`github.event.*`, PR titles, branch names, matrix values) reach `run:` only through `env:`, never through `${{ }}` inside a script.
- No self-hosted runners.

## Linting

- `actionlint` and `zizmor` must be clean on every workflow, the site templates included (rendered for each variant). Treat a finding as a failure, or suppress it with a justified inline comment.

## Extra rules for site templates (`templates/`, `ui/site-checks/`)

- Each owned file starts with `# Managed by site-editor (template <id> v<N>)` where the format allows comments. Any change bumps `N`, and `.site/templates.json` records the exact sha256 (02 §4.9). Nothing else edits pins (D17), and the site repo has no `dependabot.yml`.
- The required check's name, `site-checks`, is a stable contract and never changes. The aggregator job uses `if: always()` and fails unless `plan` succeeded and `responsive` succeeded or was skipped for an empty site. No path filters (02 §4.2).
- Non-waivable checks (2 `blank-screen`, 12 `broken-resources`) are hard-coded in the harness. A plan that waives them fails as `invalid-waiver` (P5e).
- `site-deploy` has no build step, no Jekyll and no `configure-pages` (G3, DEC-11). `verify.mjs` runs first. The private-repo variant omits `actions/attest`.
- Every page is checked on every Save (D16). Don't introduce the affected-set plan without the user's sign-off.
- The harness (`ui/site-checks`) is built under the pnpm policies of 04 M21 and vendored into templates with an npm `package-lock.json` whose only dependency is `playwright`.
