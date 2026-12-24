# Design 01: Design tokens and base type scale, checkpoint report (2026-12-24)

Source: https://www.figma.com/design/XgUw6l3DiweXsojMlqI292/Camilla-Published-site?node-id=0-1 (page `01 Design tokens and base type scale`, 21 frames)
Verdict: complete for the published site (`--site-*`). The full `--ed-*` set now lives in the editor's Figma file and is checked with Design 8.

The decisions behind this design are in [`design-decisions/01.md`](../design-decisions/01.md). Its hex values are starting points; the Figma variables are final.

Second check; the first (2026-12-23) found it usable with gaps. Read through the Figma connector, read-only: all frames, variables, styles and sheet text, and previews of seven frames. The contrast ratios were recomputed from the variables, and all of them match the sheet.

| Requested (03) | Found | Notes |
|---|---|---|
| Colour ramp and semantic roles | yes | `01 / colour-light / sheet`, `01 / colour-dark / sheet`; the hex labels match the variables in both modes |
| Type scale specimen (display, h1–h4, body, small, caption, code, math) | yes | `01 / type / sheet`, for below 480px and from 480px; also `em`, `strong`, `label` and the editor's styles |
| Spacing, radius, elevation, motion, z-index, breakpoints | yes | `01 / tokens / sheet`; shadows are marked provisional |
| Long prose specimen (headings, lists, blockquote, links) | yes | `01 / prose-light / …` and `01 / prose-dark / …`; also inline code, a code block, math and a figure |
| Link states: default, visited, hover, focus, active | yes | `01 / links-states / sheet`, light and dark |
| Text selection colour | yes | `site/color/selection` |
| Reduced-motion variant of durations | yes | as notes: both durations become 0ms |
| Type scale per breakpoint | yes | `responsive` collection, modes base, sm, md, lg; stepped, with one step at 480px |
| Body line length at all V7 | yes | 14 prose frames, V7 in light and dark; text 531px wide from 768px up, 312–382px on phones |
| Contrast table, every pair including dimmed text | yes | `01 / contrast / sheet`, now with dimmed text and links on `surface`; two small pairs aren't listed (question 4) |
| Focus ring 3:1 | yes | 5.44:1 or better on `bg`, `surface` and `surface-raised` |
| Minimum target 24px (2.5.8) | yes | `01 / notes / sheet`: every control at least 24×24px, links inside a sentence exempt |
| `--site-*` tokens | yes | all present; `--site-shadow-1` to `-3` are effect styles, not variables |
| `--ed-*` mirror set | starting copy | the notes say the editor file has the full set and wins if the two differ; not verified, since that file has no link yet (question 1) |
| No raw hex values | yes | all 1,654 solid fills and strokes are bound to a variable |
| Components, prototype flows | none asked | |

## Changes since the first check

- Dimmed text and links on `surface` now reach 3:1 in both modes (3.05:1 or better), and the `-more` colours reach 4.5:1 there (4.58:1 or better).
- New line-height variables: `site/leading/h2`, `h3` and `small`; `ed/leading/heading` and `code`. The type sheet names the three new `site` ones where they apply.
- New notes on target size and on where the editor tokens live. The contrast sheet and the notes record the 3:1 floor for dimmed text as a decision.
- `ed/color/text-dimmed` and `ed/color/link-dimmed` no longer match the published site: they are now about 2:1 (question 2).

## Token map

Every `semantic` and `responsive` variable carries its CSS name as web code syntax, and the names map one-to-one. `primitive` variables are hidden from publishing and have no CSS name, as 03 asks.

