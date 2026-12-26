# Design 14: Preview and diagnostics, checkpoint report (2026-12-25)

Source: https://www.figma.com/design/nhz8lp4KCGGFjJkJUMMDBu/Camilla-Editor?node-id=99-6275 (page `14 Preview and diagnostics`, 47 screen frames plus the components and notes sheets)
Verdict: usable with gaps. The preview, the problems panel and the checks are drawn as decided. Before building: three CONFLICTs (questions 1 to 3), four more decisions (questions 5 and 7 to 9), and the fixes listed under "To fix in Figma".

Second check on the same day, after the updated decisions. Judged against 03 §14 and [`design-decisions/14.md`](../design-decisions/14.md); rows are given in brackets. Where the decisions differ from 03, they win, and 03 is listed under "Spec changes the decisions need". Build from this page only, not from `14 Prototype (click-through)`; the variables under `prototype/` are not tokens.

Read through the Figma connector, read-only: all frames, components, variables, text styles, component notes and sheet text. The measurements below were computed from the file. The first check looked at pictures of 22 frames; this one at 12, for the open points.

| Requested (03, decisions) | Found | Notes |
|---|---|---|
| Preview in place of the editor, "Back to editing" | yes | 1920, 1280, 768 in both modes |
| Size switcher with widths; Laptop in a narrower window (1, 2, 3a) | yes | 390, 768, 1280; shrunk to fit, with the percentage |
| Device frame (3, 3b) | yes | the three devices |
| Contents in Preview (7a) | **no** | fix 3 |
| Automatic size check; dot on the device (D to D6) | yes | the dot is red for a size problem, as decided |
| Preview loading (10) | yes | "Loading…", then "Still working on it." (fix 4) |
| Stale preview | replaced (11) | "This page can't be shown", with "Go to line 33" |
| Render error: module failed or over its time budget (10, 12) | yes | not loaded within 2 minutes; one part over its limit |
| Diagnostics list: errors, warnings, info | replaced (C) | "Fix before publishing" and "Worth a look"; no info group |
| Jump to source; where the list is opened from (14, 16) | yes | a panel from the right, opened from the count in the top bar |
| Inline marks (17) | yes | wavy lines, dashed outlines, highlight and hover card |
| Empty: "No problems" (19) | yes | "No problems found." and "No problems left." |
| Validation errors from annotation rules, broken references | partly | a missing reference; no example of a broken note or marker |
| Server unreachable, with picture placeholders (13) | yes | with "Retry" and "Still no connection" |
| Publishing with problems (20), "Keep as is" (D5) | yes | questions 1 and 2, fix 1 |
| Problem label on the entries page (21) | yes | 1280 in both modes |
| "Check for problems" (18a) | yes | in "…" and in the Shortcuts window |
| Room after the last line | yes | `ed/space/end` in all four variants of Post with problems |
| Component: reload; open preview in a new tab | replaced (8, 9) | left out |
| List item states: hover, focus, selected | partly | "current" is drawn (fix 9) |
| Responsive: laptop, tablet landscape and portrait | partly | some 768 targets are drawn under 44px (fix 6) |
| Accessibility: severity by icon and text; live region | partly | yes in the panel; by colour only in the count and the entries label (fix 10) |
| Tokens: `--ed-severity-*`, `--ed-preview-frame-*` | replaced | `ed/color/danger`, `ed/color/warning` and `ed/color/device` |
| Every colour has Light and Dark; no raw colour values | yes | 1,248 of 6,436 solid paints are unbound, all inside the sample picture |
| Interactions | yes | notes sheet and component notes; 252 prototype links, none broken |

Drawn here beyond the request: "Report this problem", and the page of another entry in Preview (7).

## Contrast

All text is 4.5:1 or better, except the two pairs in fix 7. The widths beside the grey size icons are 3.08:1 while the sizes can't be used, which WCAG allows for inactive controls.

## Token map

| Figma variable | CSS custom property | Modes |
|---|---|---|
| `ed/color/device` | should be `--ed-color-device`; Figma says `--dev` (fix 12) | `#CDC6BB` / `#4F4942` |

