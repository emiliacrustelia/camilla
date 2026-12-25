# Live preview

Status: in progress · Since: Unreleased (iteration 1, phase 15) · Designs: none yet (the editor's preview pane: phase 16, designs 1, 8, 11 and 14)

## What it does

The preview shows a page as your site will publish it, while you edit. Your browser renders the page itself, with the same `render-core.wasm` and the same modules the site build runs, so the preview and the published page come from the same code. An edit is rendered without a request to the editor service, and the page appears in a sandboxed frame that can't reach the editor or your data.

## How to use it

Not yet available to the site's author: the editor's preview pane comes in phase 16. This phase builds the parts underneath: the preview worker, the sandboxed frame, and the editor service's side of both.

Developers can try it on a test-only dev page, which a normal build of `camilla` doesn't include. The steps are in [the preview's developer notes](../dev/preview.md#the-dev-page).

### What needs the editor service

| When | What the preview asks the editor service for |
|---|---|
| The preview opens | render-core and the modules' code, the site data (drafts included) and the list of entries |
| Pictures and other media | each file, from the session's private preview path; the browser keeps it after that |
| Someone else changes the site (a text editor, `git pull`, another tab) | nothing extra: the preview follows the editor's change feed, one waiting request at a time, and applies the changes |
| A module is installed or removed | the modules' code again |
| You save | Save is the editor's job (phase 24), not the preview's |

Typing, switching entries and rendering need nothing from the editor service.

### Time and memory budgets

The preview applies the same budgets as the site build (01 §4.3, 04 M9):

| What | Budget |
|---|---|
| Compiling the preview's code, when it opens and after each restart | 60 s |
| Rendering an entry | the module's `deadline-ms`: 2 s by default, at most 10 s |
| A change render-core applies by itself | 2 s |
| Loading the site data, and replaying recent changes after a restart | 10 s |
| Memory | 256 MiB per WebAssembly memory |
| Data render-core and parent modules return to a module | 64 MiB per render |

A module that crashes (`E-MODULE-TRAP`) or is sent too much data (`E-BUDGET-RETURN`) fails only that render. Every render starts the module afresh, so the next one is not affected.

A render past its deadline (`E-BUDGET-DEADLINE`), memory past its limit (`E-BUDGET-MEMORY`) and a crash render-core can't recover from (`E-MODULE-TRAP`) stop the preview's worker. The editor starts a new one with the same site data, which compiles the code again (about 0.1 s), waiting 250 ms the first time and twice as long after each failure in a row, up to 8 s. A render that succeeds resets the wait. The failed render isn't tried again: the next edit renders the page again.

## Configuration

| Setting | Where | Default | Meaning |
|---|---|---|---|
| `limits.deadline-ms` | a module's `manifest.toml` | `2000` | The longest a render of one of its entries may take, at most `10000`. The site build uses the same value. |

## Limitations

- No editor screen yet: the preview pane comes in phase 16.
- The published site's own scripts (the page runtime, phase 18) and KaTeX's files are not loaded in the preview yet.
- Module editors (phase 17) are not loaded yet.
- A module that sends text that isn't valid UTF-8 fails that render in the preview, as it fails the build. Modules written in Rust can't send such text. A module using UTF-16 strings could still show a replacement character in the preview where the build fails.
- Memory is checked after each call, not during it: a module can use more for the rest of a call, until its deadline. The browser itself stops any WebAssembly memory at 4 GiB.
- Tested in Chromium, Firefox and WebKit (Playwright 1.66.0) on Linux, in CI. Desktop Safari, and browsers on Windows, are not tested.

## Requirement IDs

E5, DEC-1, DEC-10, DEC-14 D1 and D6, DEC-25 (amended by phase 15 decision C: the preview output profile); 01 §7.1–§7.5; 04 M3, M4, M9, T3.1, T3.2, T3.6.

## Security notes

- The preview shows drafts and the pictures in their folders. It stays on your computer: nothing is published until you save.
- Each page renders in a frame sandboxed with scripts allowed but no same-origin access, under a private path for your session, with a content security policy of its own. The frame can't call the editor's API, read the editor's storage or open windows. It talks to the editor through one message channel, which the editor checks. Links in the page ask the editor to navigate; only `http` and `https` links to other sites open, in a new tab that has no access to the editor (04 M4).
- A frame that navigates away from the preview is dropped, and the page loads again in a new frame (04 M4, T3.1).
- The editor's own pages let only the preview worker compile WebAssembly (04 M3).
- The editor checks each module's sha256 before it turns the module into browser code, and refuses at install a module that can't run in the browser (`E-MODULE-TRANSPILE`; 04 M11).
- Runaway or oversized renders stop the preview's worker, not the editor (04 M9, T3.6).

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-18 | Unreleased | In progress: the preview worker, its budgets and restarts, the sandboxed frame, the change feed, and a test-only dev page. | — |
| 2026-12-25 | Unreleased | Drafts in their own folder are shown with their pictures (DEC-35). | — |
