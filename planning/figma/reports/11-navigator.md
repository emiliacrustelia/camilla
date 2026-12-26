# Design 11: Entries page, publishing and Properties, checkpoint report (2026-12-25)

Source: https://www.figma.com/design/nhz8lp4KCGGFjJkJUMMDBu/Camilla-Editor?node-id=48-6271 (page `11 Entries page, publishing and Properties`, 76 screen frames plus the components and notes sheets)
Verdict: usable with gaps. Everything the entries page, publishing and Properties need is drawn as decided, and so are Account and Settings. No CONFLICT is open. Before building: decisions (questions 15 to 17, 19 and 20) and small fixes in Figma.

Second check; the first was on 2026-12-24. Judged against 03 §11 as rewritten by DEC-35, and [`design-decisions/11.md`](../design-decisions/11.md); rows are given in brackets. Where the decisions differ from 03, they win, and 03 is listed under "Spec changes the decisions need". Build from this page only, not from `11 Prototype (click-through)`; the variables under `prototype/` are not tokens.

Read through the Figma connector, read-only: all frames, variables, styles, component notes and sheet text. The measurements below were computed from the file. Pictures were taken of the new and changed frames.

| Requested (03, decisions) | Found | Notes |
|---|---|---|
| Entries page: Drafts, Posts, Pages; exceptions named | yes | 1920, 1280, 768 in both modes; "Leaving your site…" and "Checking…" at 1280 |
| New site; loading | yes | 1920, 1280, 768 |
| Search: closed, open, suggestions, one label, combined query, no results | yes | 1280; one label also at 768 |
| Unpublish and Delete: row icons on hover, focus and touch | yes | |
| Confirmations: a post, a draft, a post that others link to | yes | 1280; `delete-post` also at 768 |
| Confirmations name a post that shows part of this one | yes | new: Unpublish and Delete at 1280 |
| After Unpublish, with Undo | yes | 1280 |
| Publish window: all states of a draft's address, a changed post, every changed post | yes | all fit the screen |
| Full public notice in every publish window | yes | all 8 variants and all 15 frames that show the window |
| Missing title: "Give it a title first." (19) | yes | new, 1280 and 768 (question 14) |
| Properties: a draft, a post, suggestions, errors, address changed, Advanced | yes | a post at 1920, 1280, 768 in both modes; the rest at 1280 |
| Account and Settings (15 to 17, 20) | yes | new: Account at three sizes; Settings at three sizes in both modes; pointed at; shortcuts off (questions 12, 13, 15, 16) |
| The way to references, site settings and modules | yes | they join Settings later (Designs 18 and 19); permissions (Design 27) aren't mentioned |
| A choice in "New entry" for several types | no | needed once a second content type can be installed, not for phase 16 |
| Published site: moved-post strip, page at an old address | yes | 1280 and 390; the other sizes belong to Design 2 |
| Components | yes | 23, each with a behaviour note; `Sample draft` is example content |
| States: default, hover, focus | partly | not drawn for the rows and buttons in Account and Settings (question 18) |
| Interactions, accessibility | yes | notes sheet and component notes; 547 prototype links, none broken |
| Responsive; 44px below 1024px (11, 18) | partly | Properties, Account and Settings have 44px; the windows don't (question 6) |
| Tokens: chips, row title style, duration, opacity | yes | |
| Every colour has Light and Dark; no raw colour values | yes | 338 of 5,476 solid paints are unbound, all inside the sample picture |

## Contrast

| Pair | Light | Dark |
|---|---|---|
| Label text on its background | 11.86:1 | 9.84:1 |
| Pressed label | 4.60:1 | 5.76:1 |
| Strip on a moved post | 7.57:1 | 6.39:1 |
| Muted text on the panel and windows | 5.57:1 | 5.55:1 |
| `on-accent` on `danger` (Delete) | 7.32:1 | 7.31:1 |
| Edge of a text box on the panel and windows | 3.50:1 | 3.14:1 (was 2.88:1) |
| "Title" prompt in `publish-no-title` | **2.03:1** (question 14) | not drawn |

Faded on purpose, and not text to read while faded: the page behind Properties (35%) and Account behind Settings (50%, or 85% when pointed at).

## Token map

New since Design 8; the rest is in [report 08](08-editor-shell.md).

| Figma variable | CSS custom property | Modes |
|---|---|---|
| `ed/color/{chip-bg,chip-text,chip-bg-on,chip-text-on}` | `--ed-color-chip-*` | Light, Dark |
| `site/color/{notice-bg,notice-text}` | `--site-color-notice-*` | Light, Dark; same values in the published-site file, which is their source |
| `ed/motion/slow` | `--ed-motion-slow` | 240 ms; named in the notes for Properties, Account and Settings |
| `ed/opacity/behind` | `--ed-opacity-behind` | 35%; bound in the 10 Properties frames with a page behind |
| `ed/space/end` | `--ed-space-end` | 58 px; bound in `Sample draft` and its copies |
| text style `ed/row-title` | none | `ed/font/body`, `ed/text/xl`, line height 140% |

## Spec changes the decisions need

