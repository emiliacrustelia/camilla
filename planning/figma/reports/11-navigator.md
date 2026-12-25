# Design 11: Entries page, publishing and Properties, checkpoint report (2026-12-24)

Source: https://www.figma.com/design/nhz8lp4KCGGFjJkJUMMDBu/Camilla-Editor?node-id=48-6271 (page `11 Entries page, publishing and Properties`, 61 screen frames plus the components and notes sheets)
Verdict: usable with gaps. What the user decided is drawn, and the wording matches. Before building: one CONFLICT (question 1), four small gaps in the drawing (questions 2 to 5), and the spec edits below. *2026-12-25: the conflict is decided and the spec edits are applied (DEC-35). The gaps in the drawing remain.*

The decisions behind this design are in [`design-decisions/11.md`](../design-decisions/11.md). Build from this page only, not from `11 Prototype (click-through)`; the variables under `prototype/` are not tokens.

Read through the Figma connector, read-only: all frames, variables, styles, component notes and sheet text, and previews of 25 frames. The contrast ratios were computed from the variables.

"Replaced" means the user decided on something else after 03 was written; the row of `11.md` is given.

| Requested (03) | Found | Notes |
|---|---|---|
| Entries page with posts and drafts | yes | 1920, 1280, 768, in both modes |
| Entry states: unsaved, changed since live, in review, draft | replaced (12) | "Changed since live", "Checking…", "Leaving your site…"; drafts have their own group |
| Module type icon, how folders appear | replaced (1, 1a) | one entry type so far; labels instead of folders |
| Home page in the list | yes | under "Pages", last (9) |
| New entry with path editor, conflict | replaced (2, 2a, 4) | a blank page first; the address is chosen in the publish window, with an error for a taken or invalid one |
| Move/rename dialog with reference warning | replaced (8, 8a) | "Change" next to the address in Properties; old addresses forward, so no warning |
| Delete with reference warning | yes | names the entries that link to the post; also Unpublish (7, 7a) |
| Empty site | yes | `new-site`, 1920, 1280, 768 |
| Search, and no results | yes | open, suggestions, one label, combined query, no results; one label also at 768 |
| The way to the site-wide screens | partly | only "Recently deleted" in "…" (question 3) |
| Properties: date, tags, web address, free-form rows | yes | 1920, 1280, 768, in both modes; other states at 1280 |
| Properties: title, subtitle, `series`, `part`, Draft switch | replaced (5b, 6, 6b, 7) | title and subtitle stay on the page; Unpublish replaces the switch |
| Loading | yes | 1920, 1280, 768 |
| Components | yes | 21, each with a behaviour note; `Sample draft` is example content |
| States: default, hover, focus | yes | no pressed state, as in Design 8 |
| Interactions | yes | notes sheet and component notes |
| Responsive: laptop, tablet landscape and portrait | yes | some 768 targets are drawn under 44px (question 6) |
| Accessibility | yes | headings and lists, named row icons, listbox, `alertdialog`, `inert` page, reduced motion |
| Tokens: `--ed-chip-*` | yes | named `--ed-color-chip-*`; `--ed-row-*` and `--ed-state-*` aren't needed |
| Every colour variable has Light and Dark | yes | none missing |
| No raw colour values | yes | 312 of 4,159 solid paints are unbound, all inside the sample picture, which is content |

Drawn here beyond the request:

- the publish window (part of Design 10): a draft, a changed post, several posts, and the address notes
- the strip on a post that took over an old address, and the page left at an old address (published site, Design 2)

## Contrast

| Pair | Light | Dark |
|---|---|---|
| Label text on its background | 11.86:1 | 9.84:1 |
| Pressed label | 4.60:1 | 5.76:1 |
| Strip on a moved post | 7.57:1 | 6.39:1 |
| Muted text on the panel and windows | 5.57:1 | 5.55:1 |
| `on-accent` on `danger` (Delete) | 7.32:1 | 7.31:1 |
| Edge of a text box on the panel and windows | 3.50:1 | **2.88:1** (question 4) |

## Token map

