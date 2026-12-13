# Phase 31 · Installers, signing and update check

**Iteration:** 1 · **Depends on:** 30 · **Branch:** `phase/31-installers` · **Plan mode:** recommended
**Checkpoints:** ✅ signing accounts (start) · 🧪 S18 (Windows signing availability)

## Goal

Package `site-editor` for desktop use (E6):

- a signed and notarized macOS app (with OpenSSL linked statically through git2's `vendored-openssl`, DEC-18, so the binary doesn't depend on Homebrew's `libssl`);
- a signed Windows MSI;
- attested Linux packages;
- immutable, attested releases;
- the security-release update check, on by default.

## Read first

- E6; DEC-14 technical choices (the security-release check is on by default).
- 01 §1.3 (one binary), §1.4 (installer table; dist; the custom `.app`/dmg step).
- 02 §5.3 (signed releases and installers), §5.4 (update channel), §5.2 (SBOM and reproducibility).
- 04 M20, T11.1–T11.3.

## Preconditions and checkpoints

- ✅ **Signing accounts.** Ask the user which they have, or will get:
  - an Apple Developer ID (codesign and notarytool);
  - Windows signing: Azure Artifact Signing (individuals limited to the USA and Canada; 02 §5.3) or an OV certificate in a cloud HSM.

  Credentials live only in the `release` environment that the user creates (required reviewer, `v*` tags only). Claude never sees or handles them.
- 🧪 **S18:** check Azure Artifact Signing availability for an individual in the user's region (from Microsoft's current docs). Write `planning/spikes/S18-azure-signing.md`. If it isn't available, the fallback is an OV certificate in a cloud HSM; the user decides.

## Tasks

1. **dist** (formerly cargo-dist) configuration: shell and PowerShell installers, a Homebrew formula and an MSI (01 §1.4). Per-user install locations (T11.3).
2. **macOS:** a universal binary in a `.app` bundle with a dmg (a custom CI step, since dist has no dmg): codesign with hardened runtime, notarize with `notarytool`, staple. The app icon runs `site-editor open`.
3. **Windows:** a signed MSI (Azure Artifact Signing via OIDC with RFC 3161 timestamps, or the S18 fallback). A Start-menu shortcut.
4. **Linux:** a tarball, a shell installer, and **attested** `.deb` and `.rpm` packages with a `.desktop` file. Signed apt and rpm repositories come later (05 B22).
5. **Releases** (02 §5.3): immutable releases, `actions/attest` per asset, `SHA256SUMS`, and the SBOMs from phase 30. A tag-triggered `release.yml` uses the `release` environment.
6. **Update check** (02 §5.4, M20):
   - one **unauthenticated GET a day** to the releases API;
   - no telemetry;
   - a banner when a release that fixes a security issue is out (decide and document how a release is marked as a security fix, e.g. a label or a line in the release notes);
   - on by default, with an off switch in settings;
   - other release notices opt-in;
   - channels `stable` and `beta`;
   - no auto-update in v1.

   The banner is built from Design 8's banner component (no new design).
7. **`doctor`:** add install checks (binary location and permissions; where the binary came from, if known).
8. **Smoke tests:**
   - install each artifact on CI runners (macOS, Windows, Ubuntu), run `site-editor --version` and `site-editor doctor`, then uninstall;
   - `gh attestation verify` on each artifact (the M20 smoke).

## Security actions

**M20** (the update check on by default; attested artifacts; immutable releases), T11.1, T11.2, T11.3.

## Acceptance criteria

- A release dry run (`workflow_dispatch` with a pre-release tag on a fork or a test tag the user approves) produces every artifact, with attestations and `SHA256SUMS`. `gh attestation verify` passes for each.
- The install smoke tests pass on three OSes. The macOS notarization staple is verified (`stapler validate`); the Windows signature is verified (`signtool verify`, or the platform equivalent).
- An update-check unit test covers a mocked releases API with security and normal releases, the opt-out, and no request when disabled.

## Documentation

- `docs/features/installers.md` → **available**: install per OS, verifying downloads (`gh attestation verify`), the update check and how to turn it off, uninstalling, and where data lives.
- `docs/FEATURES.md` row. CHANGELOG: "Added: signed installers for macOS, Windows and Linux, attested releases, and a daily security-release check (E6, 04 M20)."

## Subagents

1. macOS packaging.
2. Windows packaging.
3. Linux packaging and the release workflow.

The update check stays with you.

## Wrap-up

PROGRESS.md `in review`. Run `security-reviewer` (release workflow). Open the PR. Stop.
