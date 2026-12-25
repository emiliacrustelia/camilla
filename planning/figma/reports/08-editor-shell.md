# Design 08: Editor app shell and navigation, checkpoint report (2026-12-24)

Source: https://www.figma.com/design/nhz8lp4KCGGFjJkJUMMDBu/Camilla-Editor?node-id=0-1 (page `08 Editor app shell and navigation`, 50 screen frames plus the components and notes sheets)
Verdict: complete. Every requested frame, component and token is there. The one CONFLICT, the light/dark switch, is settled (question 1).

The decisions behind this design are in [`design-decisions/08.md`](../design-decisions/08.md) and DEC-34. Build from this page only, not from `08 Prototype (click-through)`; the `prototype only` variables are not tokens.

Read through the Figma connector, read-only: all frames, variables, styles, component notes and sheet text, and previews of 15 frames and two components. The contrast ratios were computed from the variables.

| Requested (03) | Found | Notes |
|---|---|---|
| Writing, light and dark | yes | 1920, 1280, 768 in both modes |
| Empty entry | yes | 1280 |
| Markdown pane open | yes | 1920, 1280, 768, and now in dark at all three |
| Markdown that can't be read | yes | 1280 |
| A note in focus, beside and below the text, with and without the Markdown pane | yes | beside at 1920 and 1280; panel below at 768; `note-focused-markdown` at 1280 |
| Selection menu, and its "…" | yes | menu at 1280 and 768, "…" at 1280 |
| Insert row | yes | 1280, 768 |
| Contents list under the title | yes | 1280, 768 |
| Side contents open | yes | 1280, with and without the Markdown pane |
| Top bar faded while typing | yes | 1280 |
| "…" menu, account menu, shortcuts | yes | 1280; "…" and shortcuts also at 768 |
| Light/dark switch, off and on | yes | in the top bar, in every frame that has the bar (question 1) |
| Preview | yes | 1280; its contents belong to Design 14 |
| Checking, published, publish failed, undo toast | yes | 1280; the failure's wording belongs to Design 10 |
| Connection lost, setup permissions, loading, signed out | yes | 1920, 1280, 768 |
| Components: top bar, light/dark switch, side contents, banner, toast, dialog, tooltip | yes | each with a behaviour note; also the skip link |
| States: default, hover, focus, disabled where relevant | yes | no pressed state is drawn (question 3) |
| Save status: Saving…, Saved, Not saved, Checking…, Live | yes | `Status` component |
| Interactions | yes | notes sheet, component notes and prototype links |
| Responsive | yes | pane 768px of 1920 (40%), 640px of 1280 (50%), replaces the editor at 768 |
| Accessibility notes | yes | landmarks, tab order, roles, live regions, reduced motion, more contrast; some 768 targets are drawn under 44px (question 2) |
| Tokens | yes | all present, the 13 `--ed-color-md-*` included |
| Every colour variable has Light and Dark | yes | none missing |
| No raw colour values | yes | 611 of 4,261 solid paints are unbound, all inside the sample picture, which is content |

## Changes since the first look

- **Markdown pane:** its own cool tint, `--ed-color-md-bg`, from under the bar to the bottom edge. The current line has a stronger band, `--ed-color-md-line`.
- **Source colours:** a colour per role (`--ed-color-md-*`). Colour only: one font, size, weight and upright style.
- **Light/dark switch:** `role=switch`, named "Dark mode", between the save status and "…"; a sun when off, a moon when on.
- **Dark Markdown frames** at all three sizes.

## Changes since the second check

Checked again on 2026-12-24, after the user updated the decisions; still complete.

- The notes sheet has the rule that setting the light/dark switch back clears the choice, and the corrected Contents note. The switch's own component note doesn't mention the rule yet.
- For Design 11: a `danger` kind of Button, "Recently deleted" in the entries page's "…" menu, and an optional small note in Dialog.
- `--ed-color-chip-*` are new; they are in [report 11](11-navigator.md).

## Contrast

| Pair | Light | Dark |
|---|---|---|
| Source text on the pane, lowest role | 5.52:1 (code) | 6.64:1 (links) |
| Source text on the current line, lowest role | 4.77:1 (code) | 5.12:1 (links) |
| Note tag: `accent` on `selection` | 4.60:1 | 5.76:1 |
| Error label: `danger` on the pane | 6.71:1 | 5.92:1 |
| Switch track, off, on the page | 3.30:1 | 3.45:1 |
| `on-accent` on `accent` | 5.84:1 | 9.31:1 |
| Dimmed text on the page (about 2:1, DEC-34) | 2.03:1 | 2.04:1 |
| Dimmed text and links with `prefers-contrast: more`, lowest | 4.91:1 | 4.96:1 |