Not applied yet. DEC-35 covers rows 1 to 14; these come from rows 15 to 21.

| Where | Now | Change |
|---|---|---|
| 03 Design 11, Frames | "Still to draw": the way to references, settings, modules and permissions; the missing title | drawn: Account and Settings; "Give it a title first."; what's left is the choice in "New entry" |
| 03 Design 11, Components and Interactions | | add Account panel and Settings panel, and how they open, stack and close (16, 20) |
| 03 Design 11, Interactions | "an invalid address or no title moves the cursor to the problem" | without a title the publish window doesn't open; a short message shows (19) |
| 03 Design 11, Accessibility | "The single-key shortcuts can be turned off (Design 8)" | every shortcut, in Settings; Account and Settings are labelled regions |
| 03 Design 11, Tokens | "a duration for Properties and an opacity for the page behind it" | `--ed-motion-slow`, `--ed-opacity-behind`, `--ed-space-end` |
| 03 Designs 18 and 19 | a site settings page; module management | part of Settings, behind the profile icon. To settle there: a list of references or modules may not fit a 340px panel |
| 03 Design 27 | "permission overview in settings" | where it goes in Settings is still to decide |
| DEC-34, DEC-35; 01 §6.1; 02 §2.1 | the Shortcuts window turns off single keys | as in [report 08](08-editor-shell.md); one new DEC for Designs 8, 11 and 14 together |

## Gaps and questions for the designer

Questions 1 to 11 are from 2026-12-24.

1. **Settled and drawn: the public notice** in full (DEC-35).
2. **Settled and drawn: turning off "/" and "?"** in Settings (15, 17). "?" isn't listed in the Shortcuts window yet.
3. **Settled and drawn: the way to references, site settings and modules** (16).
4. **Settled and drawn: text box edges in dark mode.**
5. **Settled and drawn: the panel's 240ms, the page's 35% and the row title's line height.**
6. **44px below 1024px, partly drawn (18).** Still small at 768: the buttons in `delete-post`, `publish-draft`, `publish-changes-markdown` and `publish-changes-markdown-dark` (34px), and the address and label boxes in `publish-draft` (36px). The build uses 44px.
7. **Settled: publishing with an invalid address** moves the cursor to it (DEC-35). The notes sheet still says "Publish waits until the address is valid".
8. **Settled and drawn: "Give it a title first."** (19).
9. **Settled: Undo after Unpublish or Delete** (DEC-35).
10. **An Unpublish or Delete that didn't finish** needs drawing in Design 10 (DEC-35).
11. **Settled and drawn: entries that show part of the post** (DEC-35).

New on 2026-12-25:

12. **Two sentences in Settings.** "Saved to your account, so it follows you to any computer you sign in on." becomes "Saved on this computer." (decided by the user). "References, the site's own settings and modules come here later (Designs 18 and 19)." is a note for us, not for the writer. The build leaves it out; suggested: remove it from the panel and keep it in the notes sheet.
13. **The "/" next to Search stays in `settings-shortcuts-off`,** although "/" does nothing then. The ⌘K hint is gone, as it should be. Suggested: hide "/" too.
14. **The "Title" prompt is too light in `publish-no-title`.** It uses `ed/color/text-dimmed` (2.03:1), with a dark cursor. The empty entry in Design 8 uses `text-muted` (5.26:1) and a rust cursor (`08.md`, R5). The build follows Design 8.
15. **Decision: reaching everything by keyboard with shortcuts off (17).** ⌥F10 is the keyboard way to the selection menu, and ⌥Return the way to a note. Turned off, someone who uses only the keyboard can't format selected text or open a note (WCAG 2.1.1).
    - (a, recommended) These two keep working, like Esc and Tab, because they are the only way. Typed marks (`#`, `>`, `-`, `$`, `[^`, and "/" on an empty line) keep working too, because they are writing, not shortcuts. Settings says so in its explanation.
    - (b) Everything goes off, and Tab reaches the selection menu and the notes another way. That needs a design.
16. **Account in the editor.** It is drawn on the entries page only. Suggested, following the rules already decided: it pushes the editor in the same way; it covers the text where pushing would leave under 650px, like the problems panel (`14.md`, row 14); and only one side panel is open at a time, so opening Account closes Properties or the problems panel.
17. **Decision: sizes without a variable.** See [report 08](08-editor-shell.md), question 9.
18. **Hover and focus** aren't drawn for Settings, Sign out, Back and × in the two panels. Suggested: like the items of the "…" menu (Design 8).
19. **Decision: "Publish changes" when one of several posts has to be fixed first** (found later on 2026-12-25). Nothing says whether it holds back the others. Recommended: the ready posts go out, and the window names the ones that stay behind.
20. **Decision: the Shortcuts window and the key hints while shortcuts are off** (found later on 2026-12-25). Recommended: all hints go, and the window says that shortcuts are off and where to turn them on.

Correction for `design-decisions/11.md`: the change of `ed/color/border-strong` does reach Design 8's dark frames. The track of the Markdown switch uses it (3.77:1), so nothing needs redrawing.

## PROPOSAL items present / absent

03 lists none for Design 11.
