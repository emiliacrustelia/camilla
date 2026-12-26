# Design 08: Editor app shell and navigation, checkpoint report (2026-12-25)

Source: https://www.figma.com/design/nhz8lp4KCGGFjJkJUMMDBu/Camilla-Editor?node-id=0-1 (page `08 Editor app shell and navigation`, 50 screen frames plus the components and notes sheets)
Verdict: complete. Every requested frame, component and token is there. Decisions are needed before building: sizes that have no variable, in Designs 8, 11 and 14 together (question 9), and three situations that 03 doesn't ask for but phase 16 meets (questions 11 to 13).

Third check; the first two were on 2026-12-24. Judged against 03 §8, DEC-34, DEC-35 and [`design-decisions/08.md`](../design-decisions/08.md). Where the decisions differ from 03, they win, and 03 is listed under "Spec changes the decisions need". Build from this page only, not from `08 Prototype (click-through)`; the `prototype only` variables are not tokens.

Read through the Figma connector, read-only: all frames, variables, styles, component notes and sheet text. The measurements below were computed from the file. Pictures were taken of the changed frames.

| Requested (03, decisions) | Found | Notes |
|---|---|---|
| Writing, light and dark | yes | 1920, 1280, 768 in both modes |
| Empty entry | yes | 1280 |
| Markdown pane open | yes | 1920, 1280, 768 in both modes |
| Markdown that can't be read | yes | 1280 |
| A note in focus, beside and below the text, with and without the Markdown pane | yes | beside at 1920 and 1280; panel below at 768; `note-focused-markdown` at 1280 |
| Selection menu, and its "…" | yes | menu at 1280 and 768, "…" at 1280 |
| Insert row | yes | 1280, 768; now scrolled, two lines above the bottom |
| Contents list under the title; side contents open | yes | list at 1280 and 768; side contents at 1280, with and without the Markdown pane |
| Top bar faded while typing | yes | 1280 |
| "…" menu | yes | 1280, 768; Design 14 adds "Check for problems" (its `More menu · check` is the one to build) |
| Account menu | replaced | by the Account panel of Design 11 (rows 16 and 20); the old frame and component are still here (question 10) |
| Shortcuts, with a line for search | yes | 1280, 768; now with "Check for problems" ⌘; and "Search your entries" / |
| Shortcuts: a switch to turn off `/` and `?` | replaced | by Settings in Design 11 (rows 15 and 17) |
| Light/dark switch, off and on | yes | its note has the reset rule |
| Preview | replaced | by Design 14; this frame is an early stand-in |
| Checking, published, publish failed, undo toast | yes | 1280; the failure's wording belongs to Design 10 |
| Connection lost, setup permissions, loading, signed out | yes | 1920, 1280, 768 |
| Components: top bar, switches, side contents, banner, toast, dialog, tooltip | yes | each with a behaviour note |
| States: default, hover, focus, disabled where relevant | yes | no pressed state (question 3) |
| Save status: Saving…, Saved, Not saved, Checking…, Live | yes | `Status` |
| Interactions, accessibility notes | yes | notes sheet and component notes; 372 prototype links, none broken |
| Responsive | yes | some 768 targets are drawn under 44px (question 2) |
| Tokens; Light and Dark for every colour | yes | none missing |
| No raw colour values | yes | 611 of 4,279 solid paints are unbound, all inside the sample picture |

## Changes since the second check

