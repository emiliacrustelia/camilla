# Design 01: Design tokens and base type scale, checkpoint report (2026-12-23)

Source: https://www.figma.com/design/XgUw6l3DiweXsojMlqI292/Camilla-Published-site?node-id=0-1 (page `01 Design tokens and base type scale`, 21 frames)
Verdict: usable with gaps

Read through the Figma connector, read-only: frame list, all local variables and styles, and previews of eight frames. The contrast table was recomputed from the variables, and every ratio matches.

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
| Body line length at all V7 | yes | 14 prose frames, V7 in light and dark; about 66 letters from 768px up, about 41–50 on phones (estimated from the text width) |
| Contrast table, every pair including dimmed text | partly | `01 / contrast / sheet`; dimmed text on `surface` is missing and fails (gap 2) |
| Focus ring 3:1 | yes | 5.44:1 or better on `bg`, `surface` and `surface-raised` |
| Minimum target 24px (2.5.8) | no | gap 5 |
| `--site-*` tokens | yes | all present; `--site-shadow-1` to `-3` are effect styles, not variables |
| `--ed-*` mirror set | partly | in this file too; no `ed/bp/*`, `ed/leading/heading`, `ed/color/text-dimmed-more` or `ed/color/link-dimmed-more` (gap 4) |
| No raw hex values | yes | every solid fill and stroke is bound to a variable |
| Components, prototype flows | none asked | |

## Token map

Every `semantic` and `responsive` variable carries its CSS name as web code syntax, and the names map one-to-one. `primitive` variables are hidden from publishing and have no CSS name, as 03 asks.

| Figma variable | CSS custom property | Modes |
|---|---|---|
| `site/color/{bg,surface,surface-raised,text,text-muted,text-dimmed,text-dimmed-more,link,link-visited,link-underline,link-dimmed,link-dimmed-more,accent,border,border-strong,focus-ring,focus-glow,selection,danger,warning,success,info,shadow}` | `--site-color-*` | Light, Dark |
| `ed/color/*`: the same, without `text-dimmed-more` and `link-dimmed-more` | `--ed-color-*` | Light, Dark (same values as `site`) |
| `site/font/{body,heading,mono}` | `--site-font-*` | same in both; Figma holds stand-in fonts, the real stacks are on the type sheet |
| `ed/font/{body,heading,ui,mono}` | `--ed-font-*` | same in both |
| `site/text/{xs,sm,base,lg,xl,2xl,3xl}` | `--site-text-*` | base: 12, 14, 17, 20, 24, 29, 35; sm, md, lg: 12, 14, 18, 22, 28, 35, 44 |
| `ed/text/{xs,sm,base,lg,xl,2xl,3xl,prose}` | `--ed-text-*` | 11, 12, 14, 16, 18, 22, 28; prose 18 |
| `site/leading/{body,heading,ui}` | `--site-leading-*` | 1.6, 1.2, 1.4 |
| `ed/leading/{ui,prose}` | `--ed-leading-*` | 1.4, 1.6 |
| `site/space/1`–`10`, `ed/space/1`–`10` | `--site-space-*`, `--ed-space-*` | 4, 8, 12, 16, 24, 32, 48, 64, 96, 128 px |
| `site/radius/1`–`3`, `ed/radius/1`–`3` | `--site-radius-*`, `--ed-radius-*` | 2, 4, 8 px |
| `site/motion/{fast,base}`, `ed/motion/{fast,base}` | `--site-motion-*`, `--ed-motion-*` | 120, 200 ms; 0 ms with reduced motion |
| `site/measure`, `ed/measure` | `--site-measure`, `--ed-measure` | 29.5 em |
| `site/z/{base,raised,sticky,popover,overlay,toast}` | `--site-z-*` | 0, 10, 100, 1000, 1100, 1200 |
| `site/bp/{sm,md,lg}` | `--site-bp-*` | 480, 1024, 1440 px |
| effect styles `site/shadow/1`–`3`, `ed/shadow/1`–`3` | `--site-shadow-*`, `--ed-shadow-*` | colour from `*/color/shadow` |
| effect styles `site/focus-glow`, `ed/focus-glow` | none named | colour from `*/color/focus-glow` |

For phase 16's token pipeline:

- Number variables have no unit in Figma. The units (px, em, ms, none) come from the sheets.
- Shadows and the focus glow must be read from the effect styles.
- Font stacks come from the type sheet, not from the variables' values.
- `var()` doesn't work in a media query, so breakpoints have to be written into the generated CSS and TS constants.

## Gaps and questions for the designer

1. **Contrast of dimmed text: decided, keep 3:1** (user, 2026-12-23). The design gives dimmed text and links a 3:1 floor, with 4.5:1 under `prefers-contrast: more`. 03 Design 3 says "dim contrast still passes 1.4.3", which is 4.5:1 for body text, and the annotation spec's accessibility section also names 1.4.3 for dimmed text, so this was raised as a CONFLICT. The 3:1 floor is now a deliberate exception, recorded in `prompts/PROGRESS.md` until it is folded into a DEC, 03 and the spec. It applies from phase 18 (annotation focus).
2. **Dimmed text on `surface`** (the code block background) isn't in the contrast table. In dark mode it is 2.88:1, and dimmed links are 2.99:1, both under the 3:1 floor, so these need a fix in Figma before phase 18. On `surface` the `-more` colours also miss 4.5:1: text 4.42:1 in light, links 4.32:1 in light and 4.41:1 in dark.
3. **Line heights without a token.** The type sheet uses 1.25 (h2), 1.3 (h3) and 1.5 (small, caption, code), but only 1.6, 1.2 and 1.4 have variables. Code can't use raw values, so either add variables (for example `site/leading/h2`, `h3`, `small`, and `ed/leading/code`) or move those styles to the existing three.
4. **Missing editor tokens.** Is it intended that the editor has no `ed/bp/*`, no `ed/leading/heading` (the `ed/prose-heading` style uses 1.2) and no `-more` dimmed colours? `ed/z/*` can wait for Design 8, which lists it.
5. **Minimum target size (24px)** isn't shown or noted. The site checks already enforce 24×24 px (02 §4.3, check 7), so a note is enough.
6. **How dark mode is chosen** isn't stated: follow the system setting, a switch for the reader or author, or both. A switch needs a place in Design 2 (site) and Design 8 (editor).
7. **Text on `accent`** has no token, for example the label of a filled "Publish" button. `bg` on `accent` would pass (5.84:1 light, 9.31:1 dark). Best settled in Design 8.
8. **Montserrat SemiBold** is self-hosted by the design. The font file isn't in the repo, and adding it (with its licence) needs the user's OK when a phase first uses it.

## PROPOSAL items present / absent

- **Light and dark modes: present.** The `semantic` collection has Light and Dark modes, and the sheets and prose frames show both, so they are to be built as `[data-theme]` (phase 16 task 1). Gap 6 is open.