Everything else uses variables of Designs 1, 8 and 11. `ed/motion/slow` (240 ms) is the time the panel and the device take; the notes here give only the number.

## CONFLICTs and open decisions (for the user)

1. **CONFLICT: "Ready to publish" leaves out the public notice.** It has an active Publish button, but not the notice, and for a draft no address or labels. 02 J5.4, 04 M12(c) and DEC-35 require the notice in every publish window. `publish-draft-worth-a-look` shows only its first sentence; Design 11 now has both.
   - (a, recommended) There is no separate "Ready to publish" window. Once nothing has to be fixed, the ordinary publish window shows, with "Worth a look" and "Kept as is" in it.
   - (b) Add the notice, and for a draft the address and labels, to "Ready to publish".
2. **CONFLICT: "Keep as is" changes who may waive a check (D5).** P5(c) and 02 §4.4 let a module's manifest waive checks, with a stated reason. "Keep as is" lets an entry do it, with a reason filled in automatically, and replaces "Push anyway" (DEC-15, 01 §7.6). Without a change to P5, the checks on GitHub stop the page anyway. The exemption and its reason become public with the post.
   - (a, recommended) Accept it, for size problems only, and amend P5. Blank screen and broken resources stay non-waivable (P5(e)).
   - (b) Leave it out: a size problem has to be fixed, or the module has to allow it.
3. **CONFLICT inside the decisions: which checks run in Preview.** Row 22 names two: wider than the page (4) and wide formulas (13). The section "how the size check gets its page" leaves only 1, 2, 11 and the lints to publishing, so 3 to 10 would run in Preview too.
   - (a, recommended) Row 22, plus missing pictures (12), which D5a already lists as "Fix before publishing". The other checks mostly concern the theme.
   - (b) Everything that can run in the browser.
4. **Settled: the account panel** is drawn in Design 11.
5. **A warning can't be put aside.** A picture that is meant to have no description, or to be larger than 1 MB, keeps its warning, so the entries page shows "1 problem" on that post for good. That is close to what row 18 wants to avoid. Recommended: "Keep as is" on "Worth a look" too. Otherwise, let the entries page count only what must be fixed.
6. **Settled: the dot on a device icon** is red or ochre, like the panel. "Clear results" (18b) is drawn; it is still marked "to confirm" in `14.md`.
7. **Sizes and times without a variable.** See [report 08](08-editor-shell.md), question 9. From this design: small gaps and paddings, corners of 6px, the 300 ms fade of the checking bar and the 1.6 s pulse while loading.
8. **The wait before the publish window** (found later on 2026-12-25). The checks take about 5 to 7 s per post, and no frame shows that time in the editor. 02 J5 runs them before the window. Recommended: the window opens at once, and Publish waits for the check. The paused state (DEC-19) needs drawing too.
9. **Photos with location data** (W-MEDIA-METADATA, DEC-14 D10; found later on 2026-12-25). Row 22 covers everything the build reports about the writing but doesn't name it. Recommended: under "Worth a look", with a way to remove the details.

## To fix in Figma

Fixes 1 to 11 are from the first check; 5 is done and the rest are unchanged.