- `ed/color/border-strong` is `color/warm/450` (#7B746C) in dark.
- `ed/space/end` is new and is the bottom padding of Sample entry, in all five variants. The notes sheet explains it.
- The Shortcuts window, the dark mode switch's note and the two insert-row frames are changed as [`08.md`](../design-decisions/08.md) says.
- Nothing else moved: the same 50 frames, at their exact sizes, with no window past the edge of its screen.

## Contrast

All text is 4.5:1 or better, except the text that is dimmed on purpose.

| Pair | Light | Dark |
|---|---|---|
| Source text on the Markdown pane, lowest role | 5.52:1 (code) | 6.64:1 (links) |
| Source text on the current line, lowest role | 4.77:1 (code) | 5.12:1 (links) |
| Note tag: `accent` on `selection` | 4.60:1 | 5.76:1 |
| Error label: `danger` on the pane | 6.71:1 | 5.92:1 |
| Edge of a text box, `border-strong`, on `surface-raised` | 3.50:1 | 3.14:1 (was 2.88:1) |
| Switch track, off, `border-strong`, on the page | 3.30:1 | 3.77:1 |
| `on-accent` on `accent` | 5.84:1 | 9.31:1 |
| Dimmed text on the page (about 2:1, DEC-34) | 2.03:1 | 2.04:1 |
| Dimmed text and links with `prefers-contrast: more`, lowest | 4.91:1 | 4.96:1 |

## Token map

All 114 variables for the editor and the strip have a web name that matches their own name, with two exceptions: `ed/width/prose` uses `--ed-measure` on purpose, and `ed/color/device` is wrong (report 14, fix 12).

| Figma variable | CSS custom property | Modes |
|---|---|---|
| `ed/color/{bg,surface,surface-raised,text,text-muted,text-dimmed,text-dimmed-more,link,link-visited,link-underline,link-dimmed,link-dimmed-more,accent,on-accent,border,border-strong,focus-ring,focus-glow,selection,danger,warning,success,info,shadow,surface-inverse,surface-inverse-hover,on-inverse,on-inverse-active,scrim}` | `--ed-color-*` | Light, Dark |
| `ed/color/md-{bg,line,line-number,fence,properties,marker,link-address,link,image,heading,emphasis,code,formula}` | `--ed-color-md-*` | Light, Dark |
| `ed/font/{body,heading,ui,mono}` | `--ed-font-*` | same in both |
| `ed/text/{xs,sm,control,base,lg,xl,2xl,3xl,prose,title}` | `--ed-text-*` | 11, 12, 13, 14, 16, 18, 22, 28, 18, 44 px |
| `ed/leading/{ui,prose,heading,h2,h3,code,source}` | `--ed-leading-*` | 1.4, 1.6, 1.2, 1.25, 1.3, 1.5, 1.75 |
| `ed/space/1`–`10`, `ed/space/line` | `--ed-space-*` | 4, 8, 12, 16, 24, 32, 48, 64, 96, 128; 29 px |
| `ed/space/end` (new) | `--ed-space-end` | 58 px; its note gives `calc(2 * var(--ed-space-line))` |
| `ed/radius/1`–`3` | `--ed-radius-*` | 2, 4, 8 px |
| `ed/motion/{fast,base}`, `ed/motion/slow` (new) | `--ed-motion-*` | 120, 200, 240 ms; 0 ms with reduced motion |
| `ed/measure` | `--ed-measure` | 29.5 em |
| `ed/z/{base,raised,sticky,popover,overlay,toast}` | `--ed-z-*` | 0, 10, 100, 1000, 1100, 1200 |
| `ed/bp/{sm,md,lg}` | `--ed-bp-*` | 480, 1024, 1440 px |
| `ed/size/{bar,bar-touch,control,control-touch,round,icon,icon-menu,soft-edge}` | `--ed-size-*` | 48, 52, 32, 44, 34, 20, 18, 8 px |
| `ed/width/{note,menu,side,dialog}` | `--ed-width-*` | 220, 220, 230, 460 px |
| `ed/width/prose` | none: its web name is `--ed-measure` | 531 px, which is 29.5 em at 18px |
| `ed/opacity/{rest,faded}`, `ed/opacity/behind` (new) | `--ed-opacity-*` | 50%, 30%, 35% |
| effect styles `ed/shadow/1`–`3`, `ed/focus-glow` | `--ed-shadow-*`; none named for the glow | colour from `ed/color/shadow`, `ed/color/focus-glow` |

`ed/motion/slow` and `ed/opacity/behind` are used by Designs 11 and 14, not on this page. For phase 16's token pipeline: leave out the `primitive` and `prototype only` collections. The pane's 1400px and the notes' 850px limits are written in 03 and the notes; they are not variables.

## Spec changes the decisions need

Not applied yet. They come from the changes of 2026-12-25 in `11.md` and `14.md`.

| Where | Now | Change |
|---|---|---|
| 03 Design 8, Frames | "account menu"; shortcuts "with a switch that turns off the shortcuts made of one key" | the Account panel of Design 11; no switch in the window; a line for "Check for problems" |
| 03 Design 8, Components | "account menu"; "…" holds Publish, Preview, Properties, Shortcuts and the word count; "no side panel" | the profile icon opens Account; "Check for problems" comes after Publish; the top bar can show the problem count and "Back to preview"; three panels exist (Properties, Account with Settings, problems) |
| 03 Design 8, Interactions | `?` and ⌘K always work | not while shortcuts are off in Settings |
| 03 Design 8, Tokens | | add `--ed-space-end` |
| 03 Revision 2026-12-25; DEC-34 and DEC-35 on the Shortcuts window | "the Shortcuts window can turn off the single-key shortcuts" | Settings turns off every shortcut; needs a new DEC |
| 01 §6.1, 02 §2.1 | "single-key shortcuts on or off" | "keyboard shortcuts on or off", still on this computer |

## Gaps and questions for the designer

1. **Settled: the light/dark switch.** On/off, as drawn (2026-12-24).
2. **Targets below 1024px.** At 768 these are drawn under 44px: the selection menu's buttons (28×30), the "+" and × buttons (34×34), contents items (30px high) and the buttons Close, Retry, Review and Sign in (34px high). The build follows the 44px rule. The selection menu gets visibly larger; redrawing that one frame would show how.
3. **Pressed state.** No component draws one. Suggested: pressed looks like hover.
4. **Settled: tokens in 03.**
5. **Settled: the Contents note.**
6. **Wording still open:** the notice for a service that runs as administrator (DEC-31), and publish failures (Design 10). The signed-out screen is question 11.
7. **Settled: turning off "/" and "?"** is in Settings (Design 11, rows 15 and 17). "?" itself isn't listed in the Shortcuts window yet.
8. **Settled: text box edges in dark mode** are 3.14:1.
9. **Sizes without a variable (Designs 8, 11 and 14).** The editor's code may only use tokens for spacing, radii and durations (`.claude/rules/ui-frontend.md`), and phase 16 adds a check for it. Many small gaps and paddings in the components fall between the steps of `ed/space`. The first two checks missed this.

   | | Design 8 | Design 11 | Design 14 |
   |---|---|---|---|
   | Gaps and paddings (px) | 2, 3, 5, 6, 10, 14, 20 | 2, 3, 5, 6, 7, 9, 10, 14, 20, 84, 108 | 2, 5, 6, 9, 10, 14, 20, 28, 38, 40 |
   | Corners (px) | 1, 9, 17 (fully round) | 6, 18 (fully round) | 6; 22, 26, 40 (the drawn devices) |
   | Durations | | | 300 ms, 1.6 s |
   | Opacity | | 50%, 85% (Account behind Settings) | |

   Some values match a variable but aren't bound to it (4, 8, 12, 16, 24 and 32px; corners of 2, 4 and 8px), mostly in the Account and Settings panels and in Design 14. The build uses the variable there.
   - (a, recommended) Add the in-between values as variables in Figma, and round the rare ones (5, 7, 9) to a neighbour where nobody would see it. One place to change them, and the rule stays.
   - (b) Allow small raw sizes inside components. That changes CLAUDE.md, `ui-frontend.md` and phase 16's check.
10. **The old account menu.** `08 / account-menu / 1280x800` and the component `Account menu` show "Signed in with GitHub" and "Sign out" only, and the note of `Account button` still says that it opens a menu. Suggested: remove the frame and the component, and say in the note that the button opens the Account panel (Design 11).

Found while collecting the open decisions, later on 2026-12-25:

11. **Decision: signing out.** The signed-out screen covers everything and says "Sign in to keep writing", but only publishing needs GitHub (02 J8.3). Recommended: signing out disconnects GitHub only, writing goes on, and Publish asks to sign in. That changes 01 §6.1, where logout ends the sessions.
12. **Decision: when Camilla was stopped.** The port changes at every start (01 §6.4), so an old window can never reconnect, and Retry can't help. Recommended: after a failed Retry the banner says to open Camilla again, with "Copy my text" when something is unsaved.
13. **Decision: an entry changed somewhere else** (another window, another program). 02 J3.3 asks "mine, theirs, or a text merge", and phase 16 builds it, but no screen is drawn.
14. **Parts that exist twice:** Top bar, More menu, Entry row and Publish window each have a second version in Design 14. Each pair should become one component.

## PROPOSAL items present / absent

03 lists none for Design 8.
