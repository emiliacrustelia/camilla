# Third-party notices

Camilla's own code is under the licence in the repository's root. This file lists third-party material that is built into Camilla's binaries under a different licence.

## CSL styles and locale data in `render-core.wasm`

render-core formats citations and bibliographies with Hayagriva (MIT OR Apache-2.0). Hayagriva's archive embeds Citation Style Language (CSL) styles and locale files from the CSL project, and render-core uses these of them:

| Material | CSL id | Authors and contributors |
|---|---|---|
| American Psychological Association 7th edition | `http://www.zotero.org/styles/apa` | Brenton M. Wiernik, Andrew Dunning |
| Chicago Manual of Style 18th edition (notes and bibliography) | `http://www.zotero.org/styles/chicago-notes-bibliography` | Andrew Dunning |
| CSL locale files, including `locales-en-US.xml` | `https://github.com/citation-style-language/locales` | the CSL locale contributors |

These styles and locales are licensed under the Creative Commons Attribution-ShareAlike 3.0 Unported licence: <https://creativecommons.org/licenses/by-sa/3.0/>. Hayagriva stores them in a compiled form; the originals are at <https://github.com/citation-style-language/styles> and <https://github.com/citation-style-language/locales>.

The citation text that render-core writes into a site is output of these styles, not a copy of them.