New since Design 8; the rest is in [report 08](08-editor-shell.md).

| Figma variable | CSS custom property | Modes |
|---|---|---|
| `ed/color/{chip-bg,chip-text,chip-bg-on,chip-text-on}` | `--ed-color-chip-*` | Light, Dark |
| `site/color/{notice-bg,notice-text}` | `--site-color-notice-*` | Light, Dark; same values in the published-site file, which is their source |
| text style `ed/row-title` | none | 18px, line height 1.45, neither bound to a variable (question 5) |

## Gaps and questions for the designer

1. **CONFLICT: the public notice is shorter than the approved one.** The publish window says "This version goes to your public GitHub repository right away, before the checks finish." The approved notice (02 J5, D11, 04 M12c) also says "If the checks fail, it stays visible in the pull request, even after Discard." Options:
   - (a, recommended) add that sentence in Figma. It tells the writer the one thing that can't be undone.
   - (b) keep the short notice and change 02 J5, 03 Design 10 and 04 M12.

   *Decided 2026-12-25: (a). Needs drawing.*
2. **Turning off "/" and "?".** The decisions and the notes say the Shortcuts window can turn them off (WCAG 2.1.4). The window in Design 8 has no such control, and it doesn't list "/" for search. Needs drawing.
3. **The way to references, site settings and modules** (Designs 18 and 19). 03 asks for one from this page. The "…" menu has Publish changes, Recently deleted and Shortcuts; the account menu has only Sign out. Phase 16 can go without it, but those screens can't be reached until it is drawn.
4. **Text box edges in dark mode.** `ed/color/border-strong` on `surface-raised` is 2.88:1; the edge of a text box needs 3:1 (WCAG 1.4.11). It affects every box in Properties and the publish window. Suggested dark value: #7B746C, which gives 3.14:1 there and 3.77:1 on the page.
5. **Values without a token.** The panel's 240ms, the page's 35% opacity behind it, and the row title's line height of 1.45. Code may not use raw values. Suggested: a new `ed/motion/slow` (240) and `ed/opacity/behind` (35), and `ed/leading/code` (1.5) or `ui` (1.4) for the row title.
6. **Targets below 1024px.** Row icons, New entry, Search and the top bar are 44px. Text boxes (36px), Advanced, Unpublish and Delete in Properties (32px) and window buttons (34px) are drawn smaller. As in Design 8, the build follows the 44px rule.
7. **Publish with an invalid address.** "Publish waits until the address is valid", but the button is drawn as usual. Suggested: it stays clickable, and pressing it moves the cursor to the address box and publishes nothing. *Settled as suggested (DEC-35).*
8. **"Give it a title first."** (13) isn't drawn. Suggested: the same place and style as the address error, under the title in the publish window.
9. **Undo after Unpublish or Delete.** Undo lasts 8 seconds, but the entry leaves the site "right away". Suggested: the publish starts when the 8 seconds are over, so Undo never needs a second publish. *Settled as suggested (DEC-35).*
10. **When an Unpublish or Delete fails its checks,** the post is still live. No screen says so; to settle in Design 10. *DEC-35: the entries page says so and offers Try again and Put it back. Needs drawing in Design 10.*
11. **Entries that show part of the post** (`tx:` embeds, DEC-31). The warning only covers links. It needs a sentence for embeds, which lose their content too. *Settled (DEC-35): "“…” shows part of it, and readers will see a notice in its place."*

## Spec edits needed before building

*Applied 2026-12-25 as DEC-35.*

`11.md` lists these under "Spec changes these decisions need" and "For Claude Code to decide". They change R4, R6, D9, D13, DEC-15, DEC-31, DEC-34, 01, 02 and 03 Designs 2, 10 and 11, so they need a new DEC and the user's OK.

- drafts without an address, and moving a draft's pictures at its first publish
- publishing, unpublishing or deleting one entry on its own
- keeping deleted entries on this computer for 30 days
- forwarding old addresses, and links that follow the post
- remembering the address of an unpublished post
- where the collection of labels is kept

## PROPOSAL items present / absent

03 lists none for Design 11.