1. **Publish windows are taller than the screen at 1280x800.** `publish-draft-worth-a-look` ends at 842px, so its buttons are cut off, and `publish-fix-first` ends at 809px. Needed: the list scrolls, and the title, the notice and the buttons stay in view.
2. **The Markdown message overlaps the text** in `editor-markdown-error`, `editor-back-to-preview` and `editor-markdown-healed`. It needs its own strip under the pane, as in Design 8. The message names line 33, while line 15 is the marked one.
3. **The side contents are missing in Preview.** Row 7a shows the quiet lines at Laptop; no Preview frame has them.
4. **"Still working on it." after 6 or 10 seconds.** Row 10 says 10 seconds (6 in the prototype). The notes sheet and the component "Page message" say 6.
5. **Done:** "Check for problems" is in the Shortcuts window.
6. **Targets below 1024px:** the small buttons, "Copy details" and "Clear results" are 28px high, and the window's buttons 34px. The component note says 44px, and the build follows it.
7. **Contrast 4.14:1, under 4.5:1:** the grey "No problems" on light rust (panel open), and the caption of the chosen quoted passage.
8. **Type:** `ed/ui-control-medium`, `ed/panel-title` and `ed/message-title` aren't bound to variables, and no variable exists for their sizes 15 and 20. The group headings (Inter Medium 12) and the snippets (Charis SIL 15) have no text style.
9. **Hover, focus and pressed** aren't drawn for the problem row, the count, the size buttons and the small buttons. A note that they follow Design 8 is enough.
10. **Severity by colour only** in the count and the entries label. Their accessible names should say it, such as "3 problems, 1 to fix before publishing".
11. **Small things:** the menu shows "Ctrl ;" next to "⌘K", so the two mix Windows and Mac.
12. **New: the web name of `ed/color/device`** is `var(--dev)`; it should be `var(--ed-color-device)`. It also holds plain colours; every other colour points to a base colour.
13. **New: the count behind the publish windows.** `publish-ready-kept-as-is` and `publish-draft-worth-a-look` show "6 problems" in red, but nothing is left to fix: by row C it is "5 problems" in ochre. `publish-fix-first` lists seven and the bar says six. The build counts from the results.

## Spec changes the decisions need

Not applied yet. Most are listed in `14.md`; this table adds the places.

| Where | Change | Waits for |
|---|---|---|
| 03 Design 14 | rewrite: no stale state, info group, reload or new tab; add the panel, "Check for problems", the size check, the hover card, the page messages, "Back to preview"; tokens as drawn | |
| 03 Designs 8, 11 and 12 | the count and "Back to preview" in the top bar; the problem label on a row; marks only after a check | |
| 03 Design 10; 02 J5.1, J5.3, J5.4 and §2.6; 01 §7.6; DEC-15 | the publish window lists both groups; "Keep as is" replaces "Push anyway" and its confirmation step | questions 1, 2 |
| REQUIREMENTS P5(c); 02 §4.4; 01 §3.2 step 8 | an entry can exempt an element from a size check, with a reason; where it is stored and how it ends | question 2 |
| 01 §7.6 | checks also run when Preview opens, on the preview's own HTML | question 3 |
| DEC-32, 01 §7.4 | a link to another page of the site shows that page in Preview; it no longer opens it in the editor | |
| annotation-syntax §2 | new codes E-SYNTAX and W-IMG-ALT | |
| 01 §4.1 | `info` stays in the type; the editor doesn't list it. W-NONCANON isn't listed either | |
| ARCHITECTURE_NOTES | one new DEC for Designs 8, 11 and 14 | questions 1 to 3 |

## Corrections for `design-decisions/14.md`

- Rows D3, D5b, D5d and D5e still describe a card, "Go there" and "Edit this". Rows 14 to 17 replaced them with the panel; only row B says so. D3 still says ochre for the dot; the correction is at the end of the file.
- Row 20 gives each line an "Edit" button. The windows are drawn without one: the whole line goes to the spot, as in row 16.
- "Problem codes": W-LINK-MISSING is in annotation-syntax §7.9, not in 01.
- W-MEDIA-METADATA (location and camera data in photos, DEC-30) isn't in row 22. See question 9.

## For the build

- **"Report this problem"** fills in a public GitHub page through its address. Only fixed fields may go in: version, browser, error code, module id and version. No free error text, since it can quote the writing (04 M12).
- **The time in "took more than 10 seconds"** is the module's `deadline-ms`: 2 seconds by default (01 §4.3).
- **⌘ ;** may already be a spelling command in some Mac browsers. Test it in Safari, Chrome and Firefox.
- **W-IMG-ALT** must skip `cite:`, `tx:` and `ex:` images, whose description is empty by design. The approved `.case` files have no picture without a description, so they stay as they are.

## PROPOSAL items present / absent

03 marks none for this design. The rows marked "Proposed" in `14.md` are drawn: E (icon only below 1024px), D5 to D5e, 7 (Publish hidden while another entry shows), 18b ("Clear results") and 21 (clicking the label opens the panel).
