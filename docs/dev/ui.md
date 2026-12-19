# The ui/ workspace

`ui/` is a pnpm workspace with the browser code: the host app, the editor kit, the preview worker, the page runtime and the site-checks harness. It was set up in phase 15 (task 1) under the supply-chain rules of 04 M21. On a developer machine, pnpm and every Node tool run only inside a pinned container, started by `cargo xtask ui` (plan decision E, approved 2026-12-18). No package code runs on the host, and no `node_modules` folder is ever created there.

## Layout

| Path | What it holds |
|---|---|
| `ui/pnpm-workspace.yaml` | The package list, the M21 install settings and the version catalog |
| `ui/package.json` | The workspace root: `packageManager: pnpm@12.29.0`, Node 26, and the scripts for the shared ESLint config and its tests |
| `ui/pnpm-lock.yaml` | The lockfile. It also pins pnpm itself, with its integrity |
| `ui/tsconfig.base.json` | The strict TypeScript settings every package extends |
| `ui/eslint.config.js` | One ESLint flat config for the whole workspace |
| `ui/tests/` | The root package's tests, and the M21 fixtures |
| `ui/container/` | The Dockerfile and the scripts that run inside the container |
| `ui/<package>/` | One folder per package, each named `@camilla/<package>` |

| Package | Filled in by |
|---|---|
| `preview-worker` | Phase 15 (01 §7.1–§7.5) |
| `host` | Phase 16 |
| `editor-kit` | Phase 17 |
| `page-runtime` | Phase 18 |
| `site-checks` | Phase 22 |

Packages sit at `ui/<package>/`, not `ui/packages/<package>/`, because the design docs, the phase prompts and the path scopes in `.claude/rules/` all name `ui/<package>/` (for example `ui/preview-worker/dev/index.html`). Until its phase, a package holds one placeholder module and one test, so lint, typecheck and test run on every package.

## Commands

Run these from the repo root. Docker must be running.

| Command | Runs in `ui/` | Network |
|---|---|---|
| `cargo xtask ui install` | `pnpm install`, then copies the lockfile back to `ui/pnpm-lock.yaml` if it changed | Yes |
| `cargo xtask ui install --frozen` | `pnpm install --frozen-lockfile` | Yes |
| `cargo xtask ui lint` | `pnpm -r lint` | No |
| `cargo xtask ui typecheck` | `pnpm -r typecheck` | No |
| `cargo xtask ui test` | `pnpm -r test` | No |
| `cargo xtask ui build` | the preview worker, frame and dev page builds, into `<target>/ui/preview-worker/` | No |
| `cargo xtask ui check-m21` | `ui/container/check-m21.sh` (see below) | No |
| `cargo xtask ui exec -- <command...>` | any command, for example `cargo xtask ui exec -- pnpm ls -r` | No |
| `cargo xtask ui e2e [--camilla <path>] [-- <args...>]` | `playwright test` in `ui/preview-worker`, in Playwright's own image (see [preview.md](preview.md#end-to-end-tests)) | No |

`<target>` is the target folder: `CARGO_TARGET_DIR` if set, else `target/` (`xtask/src/target_dir.rs`).

Run `install` first, and again after any change to a `package.json` or to `pnpm-workspace.yaml`. Every command except `install` and `check-m21` refuses to start without it. Because `verifyDepsBeforeRun` is `error`, the package scripts also stop when `node_modules` no longer matches the manifests, rather than installing on their own.

`pnpm -r` also runs the root package's scripts (`includeWorkspaceRoot`): they lint `eslint.config.js` and `tests/`, type-check them, and run the M4 rule test.

## How the container works

### The image

`ui/container/Dockerfile` builds the image `camilla-ui:<hash>`, where `<hash>` is the first 16 hex digits of the Dockerfile's sha256. xtask builds it the first time, and again only when the Dockerfile changes.

