# Same-site transclusion

Status: in progress · Since: Unreleased · Designs: 21 (picker, not built yet)

## What it does

Transclusion shows a passage of one of your entries inside another entry. You name a place in the source entry with an anchor, then embed that anchor elsewhere. Each embedding page gets a copy of the passage made when the page is rendered, so readers see it without JavaScript. When the source or its anchor is gone, readers see a short message instead (TR1, TR2, TR5). Rendering the copies works now. The picker, the rename warnings and the in-browser refresh of copies come in phase 28.

## How to use it

1. In the source entry, add an anchor around the passage or at the start of a block (see [annotations](annotations.md#anchors)):

   ```text
   []{anchor-start=margins}Margins hold the reader's notes.[]{anchor-end=margins}

   []{anchor-block=setup}## Setup
   ```

2. In the embedding entry's body, place `![](tx:ENTRY#ANCHOR)` alone in its paragraph, with an empty description. `ENTRY` is the source entry's ID (its `id` in the front matter: lowercase letters, digits and hyphens), not its path, so moving the source doesn't break the embed:

   ```text
   ::: body
   As I wrote before:

   ![](tx:on-margins#margins)
   :::
   ```

3. Preview the embedding entry. The copy appears where you placed the embed.

### What the copy contains

The copy is the anchor's content in a plain form (spec §7.1):

- The text and its inline formatting, links, code and formulas.
- No annotation numbers, highlights or notes.
- A heading moves down one level (`##` becomes a third-level heading), so it fits under the embedding page's own headings.
- List items, table cells and quoted lines become plain paragraphs.
- A citation becomes its short in-text form, such as "(Smith, 2020)" in APA or a short note in parentheses in Chicago.
- An excerpt becomes a block quote of its stored copy.
- A link to one of your entries, by ID or by an address that leads to one, works from the embedding page (spec §7.9).
- Raw HTML is cleaned with the rules for module HTML, and its tags are closed within the copy. Custom elements (such as `<x-gallery>`) are left out.
- A transclusion inside the passage is not expanded. It stays a reference to its own source.

A range anchor that starts or ends in the middle of a paragraph copies only the part inside the range.

### When there is no copy

| Situation | Message in the editor | Message on the published site |
|---|---|---|
| No entry has the ID | "This passage is no longer available." | Same |
| The entry has no such anchor | "This passage is no longer on its page.", with a link to the source page | Same |
| The source entry is a draft | "This passage is from a draft, which won't be published." | "This passage is no longer available." |
| The source entry has errors | "This passage can't be shown: its page has errors." | "This passage is no longer available." |
| The passage itself can't be copied: its citations or its raw HTML are over a limit, such as raw HTML nested more than 128 levels deep | "This passage can't be shown." The source's other anchors still embed. | "This passage is no longer available." |

Each of these also gives the warning `W-TX-MISSING` for the embedding entry when a module renders it. The editor doesn't list it yet. The wording is placeholder copy until the design gives it (phase 11 decision H).

### Diagnostics

| Code | Meaning |
|---|---|
| `W-TX-MISSING` | An embed has no copy: the entry or anchor is missing, or the source is a draft or has errors. |
| `E-EMBED-INLINE`, `E-EMBED-SYNTAX`, `E-EMBED-PART` | A `tx:` embed that isn't alone in its paragraph, has a description or a malformed destination, or sits outside the body (see [annotations](annotations.md)). |

## Configuration

| Setting | Where | Default | Meaning |
|---|---|---|---|
| `citation-style` | `_source/_site/config.toml` | `"chicago"` | The form of citations in copies, as on pages. |

## Limitations

- **No refresh in the reader's browser yet.** Readers see the copy made when the page was last built. Phase 28 adds `tx-refresh.js`, which swaps in a newer copy when the source has changed.
- **The site build doesn't write `fragments.json` yet.** render-core can produce it for each page with anchors; the build writes it from phase 13.
- **No picker or rename warnings yet.** You type `tx:` embeds by hand. Phase 28 adds the picker (Design 21) and the warnings before you rename or delete an anchor that other pages use; render-core already tracks those references. Before Unpublish and Delete, the editor service already names the entries that show part of an entry or link to it ([entries, addresses and drafts](entries-and-drafts.md)).
- **Same site only.** A source is an entry ID, so you can't embed from another site (TR4).

## Requirement IDs

M1c (render-core side), TR1, TR2, TR4, TR5, TR6, DEC-35; spec draft 3 §7.1, §7.2, §7.9; phase 11 decisions A–H; 01 §3.3, §5.1.

## Security notes

- A copy always comes from an entry of this site, and its link back (`data-tx-src`) is relative to the page, so it can't point to another site (TR4, 04 M7).
- A draft's text never reaches the published site through a copy, and a draft has no `fragments.json`. In the publish profile, `W-TX-MISSING` reads "tx:ENTRY#ANCHOR has no copy on the published site" for a missing entry, a draft, a source with errors and a copy that can't be made alike, so neither the page nor a build report tells a draft from a missing entry (DEC-14 D9, 04 T4.7).
- Uploaded SVG files and excerpts can't pretend to be a transclusion: the sanitizer removes the `data-tx-*` attributes and the `tx` class from them (04 T4.5).
- Only render-core reports `W-TX-MISSING`; a module that reports it gets `E-MODULE-DIAGNOSTIC` instead. render-core keeps up to 100 of its own warnings per call, apart from the module's 100 reports, so many missing passages never crowd out what the module reports.
- A copy can't break the page around it: raw HTML in it is cleaned and its tags closed (04 M6).
- Copies are bounded like the rest of a render: an entry has at most 1,000 anchors, render-core keeps at most 16 MiB of copies during one call, and a page's `fragments.json` is at most 16 MiB (`E-BUDGET`) (04 M9).

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-16 | Unreleased | First in progress: anchors' copies, the missing-source message and inbound references in render-core. | — |
| 2026-12-25 | Unreleased | The list of dependent entries also names those that link to an entry (DEC-35). | — |
