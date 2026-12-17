# Pages without JavaScript

Status: in progress · Since: Unreleased · Designs: 7 (noscript notice, not built yet)

## What it does

Published pages work without JavaScript unless their module says it needs it. Scripts only add to a page: annotation focus, citation pop-ups and refreshed transclusion copies are extras, and the text is there without them (requirement M7, AN20, DEC-14 D7). A page whose module needs JavaScript tells readers who have it turned off, instead of showing them a broken page. Page assembly does this now. The editor starts writing assembled pages to `site/` in phase 13.

## How to use it

You don't need to do anything for your own entries. What a reader sees depends on the page's module:

| The page's module | With JavaScript off |
|---|---|
| Works without JavaScript (the default) | The whole page. No script is needed to read it. Contributions that need JavaScript, such as a live-updates link, are left off the page, with the warning `W-SLOT-NEEDS-JS`. |
| Sets `requires-js = true` | The module's content is hidden, and a notice says: "This entry needs JavaScript. Turn on JavaScript in your browser to read it." The site's header and footer stay, without the items that need JavaScript. |

A page loads a script only when it uses it: the annotation script when it has annotations, the citation pop-up when it has citations, the transclusion refresh when it embeds a passage, and a module's library only when the page asks for it. A page with formulas also loads KaTeX's style sheet, but no KaTeX script.

A module author marks a module, or one of its libraries, as needing JavaScript in its `module.toml`:

```toml
[module]
id = "me.chart"
version = "1.0.0"
requires-js = true

[[libraries]]
name = "chart"
script = "lib/chart.js"
custom-elements = ["x-chart"]
requires-js = true
```

A page can only use a library its module's chain declares (`E-ASSEMBLY-LIBRARY`), and a library that needs JavaScript only on a module that needs it too.

## Configuration

| Setting | Where | Default | Meaning |
|---|---|---|---|
| `requires-js` | `[module]` in the module manifest | `false` | The module's pages need JavaScript: they get the notice, and its content is hidden without JavaScript. |
| `requires-js` | `[[libraries]]` in the module manifest | `false` | The library needs JavaScript, so only a module that needs it may use it. |
| `requires-js` | `[[contributions]]` in the module manifest | `false` | The item is left off pages whose module works without JavaScript, and hidden on the others when JavaScript is off; see [slots](slots.md). |

## Limitations

- The editor doesn't write assembled pages to `site/` yet: that starts in phase 13.
- The notice has no styling of its own until Design 7.
- Formulas are written as TeX for now. Pre-rendering them with KaTeX at build time comes in a later phase, so until then a formula shows as its source.
- Checking each page with JavaScript off in real browsers is part of the site checks, which come later (02 §4).

## Requirement IDs

Requirement M7, AN20, DEC-14 D7, DEC-17; spec §3.9; 01 §3.2; phase 12 decisions C and I.

## Security notes

- Every page carries the same content security policy as a meta tag. It allows scripts and style sheets from your own site only, and no inline scripts. The one inline style, which hides content that needs JavaScript, is allowed by its hash (04 M7, T8.2).
- Every internal URL is relative to the page, so the site works under any folder. Only the canonical and Open Graph URLs use your site's configured URL (05 B9).
- A page from a module that works without JavaScript can't ask for a script it doesn't use: its `data-requires-js` marks are removed, and libraries that need JavaScript are refused (04 M7).

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-17 | Unreleased | Page assembly adds the noscript notice and style to pages whose module needs JavaScript, loads scripts only where a page uses them, and puts the same content security policy on every page. | [#40](https://github.com/emiliacrustelia/camilla/pull/40) |