- **Node** comes from `node:26.15.1-bookworm-slim`, pinned by its multi-arch index digest `sha256:7aca44a7…ad207e`.
- **pnpm** 12 ships as one native binary per platform, in the npm packages `@pnpm/exe.<platform>`. The `pnpm` package only links one of them with an install script. The Dockerfile fetches `@pnpm/exe.linux-arm64` or `@pnpm/exe.linux-x64` at 12.29.0 with `npm pack --ignore-scripts`, checks the tarball against the sha512 pinned in the Dockerfile (the registry's `dist.integrity` in hex), and installs the binary to `/usr/local/bin/pnpm`. No package script runs. Corepack isn't shipped with Node 26, so it isn't used.

To move to another Node or pnpm version: pull the new image, read its digest, update the `FROM` line, the `ARG` values and `packageManager` in `ui/package.json` together. The xtask test `m21_image_and_pnpm_are_pinned` checks that the base image is pinned by digest, that both pnpm checksums are there, and that `packageManager` names the image's pnpm.

### Mounts

| In the container | From the host | Access |
|---|---|---|
| `/src/ui` | the repo's `ui/` | read-only |
| `/camilla` | the named volume `camilla-ui-<hash of the checkout path>` | read-write |
| `/camilla/target/ui` | `<target>/ui` | read-write |

The volume holds the work copy `/camilla/ui`, with every `node_modules` folder, and `HOME` (`/camilla/home`), where the pnpm store lives. The store and `node_modules` are on the same volume, so pnpm hard-links packages. Each checkout, worktrees included, gets its own volume.

### One run, step by step

1. xtask starts the container with `ui/container/run.sh`.
2. `run.sh` makes the work copy match `/src/ui`: it removes every file outside the `node_modules` folders, then copies `ui/` in again with `tar`, which keeps file times. Files deleted on the host disappear from the work copy too.
3. It runs the command in `/camilla/ui`.
4. For `install`, it copies `pnpm-lock.yaml` to `/camilla/target/ui/`. After the container exits, xtask copies that file to `ui/pnpm-lock.yaml` if it differs, and says whether it changed.

The only host folder the container can write is `<target>/ui`. Nothing in `ui/` changes except the lockfile, and xtask writes that one.

Run one `cargo xtask ui` command at a time per checkout: two at once would sync the same work copy.

### Restrictions

Every run uses `--rm`, `--init`, `--user node` (uid 1000), `--read-only` with a 512 MiB `/tmp` tmpfs, `--cap-drop ALL` and `--security-opt no-new-privileges`. Only `install` gets a network (`--network bridge`); every other command runs with `--network none`. No host environment variable is passed in (the one variable set is `HOME`, in the volume), and no credentials, `.npmrc`, SSH agent or Docker socket are mounted. The xtask tests `m21_only_install_has_a_network` and `m21_mounts_keep_node_modules_off_the_host` check the `docker run` command line.

### Cleaning up

```sh
docker volume ls --filter name=camilla-ui-
docker volume rm <volume>
docker image ls camilla-ui
```

Removing the volume removes `node_modules` and the store; the next `install` downloads again.

## CI

CI's `ui` job runs the same `cargo xtask ui` commands in the same container: `install --frozen`, `lint`, `typecheck`, `test`, `build` and `check-m21`. There is no way to run pnpm on the host, on a developer machine or in CI (04 M21). The `preview-e2e` job runs `cargo xtask ui e2e` (see [preview.md](preview.md#end-to-end-tests)).

## Install settings (04 M21)

All of them are in `ui/pnpm-workspace.yaml`, so CI and the container use the same ones.

| Setting | Value | Effect | Shown by |
|---|---|---|---|
| `allowBuilds` | `{}` | Dependency build scripts (`preinstall`, `install`, `postinstall`) run only for packages listed as `true`. None needs one today | `check-m21` case 1 |
| `strictDepBuilds` | `true` | Any other build script fails the install (`ERR_PNPM_IGNORED_BUILDS`) instead of being skipped with a warning | `check-m21` case 1 |
| `minimumReleaseAge` | `1440` | A version must be at least 1 day old. Setting it explicitly also makes it strict | `check-m21` case 3 |
| `blockExoticSubdeps` | `true` | Only the root's own dependencies may come from git or tarball URLs | `check-m21` case 2 |
| `trustPolicy` | `no-downgrade` | A version with weaker trust evidence (provenance, trusted publishing) than an earlier release is refused | `check-m21` case 4 |
| `verifyDepsBeforeRun` | `error` | `pnpm run` fails if `node_modules` is out of date, instead of installing | `ERR_PNPM_VERIFY_DEPS_BEFORE_RUN` |
| `updateNotifier` | `false` | pnpm doesn't check the registry for a newer pnpm | |

Checked against the real registry on 2026-12-18, besides the offline cases below:

- `@playwright/test@1.66.1`, published 2026-12-17T23:42Z, was refused at 23:32Z the next day with `ERR_PNPM_NO_MATURE_MATCHING_VERSION`.
- `chokidar@4.0.3` was refused as a "High-risk trust downgrade (possible package takeover)"; with `trustPolicy: off` it resolved, and `chokidar@4.0.1` resolved under the policy.

### Exact pins

Every npm version is pinned exactly, once, in the `catalog:` of `pnpm-workspace.yaml`. Each `package.json` says `catalog:`.

| Package | Version | Used by |
|---|---|---|
| `typescript` | 6.0.3 | every package. Not 7.x: typescript-eslint 8.76.0 supports TypeScript below 6.1 |
| `eslint` | 10.17.0 | every package |
| `@eslint/js` | 10.0.1 | the root (the ESLint config) |
| `typescript-eslint` | 8.76.0 | the root (the ESLint config) |
| `vitest` | 5.1.2 | every package |
| `vite` | 8.4.4 | `preview-worker` |
| `@playwright/test` | 1.66.0 | `preview-worker` (browsers are not downloaded) |

To add or upgrade a package: get the user's OK (04 M21); add it to the catalog; reference it as `catalog:`; run `cargo xtask ui install`; commit `ui/pnpm-lock.yaml`. If the install fails with `ERR_PNPM_IGNORED_BUILDS`, the package has a build script: don't allow it without the user's OK, and if allowed, list it under `allowBuilds` by its exact version with the reason beside it.

## The M21 check

`cargo xtask ui check-m21` runs `ui/container/check-m21.sh` in the container, with no network. Each case installs one dependency into a throwaway project that carries a copy of `ui/pnpm-workspace.yaml`, and expects a refusal. Each control changes only the setting under test and expects the same install to pass, so each refusal comes from that setting.

| Case | Dependency | Expected |
|---|---|---|
| 1 | `ui/tests/m21-fixture`, a local package whose `postinstall` writes a marker file | `ERR_PNPM_IGNORED_BUILDS`, and no marker. Control: with `allowBuilds: { "m21-fixture@file:m21-fixture": true }` it installs and the marker appears |
| 2 | `m21-exotic-parent`, a registry package that depends on a tarball URL | `ERR_PNPM_EXOTIC_SUBDEP`. Control: `blockExoticSubdeps: false` |
| 3 | `m21-fresh`, published "now" | `ERR_PNPM_NO_MATURE_MATCHING_VERSION`. Control: `minimumReleaseAge: 0` |
| 4 | `m21-trust@1.0.1`, without the provenance that 1.0.0 had | "High-risk trust downgrade". Control: `trustPolicy: off` |

Cases 2 to 4 need registry packages. `ui/container/fake-registry.mjs`, a small server on Node's built-ins, serves the packages described in `ui/tests/m21-registry.json` on `127.0.0.1`. pnpm counts a tarball URL on the registry's own host as a registry package, so case 2's tarball URL uses the host name `localhost`.

The output, trimmed to the result lines (2026-12-18):

```text
1. allowBuilds, strictDepBuilds
    | Error: ERR_PNPM_IGNORED_BUILDS
    |   ╰─▶ Ignored build scripts: m21-fixture@file:m21-fixture
  PASS: an unapproved build script: refused (exit 1, "ERR_PNPM_IGNORED_BUILDS")
  PASS: control, allowBuilds lists the package: installed
2. blockExoticSubdeps
    | Error: ERR_PNPM_EXOTIC_SUBDEP
  PASS: a dependency with a tarball-URL dependency: refused (exit 1, "ERR_PNPM_EXOTIC_SUBDEP")
  PASS: control, blockExoticSubdeps false: installed
3. minimumReleaseAge
    | Error: ERR_PNPM_NO_MATURE_MATCHING_VERSION
  PASS: a version published just now: refused (exit 1, "ERR_PNPM_NO_MATURE_MATCHING_VERSION")
  PASS: control, minimumReleaseAge 0: installed
4. trustPolicy
    |   ╰─▶ Failed to resolve dependency tree: Failed to resolve dependency: High-risk trust downgrade for "m21-trust@1.0.1" (possible package takeover)
  PASS: a version without its predecessor's provenance: refused (exit 1, "trust downgrade")
  PASS: control, trustPolicy off: installed
check-m21: all checks passed
```

A subdependency of a local (`file:`) package is not checked by `blockExoticSubdeps`: pnpm treats it like a direct dependency. That is why case 2 uses a registry package.

## TypeScript, ESLint and tests

- **TypeScript** (`ui/tsconfig.base.json`): `strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`, `noImplicitOverride`, `noImplicitReturns`, `noFallthroughCasesInSwitch`, `verbatimModuleSyntax`, `isolatedModules`, `noEmit`, target and lib ES2024 plus DOM, `moduleResolution: Bundler`. `preview-worker` adds the WebWorker lib. Each package's `typecheck` is `tsc --noEmit -p .`.
- **No Node types.** `types` is empty and `@types/node` isn't installed. `skipLibCheck` keeps the Node references inside Vite's, Vitest's and Playwright's own type files from failing the check. A package whose own code needs Node's types (the site-checks harness, phase 22) needs `@types/node`, which needs the user's OK.
- **ESLint** (`ui/eslint.config.js`): `@eslint/js` recommended and typescript-eslint `strictTypeChecked`, with type information from each package's `tsconfig.json` through the project service. Each package's `lint` is `eslint .`.
- **04 M4, no `postMessage(…, "*")`.** `no-restricted-syntax` refuses a `postMessage` call whose second argument is `"*"`, `'*'` or `` `*` ``, in any call form (`x.postMessage`, `x["postMessage"]`, `x?.postMessage?.()`, a bare `postMessage`), and `{ targetOrigin: "*" }`. `ui/tests/eslint-m4.test.ts` runs snippets through the real config. ESLint doesn't read `.html` or `.vue` files yet, so the xtask test `m4_no_post_message_star` also scans every TypeScript, JavaScript (`.js`, `.mjs`, `.cjs` and the like), `.html` and `.vue` file under `ui/` (skipping `node_modules`, `dist` and other output folders) and fails with the file and line. Lines that start as comments are skipped. It must find the snippets in `ui/tests/eslint-m4.test.ts` and nothing anywhere else.
- **Vitest**: each package's `test` is `vitest run`. `preview-worker` runs only `src/**/*.test.ts`; its Playwright tests go under `tests/e2e/` and `tests/jco/` and run with `test:e2e`.
- **Scripts in `ui/container/`** run only inside the container (or in Linux CI), and no package lints or type-checks them.

## The jco determinism smoke

`ui/preview-worker/tests/jco/` checks 01 §3.6 item 4c (DEC-10, DEC-16, DEC-22): render-core gives the same bytes through its jco glue in a browser as in wasmtime. It runs the determinism corpus (`tests/determinism/cases/`), the same calls that `crates/module-host/tests/determinism.rs` makes in wasmtime, in a dedicated Web Worker in Chromium, Firefox and WebKit. Each case gets a fresh render-core instance, and the sha256 of its output must equal the case's entry in `tests/determinism/expected.json`. Both sides load the same snapshots with the same profile, so no URL normalization is needed.

| File | Runs in | What it does |
|---|---|---|
| `corpus.ts` | Node | Reads the cases, builds each call's arguments in the glue's shapes, and writes the output in the corpus's canonical format. It ports the wasmtime runner's argument checks and its site generator (SplitMix64, in BigInt), so `generated-500` runs too |
| `runner.ts` | the worker | Instantiates render-core from the glue, makes the calls, and turns each result into the JSON the wasmtime runner writes |
| `determinism.spec.ts` | Playwright | Serves a page, a module worker, the glue and its core modules from `http://jco.test` with `page.route`, runs each case through `worker.evaluate`, and compares the hash |

Run it with no `camilla` binary and no network:

```sh
cargo xtask build-wasm
cargo xtask transpile
cargo xtask ui install --frozen
cargo xtask ui e2e -- tests/jco
```

The 36 tests (one per case per engine, plus a check that every case is covered or excluded) took 6 to 13 s on 2026-12-18.

- **Excluded cases:** none. A new case fails `dec10_jco_corpus_is_covered_or_excluded` until it is added to `COVERED` or `EXCLUDED` (with a reason) in `corpus.ts`.
- **On a mismatch,** the worker's output goes to `<target>/ui/e2e-results/jco-<engine>-<case>.json`, and the failure lists a short hash per output line. For wasmtime's side, `UPDATE_GOLDEN=1 cargo test -p module-host --test determinism --locked` writes `target/determinism/<case>.json`. It also rewrites `tests/determinism/expected.json`, so check `git status` afterwards.
- **Synchronous on purpose.** In Firefox, a promise that `worker.evaluate` waited on settled about 5 s late whenever the worker had no other task queued. So the runner's functions return plain values, and the spec polls `loadState` until the glue is loaded.

The smoke first found two differences (2026-12-18), both CONFLICTs the user decided the same day. All 11 cases now match in all three engines:

| Case | Difference found | Fix |
|---|---|---|
| `unicode` | jco's glue decoded strings with `new TextDecoder()`, which drops a leading U+FEFF, so entry `bom`'s title lost it in every browser | Transpile rewrites jco's UTF-8 and UTF-16 decoder lines to keep it (`ignoreBOM: true`), and refuses glue that decodes strings any other way (`decode_like_wasmtime` in `crates/module-host/src/transpile.rs`). Since the security re-review (CONFLICT C), the same lines also get `fatal: true`, so invalid UTF-8 fails the render, as in wasmtime; the corpus has none, and still matches |
| `headers-and-config` | `part = -nan` crossed as `0xfff8…`, which Firefox and WebKit turn into `0x7ff8…`: their JavaScript numbers don't keep a NaN's sign | render-core sends every NaN `part` as `0x7ff8000000000000` (`wit_f64` in `crates/render-core/src/index.rs`), so `expected.json` changed for this case only |

## Build outputs

`cargo xtask ui build` runs the preview worker package's three Vite builds (worker, frame and dev page; see [preview.md](preview.md#builds)) with `CAMILLA_UI_OUT=<target>/ui/preview-worker`. Run directly, `pnpm build` in `ui/preview-worker` writes to `../../target/ui/preview-worker`, which is the same place unless `CARGO_TARGET_DIR` is set. Nothing is built into `ui/`.

`cargo xtask ui e2e` runs in `mcr.microsoft.com/playwright`, pinned by digest in `xtask/src/ui.rs` (`PLAYWRIGHT_IMAGE`) at the catalog's `@playwright/test` version; a test checks the two agree. It uses the same volume and lockdown as the other tasks, as uid 1000, and also mounts read-only `tests/`, the test-module packages, render-core and its glue, and the `camilla` given with `--camilla`. Its results go to `<target>/ui/e2e-results/`.

## Troubleshooting

| Symptom | Cause and fix |
|---|---|
| `the volume has no node_modules yet` | Run `cargo xtask ui install`. |
| `ERR_PNPM_VERIFY_DEPS_BEFORE_RUN` | A manifest changed since the last install. Run `cargo xtask ui install`. |
| The first build hangs while pulling the base image | Docker's credential helper may be waiting (seen with `docker-credential-desktop` in a sandboxed shell). The image is public, so pull it once without credentials: `DOCKER_CONFIG="$(mktemp -d)" docker pull node:26.15.1-bookworm-slim@sha256:7aca44a7e957ff8170d0ea1fcfdc4c5828cd31927abd829007d4e5b668ad207e`. |
| `cannot mount … into the container` | The checkout path has a comma, quote or newline, which `docker run --mount` can't take. Move the checkout. |
| `ui: unknown task "--native"` | There is no `--native`: pnpm runs only in the container, in CI too. |

Playwright's browsers aren't in the Node image: `cargo xtask ui e2e` runs Playwright in its own digest-pinned image (see "Build outputs" above and [preview.md](preview.md#end-to-end-tests)).
