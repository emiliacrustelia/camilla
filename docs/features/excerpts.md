# External excerpts

Status: in progress · Since: Unreleased (0.2 target for capture) · Designs: none yet

## What it does

An excerpt is a stored copy of a passage from another web page. You place it in an entry, and readers see the quote, where it came from, a link to the exact text, an optional archive link and the date you captured it. Rendering stored excerpts works now. Capturing them (fetching a page, choosing a passage, the editor UI, re-checking sources) is planned for 0.2 (DEC-15, phase 41). Until then you write the `excerpts` part by hand.

## How to use it

1. Add the source to the entry's `references` part (see [citations](citations.md)).
2. Add an `excerpts` part. Each top-level TOML table is one excerpt. Its key is the excerpt ID, which follows the annotation ID rules.
3. Place it in the body with `![](ex:ID)`, alone in its paragraph, with an empty description.

```text
::: body
Here is what the essay says.

![](ex:q1)
:::

::: excerpts
[q1]
ref = "essay2025"
source = "https://example.org/essay"
captured = 2026-12-10T14:03:00Z
archive = "https://web.archive.org/web/20261210140300/https://example.org/essay"
html = '''<p>The margin is where readers think.</p>'''

[q1.selector.quote]
exact = "is where readers think"
prefix = "The margin "
suffix = "."

[q1.document]
title = "Thinking in the Margin"
:::
```

### Fields

| Field | Required | Meaning |
|---|---|---|
| (table key) | yes | The excerpt ID, used as `ex:ID`. |
| `ref` | yes | The key of the source's item in `references`. |
| `source` | yes | The page the passage came from: an `http` or `https` URL. |
| `captured` | yes | When the copy was taken: a TOML date-time or date. Shown as "as of", in UTC. |
| `html` | yes | The already-sanitized HTML copy of the passage. |
| `selector.quote.exact` | yes | The quoted text, not blank. |
| `selector.quote.prefix`, `selector.quote.suffix` | no | Text before and after the quote. They make the link to the text exact. |
| `archive` | no | An archived copy: an `http` or `https` URL. |
| `document.title` | no | The page title. Without it the attribution shows the source URL. |
| `media` | no | One item per image, video or audio file in `html` (below). |

### What the reader sees

- The passage as a block quote, with its source URL attached.
- An attribution: "Source:" and a link to the source. The link text is the page title, or the URL without one. The link goes to the exact text in browsers that support text-fragment links.
- "(archived copy)" with a link, when you gave `archive`.
- ", as of" and the capture date (UTC, as `YYYY-MM-DD`).
- The excerpt's source is listed in the entry's bibliography through its `ref`.

Readers always see the stored copy. Nothing refreshes it live.

### Media

Every `img`, `video`, `audio` or `source` element with a `src` in `html` needs a `media` item:

```text
[[q1.media]]
src = "https://example.org/figure.png"
choice = "copy"
file = "q1-figure.png"
```

| `choice` | What happens |
|---|---|
| `copy` | The element points at the local `file`, stored next to the entry. `file` must be a plain relative path. The file is published with the entry when the excerpt is placed in the body. A `copy` item that no element of the `html` uses publishes nothing. |
| `omit` | The element is replaced by the text "[ALT: not copied]", where ALT is the element's `alt` text, or "media" if it has none. |

The page never loads media from the source site. A `src` can't be listed twice.

### Diagnostics

| Code | Meaning |
|---|---|
| `E-EX-SYNTAX` | The `excerpts` part isn't valid TOML, an ID is invalid, a capture isn't a table, a required field is missing or has the wrong type, `source` or `archive` isn't an http(s) URL, `exact` is blank, or a `media` item is malformed. |
| `E-EX-UNSAFE` | The stored HTML isn't already clean for the excerpt rules. The message says why. |
| `E-EX-MEDIA` | An element with a `src` has no `media` item. |
| `E-EX-MISSING` | An `ex:ID` in the body names no excerpt. |
| `W-EX-UNUSED` | An excerpt is stored but not placed in the body. |
| `E-REF-MISSING` | An excerpt's `ref` names a key that isn't in the `references` part. |
| `W-REF-UNUSED` | A reference that nothing cites and no excerpt uses. |

Each excerpt reports at most one of E-EX-SYNTAX, E-EX-UNSAFE and E-EX-MEDIA, in that order. Placement errors (`E-EMBED-INLINE` when `ex:` isn't alone in its paragraph, `E-EMBED-SYNTAX` when the description isn't empty, `E-EMBED-PART` outside the body) are described in [annotations](annotations.md).

## Configuration

None.

## Limitations

- **Capture is not built.** Fetching a page, choosing a passage, the editor UI, the "check sources" re-check and the browser extension are planned for 0.2 (DEC-15, phase 41). The `selector.position`, `selector.range` and other `document` fields are accepted but not used.
- **No sanitizing for you.** The `html` must already be clean (E-EX-UNSAFE). Nothing here cleans it.
- **Date format.** The visible date is `YYYY-MM-DD`; it doesn't follow the site language yet.
- The attribution words ("Source:", "archived copy", "as of") are placeholder copy until the design is final.

## Requirement IDs

EX1, EX2, EX3, EX4, EX6, DEC-15; spec §7.5 (storage and rendering only).

## Security notes

- Stored HTML must pass the excerpt sanitizer profile: no scripts, styles, frames, forms, event handlers or `javascript:` links (EX4, SEC5).
- Media is never loaded from the source site, so a reader's browser doesn't contact it (04 T8.6).
- Only the files a placed excerpt shows are published. An excerpt that isn't placed, an `omit` item, and a `copy` item no element uses keep their files local (04 M12).
- The `file` name isn't checked against the names the site build writes (such as `index.html`) yet. That check comes with the asset copy plan in phase 13, for excerpt files and Markdown images alike.

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-15 | Unreleased | First in progress: stored excerpts are read, checked and rendered. Capture planned for 0.2. | [#35](https://github.com/emiliacrustelia/camilla/pull/35) |
