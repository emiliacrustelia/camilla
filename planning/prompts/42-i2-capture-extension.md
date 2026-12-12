# Phase 42 · Iteration 2: browser capture extension

**Iteration:** 2 · **Depends on:** 41 · **Branch:** `phase/42-i2-capture-extension` · **Plan mode:** recommended
**Checkpoints:** ✅ transport and store accounts (start) · 🎨 Design 26 (start) · 🔒 at the end (TB10)

## Goal

Build a Chrome extension (which also covers Edge and Opera) and a Firefox add-on that capture excerpts **in the author's own browser**, including script-built and paywalled pages, and send them to the editor after a pairing step (EX5, EX6). Safari stays a later option.

## Read first

- EX5, EX6; DEC-15.
- 01 §1.1 (Capture extension row), §6.1 (`POST /captures`), §6.4 (`/captures`: pairing token and Origin).
- research/localhost-security.md A.1 (ingress), A.5.
- 04 TB10 (T10.1–T10.4), M19 (least-privilege extension; native messaging is a **PROPOSAL**), RR8.
- 03 Design **26**.
- Phase 41's capture model.

## Preconditions and checkpoints

- ✅ **Transport.** 04 M19 proposes **native messaging** (`allowed_origins` pins the extension ID, so there's no HTTP ingress) instead of HTTP `/captures` with a pairing token and Origin check (01 §6.4). Ask the user to choose. Record the choice; the tasks below follow it.
- ✅ **Store accounts:** the Chrome Web Store and Firefox Add-ons (AMO) developer accounts, with **phishing-resistant MFA** (04 §5.1 assumption 2). The user publishes. Claude only builds the packages.
- 🎨 Run `/figma-checkpoint 26`.

## Tasks

1. **Extension (Manifest V3):**
   - permissions `activeTab` and `scripting` only;
   - host permission for `http://127.0.0.1/*` only, if HTTP transport is chosen;
   - **no** `externally_connectable`;
   - the pairing token kept **only in the service worker**;
   - a content script that captures the selection as text-quote, position and range selectors, plus the document metadata and the sanitized-on-the-server HTML of the passage.

   The Firefox build differs only in its manifest keys.
2. **Pairing:** a code-confirmed pairing shown in both the editor and the extension, revocable from the editor's settings. The pairing token is stored as a secret (M2 rules).
3. **Transport, per the ✅ choice:**
   - **HTTP:** `POST /api/v1/captures` requires the paired token plus the paired extension's exact `Origin` (`chrome-extension://<id>` or `moz-extension://<uuid>`); no wildcard; `null` refused;
   - **Native messaging:** a small host binary or a `site-editor` subcommand registered with an `allowed_origins` manifest per browser, forwarding to the running instance over the local socket (phase 14's single-instance channel).
4. **Inbox** (M19): captures land in an inbox in the editor. The author reviews each one (server-side sanitization; media choice; target entry) before it becomes an excerpt (phase 41's pipeline).
5. **UI** (Design 26): the toolbar popup (connected or not; capture), the selection bubble, the capture confirmation with a preview, the send error, options. Use the minimal `--ed-*` token sheet.
6. **Tests:**
   - a manifest lint (permissions exactly as above);
   - a hostile page can't message the extension or read the token (T10.3);
   - impersonation at `/captures` is refused: a wrong Origin, `null`, no token (T10.2);
   - page JS falsifying a selection is caught at inbox review (T10.4);
   - captures from a script-built fixture page.

## Security actions

**M19**, T10.1–T10.4, RR8 documented.

## Acceptance criteria

- The extension builds for Chrome and Firefox. `web-ext lint` (Firefox) and the Chrome package checks pass.
- The security tests above pass. A Playwright run with the extension loaded in Chromium captures, pairs and delivers to the inbox.
- `design-reviewer` on Design 26: no major differences. `security-reviewer`: no High findings.

## Documentation

- `docs/features/capture-extension.md` → available: install, pair, capture, the inbox, revoking, and the browser list (Edge and Opera through the Chrome build; Safari later).
- `docs/FEATURES.md` row. CHANGELOG.

## Subagents

1. The extension (both builds).
2. Pairing and the editor side.

## Wrap-up

PROGRESS.md `blocked` (🔒). Open the PR. **Stop.**