The pane against the page is 1.09:1 in light and 1.24:1 in dark. That is a tint, not a control's edge, so no minimum applies.

This also settles Design 1's questions 1, 2 and 5: the editor's token set is here, its 2:1 dimming is DEC-34, and `--ed-color-on-accent` exists.

## Token map

| Figma variable | CSS custom property | Modes |
|---|---|---|
| `ed/color/{bg,surface,surface-raised,text,text-muted,text-dimmed,text-dimmed-more,link,link-visited,link-underline,link-dimmed,link-dimmed-more,accent,on-accent,border,border-strong,focus-ring,focus-glow,selection,danger,warning,success,info,shadow,surface-inverse,surface-inverse-hover,on-inverse,on-inverse-active,scrim}` | `--ed-color-*` | Light, Dark |
| `ed/color/md-{bg,line,line-number,fence,properties,marker,link-address,link,image,heading,emphasis,code,formula}` | `--ed-color-md-*` | Light, Dark |
| `ed/font/{body,heading,ui,mono}` | `--ed-font-*` | same in both; stand-in fonts, as in Design 1 |
| `ed/text/{xs,sm,control,base,lg,xl,2xl,3xl,prose,title}` | `--ed-text-*` | 11, 12, 13, 14, 16, 18, 22, 28, 18, 44 px |
| `ed/leading/{ui,prose,heading,h2,h3,code,source}` | `--ed-leading-*` | 1.4, 1.6, 1.2, 1.25, 1.3, 1.5, 1.75 |
| `ed/space/1`–`10`, `ed/space/line` | `--ed-space-*` | 4, 8, 12, 16, 24, 32, 48, 64, 96, 128; 29 px |
| `ed/radius/1`–`3` | `--ed-radius-*` | 2, 4, 8 px |
| `ed/motion/{fast,base}` | `--ed-motion-*` | 120, 200 ms; 0 ms with reduced motion |
| `ed/measure` | `--ed-measure` | 29.5 em |
| `ed/z/{base,raised,sticky,popover,overlay,toast}` | `--ed-z-*` | 0, 10, 100, 1000, 1100, 1200 |
| `ed/bp/{sm,md,lg}` | `--ed-bp-*` | 480, 1024, 1440 px |
| `ed/size/{bar,bar-touch,control,control-touch,round,icon,icon-menu,soft-edge}` | `--ed-size-*` | 48, 52, 32, 44, 34, 20, 18, 8 px |
| `ed/width/{note,menu,side,dialog}` | `--ed-width-*` | 220, 220, 230, 460 px |
| `ed/width/prose` | none: its code syntax is `--ed-measure` | 531 px, which is 29.5 em at 18px |
| `ed/opacity/{rest,faded}` | `--ed-opacity-*` | 50%, 30% |
| effect styles `ed/shadow/1`–`3`, `ed/focus-glow` | `--ed-shadow-*`; none named for the glow | colour from `ed/color/shadow`, `ed/color/focus-glow` |

For phase 16's token pipeline: Design 1's points on units, effect styles, fonts and breakpoints apply here too. Leave out the `primitive` and `prototype only` collections. The pane's 1400px and the notes' 850px limits are written in 03 and the notes; they are not variables.

## Gaps and questions for the designer

None of these blocks Design 8.

1. **Settled: the light/dark switch.** 03 asked for System, Light and Dark; Figma draws an on/off switch that follows the device until it is used. The user kept the drawn switch ("Update the spec", 2026-12-24), and 03 now says so. Setting the switch back to what the device uses at that moment clears the remembered choice, so the editor follows the device again. The published site's switch (Design 2) works the same way.
2. **Targets below 1024px.** 03 and the notes ask for 44px. In the 768 frames the top bar and the "…" menu have it; the selection menu's buttons (28×30), the "+" button (34×34), contents items (30px high) and the Close and Sign in buttons (34px high) don't. The notes give the rule, so the build follows them unless the user says otherwise. The selection menu gets visibly larger; redrawing that one frame would show how.
3. **Pressed state.** No component draws one. Suggested: pressed looks like hover.
4. **Settled: tokens in 03.** 03 now lists `--ed-color-md-*`, with `md-bg` as the pane's background.
5. **Settled: the Contents note.** It now says that the side contents is always on the published page, for entries with two or more sections, at 1024px and wider (DEC-34).
6. **Wording still open,** none of it for phase 16: the signed-out screen (before phase 23), the notice for a service that runs as administrator (phase 14, decision 6), and publish failures (Design 10).
7. **Turning off "?".** Shortcuts made of a single key need an off switch (WCAG 2.1.4). The Shortcuts window doesn't have one yet; see report 11, question 2.
8. **Text box edges in dark mode** are 2.88:1 on `surface-raised`; see report 11, question 4.

## PROPOSAL items present / absent

03 lists none for Design 8.