| Figma variable | CSS custom property | Modes |
|---|---|---|
| `site/color/{bg,surface,surface-raised,text,text-muted,text-dimmed,text-dimmed-more,link,link-visited,link-underline,link-dimmed,link-dimmed-more,accent,border,border-strong,focus-ring,focus-glow,selection,danger,warning,success,info,shadow}` | `--site-color-*` | Light, Dark |
| `ed/color/*`: the same, without `text-dimmed-more` and `link-dimmed-more` | `--ed-color-*` | Light, Dark (same values as `site`, except `text-dimmed` and `link-dimmed`) |
| `site/font/{body,heading,mono}` | `--site-font-*` | same in both; Figma holds stand-in fonts, the real stacks are on the type sheet |
| `ed/font/{body,heading,ui,mono}` | `--ed-font-*` | same in both |
| `site/text/{xs,sm,base,lg,xl,2xl,3xl}` | `--site-text-*` | base: 12, 14, 17, 20, 24, 29, 35; sm, md, lg: 12, 14, 18, 22, 28, 35, 44 |
| `ed/text/{xs,sm,base,lg,xl,2xl,3xl,prose}` | `--ed-text-*` | 11, 12, 14, 16, 18, 22, 28; prose 18 |
| `site/leading/{body,heading,h2,h3,ui,small}` | `--site-leading-*` | 1.6, 1.2, 1.25, 1.3, 1.4, 1.5 |
| `ed/leading/{prose,heading,ui,code}` | `--ed-leading-*` | 1.6, 1.2, 1.4, 1.5 |
| `site/space/1`–`10`, `ed/space/1`–`10` | `--site-space-*`, `--ed-space-*` | 4, 8, 12, 16, 24, 32, 48, 64, 96, 128 px |
| `site/radius/1`–`3`, `ed/radius/1`–`3` | `--site-radius-*`, `--ed-radius-*` | 2, 4, 8 px |
| `site/motion/{fast,base}`, `ed/motion/{fast,base}` | `--site-motion-*`, `--ed-motion-*` | 120, 200 ms; 0 ms with reduced motion |
| `site/measure`, `ed/measure` | `--site-measure`, `--ed-measure` | 29.5 em |
| `site/z/{base,raised,sticky,popover,overlay,toast}` | `--site-z-*` | 0, 10, 100, 1000, 1100, 1200 |
| `site/bp/{sm,md,lg}` | `--site-bp-*` | 480, 1024, 1440 px |
| effect styles `site/shadow/1`–`3`, `ed/shadow/1`–`3` | `--site-shadow-*`, `--ed-shadow-*` | colour from `*/color/shadow` |
| effect styles `site/focus-glow`, `ed/focus-glow` | none named | colour from `*/color/focus-glow` |

For phase 16's token pipeline:

- There are two source files: `--site-*` from this one, `--ed-*` from the editor file. The `ed/*` variables here are only a starting copy, so don't generate `ed.css` from them.
- Number variables have no unit in Figma. The units (px, em, ms, none) come from the sheets.
- Shadows and the focus glow must be read from the effect styles.
- Font stacks come from the type sheet, not from the variables' values.
- Text styles hold their line height as a plain percentage. The type sheet says which `leading` variable each style uses.
- `var()` doesn't work in a media query, so breakpoints have to be written into the generated CSS and TS constants.

## Gaps and questions for the designer

None of these blocks Design 1.

1. **Editor token set: check with Design 8.** This file has no `ed/bp/*`, `ed/z/*` or `-more` dimmed colours for the editor. The notes say the editor file has the full set.
2. **Dimmed text in the editor is about 2:1** (2.03:1 on `bg`, 1.7:1 on `surface-raised` in dark mode), "on purpose (Design 8)". The user's 3:1 decision covers annotation focus on the published site only, and Design 13 asks for a focus preview that mirrors the reader's dim mode. If these colours are only for disabled controls, WCAG 1.4.3 exempts them; if they are for text people still read, it's a further exception that needs the user's decision. To settle when Design 8 is checked.
3. **How dark mode is chosen** isn't stated: follow the system setting, a switch, or both. A switch needs a place in Design 2 (site) and Design 8 (editor).
4. **Two pairs missing from the contrast table.** `text-muted` on `selection` is 4.14:1 in light and 4.12:1 in dark, just under 4.5:1 (a selected caption). Dimmed text on `surface-raised` is 2.76:1 in dark mode, so dimmed content must not sit on that colour; to check in Designs 3 and 5.
5. **Text on `accent`** has no token, for example the label of a filled "Publish" button. `bg` on `accent` would pass (5.84:1 light, 9.31:1 dark). Best settled in Design 8.
6. **Montserrat SemiBold** is self-hosted by the design. The font file isn't in the repo, and adding it (with its licence) needs the user's OK when a phase first uses it.
7. **Wording only:** both colour sheets still say the `--ed-color-*` set uses the same values, which is no longer true for the two dimmed colours.
8. **Captions under a faded picture.** Decision 13 fades pictures to about 50–60% opacity. If the whole figure fades, its caption (`text-muted`) drops to 2.0–2.4:1 in light mode and 2.7–3.2:1 in dark, under the 3:1 floor for dimmed text. Fading only the picture and giving the caption `text-dimmed` avoids that; to settle in Designs 3 and 5.

Decided: dimmed text and links keep a 3:1 floor on the published site, with 4.5:1 under `prefers-contrast: more` (user, 2026-12-23; `prompts/PROGRESS.md`).

## PROPOSAL items present / absent

- **Light and dark modes: present.** The `semantic` collection has Light and Dark modes, and the sheets and prose frames show both, so they are to be built as `[data-theme]` (phase 16 task 1). Question 3 is open.
