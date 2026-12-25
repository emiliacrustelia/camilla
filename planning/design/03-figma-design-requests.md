# Figma design requests

Numbered so you can reply "Design 7 is attached". Ordered by priority for iteration 1 (**I1**). **I1, second wave** can follow the first batch. **ITERATION 2** marks composite modules (DEC-14 D4) and external excerpts (DEC-15). **LATER** can wait beyond that. Structure and behaviour only: every look is yours (G6).

Revised 2026-12-11 in the resolution pass (DEC-14): Designs 9, 10, 11, 12, 13, 14, 15, 16, 18, 19, 21, 22 and 25 changed, Designs 23–24 (and, by DEC-15, 25) moved to the Iteration 2 section, and Design 27 (permission requests) is new.

## Conventions used in every request

- **V7** = the seven viewports of P6 (CSS px @ DPR): laptop 1920x1080@1, tablet portrait 768x1024@2, tablet landscape 1280x800@2, phone 360x640@3, 390x844@3, 430x932@3, 414x896@3. Only the *editor* designs say "V7 optional"; the editor needs laptop, tablet landscape and tablet portrait at minimum.
- **Standard states** = default, hover, focus (visible ring), active/pressed, disabled. Listed only when relevant; extra states are named per request.
- **Tokens**: published site uses `--site-*`, editor and module editors use `--ed-*` (module editor contract). Semantic tokens only; primitives stay inside Figma. Each request lists the tokens it adds beyond Design 1.
- **Entry states** (used in Designs 8, 10, 11): *unsaved* (typing not yet autosaved), *changed since live*, *in review* (part of an open save), *draft* (never leaves this computer). The word "unpublished" is not used.
- **Check names**: criteria are shown with number and name, e.g. "4 · horizontal overflow" (02 §4.3).
- **Light and dark** (*confirmed 2026-12-24, amended by DEC-34*): every colour is a variable with a Light and a Dark value. Each design draws its main screen in dark at every required size; other states are drawn in dark only where they differ by more than colour.
- **Choosing the mode** (*DEC-34; switch as drawn in Design 8*): the published site and the editor follow the system setting until the reader or writer uses the switch. The switch is on/off, named "Dark mode", and shows the mode in use. A choice that differs from the system setting is remembered on that device; setting the switch back to the system's current mode clears it, so the page follows the system again. `[data-theme="light"]` or `[data-theme="dark"]` on the root holds a remembered choice and overrides the system setting.

---

## 1. Design tokens and base type scale (I1)
- **Purpose**: the single source for CSS custom properties on both sites.
- **Traces to**: G6, DEC-7 (KaTeX must match), module-editor-ui section 3.
- **Frames**: colour ramp and semantic roles; type scale specimen (display, h1-h4, body, small, caption, code, math); spacing, radius, elevation, motion, z-index, breakpoints; one specimen page of long prose with headings, lists, blockquote, links.
- **Components**: none (specimens only).
- **States**: link default/visited/hover/focus/active; text selection colour.
- **Interactions**: none; show reduced-motion variant of durations.
- **Responsive**: type scale per breakpoint (fluid or stepped); show body line length at all V7.
- **Accessibility** (*amended by DEC-33, 2026-12-24*): contrast table for every text/background pair (WCAG 1.4.3). Dimmed text in annotation focus mode is a deliberate exception: at least 3:1, and at least 4.5:1 under `prefers-contrast: more` (see DEC-33). Focus ring at least 3:1 against adjacent colours (1.4.11); 1px ring with 2px gap and soft glow (meets AA, not AAA 2.4.13). Minimum target 24px (2.5.8). Links always underlined (1.4.1).
- **Tokens** (*extended 2026-12-24 with the tokens added while Design 1 was built*): `--site-color-{bg,surface,surface-raised,text,text-muted,text-dimmed,text-dimmed-more,link,link-visited,link-underline,link-dimmed,link-dimmed-more,accent,border,border-strong,focus-ring,focus-glow,selection,danger,warning,success,info,shadow}`, `--site-font-{body,heading,mono}`, `--site-text-{xs..3xl}`, `--site-leading-{body,heading,h2,h3,ui,small}`, `--site-space-{1..10}`, `--site-radius-{1..3}`, `--site-shadow-{1..3}`, `--site-motion-{fast,base}`, `--site-measure` (line length), `--site-bp-{sm,md,lg}`, `--site-z-{base,raised,sticky,popover,overlay,toast}`. Mirror set as `--ed-*` for editor (see Design 15), plus `--ed-font-ui`, `--ed-text-prose` and `--ed-leading-{ui,prose,heading,code}`.

## 2. Blog entry reader: layout, title, subtitle, body, notes list (I1)
- **Purpose**: the main published view.
- **Traces to**: B1, AN7, AN9, A5, A7 (header fields shown).
- **Frames**: entry with side margin (laptop, tablet landscape); entry with notes list after the body (tablets portrait, phones); entry with no annotations; entry with 1 and with 12 notes; very long note; header with tags and series/part line; *(DEC-34)* entry with the contents list under the title; side contents at rest and open, with notes in the right margin; an entry with fewer than two sections (no side contents); the light/dark switch, off and on; *(DEC-35)* an entry that took over an old address, with the moved-post strip (drawn in Design 11 at 1280x800 and 390x844); the page left at an old address.
- **Components**: page header (title, subtitle, date, tags, and the `header` slot where contributions such as the feed link appear; see Design 22); article body (paragraph, h2-h4, lists, blockquote, link, table, divider); margin notes column / notes list; note (number, text, toggle, back-link); site footer (with the `footer` slot); *(DEC-34)* contents list, under the title, only when the writer added it; side contents at the left edge, on every entry with two or more sections; light/dark switch (on/off, see the conventions), which every published page carries, so Designs 16 and 21 reuse it; *(DEC-35)* moved-post strip, above the header, which scrolls away with the page: “Year End Pictures” from December 2025 moved to /2025-year-end-pictures, where only the address is a link; forward page, with the same sentence for browsers that don't forward and no light/dark switch.
- **States**: note default, hover (no behaviour, AN10), focus, active (focused note), pressed toggle; back-link states.
- **Interactions**: highlight how the notes column sits level with its text and what happens when notes would overlap vertically (stack, push down, or scroll; you decide, show it). *(DEC-34)* Side contents: lines at rest; pointing at it or reaching it with the keyboard shows the section titles; choosing one scrolls to the section; the current section is marked. Show what a tap does on touch screens of 1024px and wider, where nothing can point.
- **Responsive**: V7; mark the breakpoint where the margin collapses to a list below the body. *(DEC-34)* The side contents shows at 1024px and wider.
- **Accessibility**: DOM order is body then notes (single-column order must work); heading hierarchy; tab order is numbers in text order, then notes. *(DEC-34)* Both contents are `nav` landmarks with their own names ("Contents", "Sections"), made of plain links. Only marking the current section needs a script. With `prefers-contrast: more` the side contents rests at full strength.
- **Tokens**: `--site-note-width`, `--site-note-gap`, `--site-note-color-*`, `--site-note-active-*` (marks note without dimming others, AN18), `--site-color-notice-{bg,text}` for the moved-post strip (*DEC-35*).

## 3. Annotation number markers and focus/dim mode (I1)
- **Purpose**: the most intricate reader interaction.
- **Traces to**: AN10, AN11, AN12, AN14, AN17, AN18; spec section 3.6.
- **Frames**: marker specimen; paragraph with one annotation; paragraph with **nested** spans; **crossing** spans; two spans sharing the same start; span over paragraph + picture + display formula; focus on A with overlap (shared part bright, B-only part dim); focus with title and subtitle dimmed; notes list staying undimmed; numbers out of order (e.g. 2 before 1).
- **Components**: annotation number marker (superscript link, at the span end); bright/lit text segment; dimmed segment; lit block decoration (picture or formula frame); dimmed numbers of other annotations; active note.
- **States**: marker default, hover, focused (keyboard), active-focus (its annotation is the current one), pressed; dimmed marker; lit marker; marker inside lit text; marker in a heading; marker in dark mode.
- **Interactions to prototype**: click number -> text lights, rest dims, note scrolls into view and gets focus; click note -> same; click elsewhere or Esc -> clears; click another number while one is focused; back-link returns; transition timing and `prefers-reduced-motion` variant. Hover must do nothing.
- **Responsive**: V7; pay attention to 360 width (marker target size inside tight text).
- **Accessibility**: marker target >= 24px without enlarging line height; dimmed text keeps at least 3:1 (deliberate exception to 1.4.3; at least 4.5:1 under `prefers-contrast: more`, see Design 1 and DEC-33); focus indicator visible on both bright and dim backgrounds; no reliance on colour alone for "lit" (suggest e.g. underline or bar) is **PROPOSAL**.
- **Tokens**: dimmed text uses Design 1's `text-dimmed` and `link-dimmed` colours; pictures and blocks use `--site-ann-dim-opacity` (about 0.5–0.6) and `--site-ann-dim-saturation` (about 0.4); `--site-ann-lit-*`, `--site-ann-marker-{size,color,bg,hover-bg,focus-ring,active-bg}`, `--site-ann-transition`.

## 4. Narrow-screen notes behaviour (I1)
- **Purpose**: AN19 on phones and portrait tablets.
- **Traces to**: AN19; spec section 3.7.
- **Frames**: tap sequence on 390x844 as 4 frames: tap number; page scrolled to note (note focused); tap back-link; returned to lit text. Same at 360x640 with a long note.
- **Components**: notes list block (heading or label, optional collapse), note, back-link, optional sticky "back to text" affordance (**PROPOSAL**).
- **States**: note focused, note not focused, scroll-snapping target highlight.
- **Interactions**: prototype scroll-to-note and back; show reduced-motion version (jump).
- **Responsive**: all four phones plus tablet portrait.
- **Accessibility**: focus lands on the note toggle; back-link target >= 24px; no layout detection, so the same markup must look right at every width.
- **Tokens**: `--site-note-scroll-margin`.

## 5. Display and inline math, pictures and code (I1)
- **Purpose**: block types that annotations treat as indivisible (AN8, AN16).
- **Traces to**: DEC-7, AN8, AN13, AN16, B2.
- **Frames**: inline formula in text; display formula (short, very wide with scroll); picture with caption; code span; code block (short, long line scroll, long); each lit and dimmed; each inside an annotated span; KaTeX not yet loaded; KaTeX failed (raw LaTeX shown).
- **Components**: inline math, display math block, figure with caption and alt-text indicator, inline code, code block (optional language label, copy button is **PROPOSAL**), horizontal scroll container with edge fade.
- **States**: default; lit; dimmed; focus for scrollable regions; loading (LaTeX source visible); error.
- **Interactions**: focusing an annotation that covers a picture or formula: how the block decoration shows (frame, bar).
- **Responsive**: V7; wide formulas and code at 360.
- **Accessibility**: scrollable regions keyboard focusable with visible ring; alt text; code contrast.
- **Tokens**: `--site-math-color`, `--site-code-{bg,fg,border,font-size}`, `--site-figure-caption-*`, `--site-scroll-fade`.

## 6. Citations: APA pop-up, Chicago b-markers, pop-up, end list, bibliography (I1)
- **Purpose**: reader-side reference experience.
- **Traces to**: B1, B4, B5, B6.
- **Frames**: (a) APA mode: "(Smith, 2020)" in text, pop-up with full reference; (b) Chicago mode: "[b3]" marker, pop-up, end list labelled **"Citations"** (b1, b2, ...), distinct from the annotations' "Notes" and from AN numbers; (c) bibliography section (both styles; hanging indent for APA); (d) pop-up near right edge and near bottom; (e) touch tap and tap-away.
- **Components**: in-text citation link; b-marker; floating pop-up (card with arrow, reference text, optional URL/DOI link); "Citations" end list; bibliography list; back-link from a citation endnote.
- **States**: citation default, hover, focus, active/open; pop-up open, closing; endnote targeted by hash; marker lit/dimmed under annotation focus.
- **Interactions**: hover (desktop), tap (touch), focus (keyboard) open; Esc or tap elsewhere closes; pop-up must not trap focus.
- **Responsive**: V7; pop-up width clamp at 360; flip placement.
- **Accessibility**: pop-up is a description, not a modal; reachable by keyboard; links inside pop-up focusable; no hover-only.
- **Tokens**: `--site-cite-*`, `--site-popup-{bg,fg,border,shadow,radius,max-width,arrow}`, `--site-bnote-marker-*`.

## 7. Noscript notice (I1)
- **Purpose**: AN20.
- **Traces to**: AN20, M7.
- **Frames**: notice replacing the article, page chrome (header, footer) intact; narrow variant.
- **Components**: notice panel (heading, one-line message, optional site link).
- **States**: single static state.
- **Interactions**: none (shows only without JS).
- **Responsive**: V7.
- **Accessibility**: plain static HTML, readable without CSS from the site; contrast.
- **Tokens**: `--site-notice-{bg,fg,border}` (reuse info role).

## 8. Editor app shell and navigation (I1)
- **Purpose**: host UI around every module editor.
- **Traces to**: E1, E5, G6, DEC-5, DEC-34.
- **Frames** (*replaced by DEC-34*): writing (light and dark); empty entry; Markdown pane open; Markdown that can't be read; a note in focus, beside the text and in the panel below it, with and without the Markdown pane; selection menu, and its "…"; insert row; contents list under the title; side contents open; top bar faded while typing; "…" menu; account menu; light/dark switch, off and on; shortcuts (*DEC-35:* with a switch that turns off the shortcuts made of one key, `/` and `?` (WCAG 2.1.4), and a line for search); preview; checking, published, publish failed; undo toast; connection lost; loading; signed out; persistent notice "Setup permissions still granted" (links to Design 27).
- **Components** (*replaced by DEC-34*): top bar (site name, which links to the entries page of Design 11; Markdown switch; save status; light/dark switch; "…" menu; account menu), side contents, banner, toast, dialog, tooltip. The "…" menu holds Publish, Preview, Properties, Shortcuts and the word count. *DEC-35:* Publish and the dot on "…" are about the open entry: "Publish" on a draft, "Publish changes" on a changed post, "Nothing to publish" otherwise. There is no navigator panel, tab strip, command menu, side panel, splitter, status bar or Save button.
- **Parts that depend on the module** (*DEC-34*): the Markdown switch, side contents, notes and word count belong to the blog editor (Designs 12 and 13). The shell shows them only for an entry whose module editor offers them; other modules get the same bar without them.
- **States** (*replaced by DEC-34*): Saving…, Saved, Not saved, Checking…, Live; changes waiting to be published (a dot on "…", also in its accessible name); bar faded; connection lost; loading; signed out; toast success/error.
- **Interactions** (*replaced by DEC-34*): the site name opens the entries page; ⌘K (Ctrl K) opens the "…" menu, also with text selected, and Esc returns to the cursor or selection; the Markdown switch opens the pane; the bar's contents and the side contents fade while typing and return on mouse movement, a tap, Esc, keyboard focus or a problem; Preview replaces the editor (Design 14); `?` outside a text field opens the shortcuts. The Markdown switch and the light/dark choice are remembered.
- **Responsive** (*amended by DEC-34*): V7 optional; laptop, 1280, 768 required. The Markdown pane takes 40% of the width from 1400px and half below that; below 1024px it replaces the visual editor. Notes sit beside the text when the visual editor is 850px wide or more; otherwise they get their own panel below it.
- **Accessibility** (*amended by DEC-34*): landmarks, skip link, focus order; both switches are `role=switch`; targets are 44px below 1024px.
- **Tokens** (*amended by DEC-34*): `--ed-color-*` (bg, surface, surface-raised, surface-inverse, surface-inverse-hover, on-inverse, on-inverse-active, on-accent, scrim, text, text-muted, text-dimmed, text-dimmed-more, link-dimmed, link-dimmed-more, border, accent, danger, warning, success), `--ed-color-md-*` for the Markdown pane (bg, line, line-number, fence, properties, marker, link-address, link, image, heading, emphasis, code, formula), `--ed-space-*` with `--ed-space-line`, `--ed-size-*`, `--ed-width-*`, `--ed-opacity-{rest,faded}`, `--ed-radius-*`, `--ed-font-*`, `--ed-text-{control,title}`, `--ed-leading-{heading,h2,h3,code,source}`, `--ed-z-*`, `--ed-bp-*`. `md-bg` is the Markdown pane's background and `md-line` the band on its current line; the source is coloured by role, with one font, size, weight and upright style. The bar and the notes use `bg`. `--ed-panel-width-*` is dropped.

## 9. Onboarding walkthrough (I1)
- **Purpose**: first run, from nothing to a working repo and live site.
- **Traces to**: R1, R2, R5, DEC-2, DEC-3, DEC-11, DEC-14 D14.
- **Frames** (stepper, one frame per step plus error variant; order follows 02 J1): 1 welcome and what will happen; 2 GitHub App registration via manifest flow (explain, permission list with **"needed for setup only, you'll remove it at the end"** markers, "Register app on GitHub" button, waiting on redirect, success, failure/retry); 3 sign-in (R1) with loopback redirect waiting, success, denied; 4 connection check (R2); 5 choose existing repo (searchable list) or create new (name, visibility; private-repo warning; "Create on GitHub" opens a prefilled `github.com/new` page, then waiting for the new repo, DEC-18); 6 install app on the selected repo only; 7 repo setup progress (writes the workflow files and their lockfile, configures merges, Actions, security, the Pages source and the protection rule), each sub-step with status; **setup writes no pages**; 8 first Save: the starter page is built, checked and goes live (link to the live site, a short look at the progress steps from Design 10); 9 custom domain (optional: domain input, DNS records to copy, verification status, skip); 10 remove setup permissions (what to untick on GitHub, "Open GitHub", waiting, verified; skip shows a warning; see Design 27); 11 done.
- **Components**: stepper, step card, status row (pending, running, done, failed), copyable value (DNS record), repo picker, permission list with setup-only badge, external-link button with "opens GitHub" hint, inline error with retry, progress list.
- **States**: each step: not started, in progress, waiting for user on GitHub, success, error (with cause and next action), skipped.
- **Interactions**: back/next; resume after closing the tab; retry a failed sub-step; cancel.
- **Responsive**: laptop, tablet; phone optional.
- **Accessibility**: live region announcing step status; errors tied to fields; no timeouts hiding information.
- **Tokens**: `--ed-step-*`, status colours via danger/warning/success roles.

## 10. Publish flow, failed checks, Discard and recover (I1)
- **Purpose**: P3, DEC-13 and DEC-14 D10–D13: from choosing Publish to a live page, or to a clear failure. *DEC-34: the interface says "Publish" where the other documents say "Save" (P2). "Saved" in the interface means autosaved on this computer.*
- **Traces to**: P3, P5, P6, P7, R7, DEC-11, DEC-12, DEC-13, DEC-14 D9–D13, D15.
- **Frames**:
  - **Publish** in the "…" menu (Design 8): its states, including "Nothing to publish".
  - **Publish window** (*DEC-35: drawn in Design 11; this design adds the parts below to it*): warnings: **photo location/camera data** (per image: what was found, e.g. GPS position or camera serial, with **Strip** and **Keep**, plus "Strip all"; *DEC-19, spike S12:* **author credit** such as Artist or Copyright listed on its own row with an unticked box, kept unless ticked), large files; (no excerpt results in iteration 1, DEC-15); and the **public notice**: "This version goes to your public GitHub repository right away, before the checks finish. If the checks fail, it stays visible in the pull request, even after Discard." (private-repo variant without "public"). No commit-message field: the message is generated.
  - **Local pre-flight**: progress "checking N pages at 7 widths in this browser"; *DEC-19, spike S08:* a **paused** state while the editor's tab is in the background ("Checks paused: keep this tab in front to finish"), resuming when the tab returns; **local results panel** (findings by page × width × criterion, advisory items marked, "only checked in this browser" note) with **Keep editing** (default) and **Push anyway**, which opens a **confirmation step** ("Push anyway?" with what was found, then Confirm / Cancel; DEC-15); all-clear variant that continues automatically.
  - **Progress sheet**: build, local checks, commit, push, pull request, checks **per engine with shard progress** (e.g. "WebKit 3 of 8"), merging, deploying, live.
  - **Success**: link to the live page, time.
  - **"Didn't pass responsive checks" panel**: grid of **page × engine × viewport × criterion**, filterable by page and engine; each failure card with its **screenshot** (from the Actions run) and a "no screenshot available" variant (text only, after 14 days or if the download fails); waivable vs non-waivable marking; link to the Actions run; notice that the live site is untouched; actions **Keep editing** / **Discard**.
  - **Discard confirmation**: "N entries return to their live versions; M new entries go back to your drafts. You can restore this version for 30 days. The version you pushed stays visible in the closed pull request on GitHub."
  - **Recently deleted** list (*DEC-35: it was "Recently discarded"; opened from "…" on the entries page*): deleted entries, which come back as drafts, and discarded publishes (date, entries, days left), with preview and **Restore**; restore conflict (entry changed since: mine / theirs / merge); restored toast.
  - **Couldn't complete** (checks never started, timed out, deploy or live step didn't finish) with reason, run link and **Run again**.
  - *(DEC-35)* **Unpublish or Delete that didn't finish**, because of a finding, a failed check or a timeout: the post is still on the site, with **Try again** and **Put it back**.
  - Publishing again after a fix; network failure while publishing.
- **Components**: Publish menu item with its states, publish dialog sections, metadata warning row with Strip/Keep, public notice block, progress stepper with sub-rows, result grid with page and engine filters, failure card with screenshot or text fallback, local results panel, confirm dialog, recently deleted list, toast.
- **States**: idle; unsaved; changed since live; building; local checks; local findings; pushing; checks running; passed; live; failed; couldn't complete; discarded; restored; error.
- **Interactions**: prototype the happy path; local findings -> keep editing; local findings -> push anyway -> confirm; CI failure -> keep editing -> publish again -> pass; CI failure -> discard -> restore. Cancelling once pushed is not offered (say so in a note).
- **Responsive**: laptop and tablet.
- **Accessibility**: progress announced via live region; results not colour-only (icon and text); table semantics for the grid; screenshots have text alternatives (page, viewport, criterion).
- **Tokens**: `--ed-check-{pass,fail,pending,waived,advisory}-*`, `--ed-notice-public-*`.

## 11. Entries page, publishing and Properties (I1)
- **Purpose**: find and start entries, choose their address and labels when publishing, and edit what is known about an entry. *DEC-34: a page of its own, opened from the site name in the top bar. Rewritten by DEC-35 after the user's decisions (`planning/figma/design-decisions/11.md`).*
- **Traces to**: R3, R4, R6, A2, A7, M3, DEC-14 D9 and D13, DEC-34, DEC-35.
- **Frames**:
  - **Entries page**: Drafts, then Posts, newest first in each, then Pages with the home page ("The first page visitors see"). A row has the title, date and labels, and names only exceptions: "Changed since live", "Checking…", "Leaving your site…". New site; loading.
  - **Search**: closed, open, suggestions, one label, combined query, no results.
  - **Unpublish** and **Delete**: the row's icons on hover, keyboard focus and touch; the confirmations for a post, a draft, and a post that other entries link to; after Unpublish, with Undo.
  - **Publish window**: a draft (address and "Labels readers will see"), address suggestions, invalid address, an address that forwards to a moved post, an address whose post is still moving, an address that a draft remembers, publishing again with the address filled in and when it was taken; a changed post; every changed post. Each shows the public notice of Design 10 in full.
  - **Properties**: a draft, a post, label suggestions, date error, address error, address changed, Advanced open.
  - **On the published site** (Design 2): the moved-post strip and the page left at an old address.
  - **Still to draw**: the way to references and site settings (Design 18), modules (Design 19) and permissions (Design 27); how "New entry" offers a choice once a second content type is installed; the message for a missing title, "Give it a title first."
- **Components**: label, search button and field, checkbox, field, suggestion list, row action, disclosure, New entry, text button, entry row, label box, date field, text area, detail row, panel header, entries top bar, publish window, moved-post strip.
- **States**: default, hover, focus; read-only and error for fields; pressed for labels.
- **Interactions**:
  - **New entry** opens a blank draft with the cursor in the title. Nothing asks for an address.
  - **Search** opens with `/` or the button and filters on every keystroke. Terms combine with AND: `label:` or `labels:`, `title:` or `title:includes(x)`, `is:draft`, `is:live`, `is:changed`; `*` for any letters, `?` for one, `-` to exclude, quotes for spaces. Plain words search title, labels and text. Unfinished terms are ignored. A label clicked anywhere adds itself to the search, and leaves it when clicked again. Esc or × closes it and shows every entry.
  - **Address in the publish window**: filled in from the title in lower case, without accents and apostrophes, with "-" for other characters. It skips addresses that are in use, that forward, or that a draft remembers, by adding a number. "/" separates folders, and the box suggests those in use. An address that forwards or is remembered gives a note, not an error. "Show readers a link to the old post" is ticked by default and shows only for a post that moved.
  - **Publish with an invalid address or no title** moves the cursor to the problem and publishes nothing.
  - **From the editor** only the open entry is published. "Publish changes" on the entries page lists every changed post, and the home page and site settings when they changed.
  - **Unpublish and Delete** ask first, with the cursor on Cancel, then show Undo for 8 seconds; the publish starts after that. The confirmations name the entries that link to the post, drafts included: up to three by title, otherwise two and "2 more". An entry that shows part of the post is named as well: "“…” shows part of it, and readers will see a notice in its place." The home page has neither action.
  - **Properties** slides in from the left over 75% of the window in 240ms and pushes the page aside; it fills the window below 1024px. It saves as the writer types; Esc or Back returns to the text. Fields: labels, date, address (posts only), description, and Extra details under Advanced. No title, subtitle, `series` or `part`; values the editor finds there stay as they are.
  - **Address of a post**: text with "Change", so typing doesn't move the post. The new address goes live with the next publish, and the old one forwards.
  - **Date**: a day later than today is refused.
- **Responsive**: laptop, tablet landscape and portrait. Below 1024px the row icons always show and targets are 44px.
- **Accessibility**: each group is a heading and a list; the title is the row's button; row icons are named with the title; labels in the search use `aria-pressed`; suggestions are a listbox with arrow keys; the result count is a status; confirmations are `alertdialog`; the page behind Properties is `inert`; motion stops with `prefers-reduced-motion`. The single-key shortcuts can be turned off (Design 8).
- **Tokens**: `--ed-color-chip-{bg,text,bg-on,text-on}`, a text style for the row title, a duration for Properties and an opacity for the page behind it. `--ed-row-*`, `--ed-chip-*`, `--ed-state-*` and `--ed-tree-*` are dropped.

## 12. Blog editor (Tiptap): canvas, menus, Markdown pane, math, pictures, code (I1)
- **Purpose**: the writing surface.
- **Traces to**: DEC-6, B1, B2, AN5, AN8, AN16, DEC-7, R7, DEC-14 D10, DEC-34; spec section 4.7 (RT1–RT4).
- **Frames** (*amended by DEC-34: there is no fixed toolbar*):
  - empty entry; entry with title, subtitle, body;
  - **selection menu**: Bold, Italic, Strikethrough, Bulleted list, Numbered list, Link, Add note, Cite, and "…" with Inline code, Formula, Heading, Quote, Clear formatting. It shows only what applies: no lists, Heading, Quote or Cite in the title and subtitle, and no Strikethrough or Cite in notes;
  - **insert row** on an empty line, from "+" or by typing `/`: Picture, Formula, Code block, Quote, Divider, Transclusion, Contents (until the entry has its list). The excerpt button is iteration 2 (DEC-15) and stays hidden until then;
  - **Markdown pane**: monospace source with line numbers; note markers as numbered tags and citations as name tags; the front matter folded into one "Properties" line; the block being edited marked on both sides; adding a note or a citation from its selection menu, or by typing `[^` or `[@`; a source that can't be read (the line marked, the message under the pane); an entry that can't be read when it opens (the pane alone, with its diagnostics);
  - link box; inline math insert (popover with LaTeX field and live KaTeX preview, error underline); display math edit; picture insert with alt text, **large-file warning** and **location/camera data warning** with Strip/Keep (*DEC-19:* author credit listed separately, kept unless ticked); code block with language; block selection; **atomic-node selection** (formulas, code selected as a unit); how a table looks and is edited.
  - Citation and transclusion insert constructs defined by **annotation spec draft 3 (approved)**.
- **Components**: selection menu, insert row, round button, tooltip with shortcut, Markdown pane, source tag, link box, math popover, picture dialog with warning rows, node view chrome (formula, picture, code), drag handle.
- **States**: menu button standard + on; hidden when it doesn't apply; math valid/error; node selected; Markdown in sync / can't be read.
- **Interactions**: type `$`, edit formula, arrow into and out of a math node; paste; paste a web address over selected words to link them. *(DEC-35)* An address of the writer's own site, pasted or typed in the link box, becomes a link to that entry, which follows it when it moves (spec §7.9); the box then shows the entry's title. **Two-way sync** (*DEC-34*): a visual edit updates the Markdown at once; Markdown updates the visual editor after a pause of about 0.3s. While the Markdown can't be read, the visual editor keeps the last version that could and is read-only, so neither side overwrites the other. The Markdown is not reformatted while it has focus. Both sides scroll together.
- **Responsive**: laptop, tablet.
- **Accessibility**: the selection menu is the toolbar: `role=toolbar` with roving focus, reachable with Alt+F10; the insert row works with arrow keys, Enter and Esc; shortcuts shown in tooltips; errors announced.
- **Tokens**: `--ed-menu-*`, `--ed-editor-{measure,selection,caret}`, `--ed-node-{border,selected}`, `--ed-source-{tag,line}-*`.

## 13. Annotation authoring and notes (I1)
- **Purpose**: create, edit, delete annotations, including crossing spans.
- **Traces to**: AN1-AN5, AN7, AN12-AN17; spec sections 4.5 and 4.7.
- **Frames**: select text -> "Add note" in the selection menu; new note being typed, beside the text and in the panel below it; note editor (rich text); span highlighted in text with number at end; **crossing spans** (two highlight colours/patterns; overlapping region); nested spans; span over picture/formula; **selection that starts or ends inside a formula or code**: show how the span **snaps outward** to cover the whole formula or code (spec 4.5), with a brief hint; edit span ends (drag handles) and re-attach; delete with confirm and undo toast; notes beside the text, level with their phrases; notes in their own panel below the text, up to 40% of the height, ordered by number, long list; editing a note dims the rest of the entry (same logic as the reader, but about 2:1, DEC-34); numbering preview (out of order allowed); an entry that fails validation opens in the **Markdown pane** alone, with its diagnostics (Design 12; this is the only place an orphan note can appear, spec RT4).
- **Components**: notes column, notes panel below the text, note (number, text editor, status, delete), span highlight (single, crossing, nested), span end handles, snap hint, number marker (editor version), validation message, undo toast.
- **States**: note default, hover, focus, selected/active (span highlighted in text), editing, invalid, disabled; marker default/hover/focused/active-focus.
- **Interactions**: click marker <-> note cross-highlight; notes stay closed until a marker is clicked or a note is added, and close with Esc, Enter or a click in the text; Alt+Enter opens the note at the cursor; focusing a note scrolls its phrase into view; arrow-key movement of span ends; drag reordering is not offered (numbering is computed).
- **Responsive**: laptop, tablet; notes sit beside the text where the visual editor is 850px wide or more, and otherwise in their own panel below it (*DEC-34*).
- **Accessibility**: keyboard path to create and resize spans without a mouse; status announcements. Text dimmed while a note is edited is about 2:1, a deliberate exception to WCAG 1.4.3: the writer starts it and clears it with Esc or a click, and it is at least 4.5:1 under `prefers-contrast: more` (*DEC-34*).
- **Tokens**: `--ed-ann-{span-1..4,overlap,handle,marker}` (several distinguishable span treatments).

## 14. Preview and diagnostics (I1)
- **Purpose**: live render and error reporting.
- **Traces to**: E5, DEC-1, DEC-10, DEC-14 D6, P4.
- **Frames**: preview in place of the editor, with "Back to editing" (*DEC-34; it was side by side*); size switcher Phone, Tablet, Laptop, with the width in px behind each and what Laptop does in a narrower window; preview loading; stale preview; render error (module failed, or over its time budget); diagnostics list (errors, warnings, info) with jump-to-source, and where the writer opens it from, since the shell has no side or bottom panel; inline squiggle examples; empty ("No problems"); validation errors from annotation rules and broken references; **server unreachable**: the preview still renders, but pictures not yet cached show as placeholders with a short note.
- **Components**: preview frame, viewport selector, reload, diagnostics list item (severity, code, message, location link), inline marker, badge counts, media placeholder.
- **States**: loading, ready, error, server-unreachable (media placeholders); list item hover/focus/selected.
- **Interactions**: click item returns to the editor at the location; switching size; Esc returns to the editor; open preview in new tab.
- **Responsive**: laptop, tablet.
- **Accessibility**: severity by icon + text; live region for count.
- **Tokens**: `--ed-severity-{error,warning,info}-*`, `--ed-preview-frame-*`.

## 15. Module editor widget kit and shared theming (I1)
- **Purpose**: DEC-4 widgets that every module editor uses.
- **Traces to**: DEC-4, M5, B2, A2, DEC-14 D10.
- **Frames**: form generated from a manifest (all field types); a custom-editor example using only kit widgets; dialogs and toasts.
- **Components**: `ek-text-field` (single, multi-line, with hint and error), `ek-markdown-field` (with annotation and math hooks), `ek-media-picker` (with the large-file and location/camera data warnings and Strip action, as in Design 12), `ek-reference-picker`, `ek-layout-controls`, `ek-form` field wrapper (label, help, error, required), select, checkbox, radio, switch, number, colour (**PROPOSAL**), list/repeater (add, remove, reorder), toolbar, dialog, toast, tabs, disclosure.
- **States**: standard + empty, loading, error, read-only, invalid, dirty, warning.
- **Interactions**: reorder repeater items by keyboard and drag.
- **Responsive**: field width 360-1280 container.
- **Accessibility**: label-for, described-by errors, error summary, focus ring.
- **Tokens**: full `--ed-*` set exported with `::part()` names (`control`, `label`, `hint`, `error`) documented in the frame notes.

## 16. Default SPA (published): hero, layout content area, "how to reach me" footer (I1)
- **Purpose**: the site front page.
- **Traces to**: S1, D1, D2, D3, M7, DEC-14 D7.
- **Frames**: full page; hero (graphics-library area, with static fallback); layout area with 1-, 2-, 3-column and mixed blocks; footer with contact methods; empty site; page loading; **the same page with JavaScript off**: hero, layout and footer fully usable as static content (no notice, no hidden content), so show what the enhanced parts look like before and without their scripts.
- **Components**: hero (heading, tagline, graphic slot), layout grid and block, project card, contact footer (links, interactive element with a plain-link fallback), site navigation.
- **States**: card default/hover/focus; footer link states; hero reduced-motion; loading skeleton; no-JS.
- **Interactions**: hero animation outline; footer interaction; block hover (state your intent). Every interaction must have a no-JS equivalent or be decorative.
- **Responsive**: V7.
- **Accessibility**: heading order, motion respects `prefers-reduced-motion`, contact links text not icon-only.
- **Tokens**: `--site-hero-*`, `--site-layout-{gap,columns}`, `--site-card-*`, `--site-footer-*`.

## 17. Default SPA WYSIWYG editor (I1)
- **Purpose**: D3 editing of the page from Design 16.
- **Traces to**: D1, D3, M5.
- **Frames**: hero edit (fields, graphic choice); layout editor (add, move, resize, delete block; column controls); footer contact editor; block palette; selection and drag states; empty layout.
- **Components**: block frame with handles, drag handle, resize handle, block palette, inline text editing, `ek-layout-controls`, insert-here marker.
- **States**: block default/hover/selected/dragging/drop-target/invalid.
- **Interactions**: drag, keyboard move, undo/redo.
- **Responsive**: laptop, tablet; preview viewport switch (V7).
- **Accessibility**: keyboard block moving, live announcements.
- **Tokens**: `--ed-block-*`, `--ed-drop-indicator`.

## 18. Citations and references manager; site reference style (I1)
- **Purpose**: manage references and choose APA or Chicago.
- **Traces to**: B1, B4, B5, B6, EX6.
- **Frames**: insert citation dialog (search references across the site, optional page/locator); references manager: one site-wide list built from every entry's references (search, filter, count of uses, duplicates grouped); add reference (manual form, import DOI/URL/BibTeX/CSL-JSON, paste); reference detail with usage list and style preview in both APA and Chicago; **edit a reference used by several entries**: choose "all entries" or "this entry only"; unused and duplicate warnings; site settings page with reference style radio (APA / Chicago notes-bibliography) and live preview; style switch confirmation; in-editor citation marker.
- **Components**: reference row, reference form (typed fields), style preview card, inline citation chip, scope choice (all entries / this entry), settings section, radio cards.
- **States**: standard; empty ("No references yet"); import loading/error (the editor fetches DOI/URL data); invalid field; in-use delete warning.
- **Interactions**: switch style and watch preview change; click chip to edit.
- **Responsive**: laptop, tablet.
- **Accessibility**: radio group, form errors.
- **Tokens**: `--ed-ref-*`.

## 19. Module management: installed modules, manifest, declared checks, waivers (I1)
- **Purpose**: see modules and what they declare.
- **Traces to**: S2, M1-M7, P5, DEC-4, DEC-9, DEC-12, DEC-14 D8.
- **Frames**: installed list (name, type, version, parent, status, built-in or package); module detail (manifest summary, fields, JS requirement M7, editor-api version, inheritance chain M5, slot contributions); **checks tab**: baseline checks, added checks, **waivers** (check, scope, stated reason; non-waivable ones locked: blank screen, broken resources). Waivers and checks are **read-only** here, because they come from the module's locked manifest; only a **dev-linked module** (`module link`) shows an "edit in your module folder" hint and reloads on change. Install/uninstall; install prompt for a module the site's lockfile needs (shows version, hash and source); incompatible-version warning; error loading module.
- **Components**: list row, detail tabs, check row (read-only), waiver row with reason, lock indicator, version badge, warning banner, install prompt.
- **States**: enabled/error/incompatible/missing (needed by the lockfile); dev-linked; empty.
- **Interactions**: locked checks explain why; missing module -> install.
- **Responsive**: laptop, tablet.
- **Accessibility**: lock announced; read-only state announced.
- **Tokens**: `--ed-badge-*`, check roles from Design 10.

## 20. Blog feed list (published): search, filters, "No entries found." (I1)
- **Purpose**: aggregator first view.
- **Traces to**: A1, A3, A6.
- **Frames**: list in time order (title, subtitle, date, tags); search box; filter controls (tag, year); active filters; **empty result "No entries found."**; loading; very long list (pagination or scroll, you decide); no entries at all; no-JS fallback (list without search).
- **Components**: feed item, search field with clear, filter chips/dropdown, result count, empty state.
- **States**: item default/hover/focus; search focused/with text/no match; filter selected.
- **Interactions**: type to filter live; clear.
- **Responsive**: V7.
- **Accessibility**: result count in live region; labelled search.
- **Tokens**: `--site-feed-*`.

## 21. Transcluded fragments and missing-content message (published and editor) (I1, second wave)
- **Purpose**: same-site fragments.
- **Traces to**: TR1-TR6.
- **Frames**: fragment in text (copy shown, live update replaces it); fragment attribution/link to source; **missing-content message** (reader and editor variants); update flash (no layout shift); editor: anchor placement (range or block markers in the source page, with ID label; marker syntax per **annotation spec draft 3, approved (DEC-15)**), anchor-delete warning (references exist), **transclusion picker** (site tree -> page -> anchor list with preview), picked fragment node in editor with status.
- **Components**: fragment container, source link, missing message, anchor marker, picker dialog, preview card.
- **States**: embedded copy; refreshed; loading; network failure (copy stays); missing; editor: valid/missing/stale.
- **Interactions**: pick anchor; follow source; restore after fixing.
- **Responsive**: V7 for reader; laptop/tablet for editor.
- **Accessibility**: update does not move focus; message is text.
- **Tokens**: `--site-fragment-*`, `--site-missing-*`, `--ed-anchor-*`.

## 22. Slot management: feed icon and other contributions (I1 minimal, rest LATER)
- **Purpose**: A5.
- **Traces to**: A5.
- **Frames**: published blog header with the feed icon in the **`header` slot**, several contributions in one slot; the standard slots are `head-links` (invisible), `header`, `after-entry` and `footer`; editor slot manager: slots list, contributions per slot (each from a module's declaration), hide, move between slots, reorder; empty slot.
- **Components**: slot container, contribution icon-link, slot manager row (toggle, drag handle, source module).
- **States**: contribution default/hover/focus; hidden; moved; conflict; dropped (needs JavaScript on a page that works without it, with a warning).
- **Interactions**: hide, reorder.
- **Responsive**: published V7; editor laptop.
- **Accessibility**: icon-only needs text label.
- **Tokens**: `--site-slot-*`, `--site-icon-size`.

## 27. Permission requests: removing setup permissions and asking again (I1)
- **Purpose**: DEC-14 D14. After setup the editor keeps only what saving needs; for occasional tasks it asks for more and then asks to remove it again.
- **Traces to**: R5, DEC-2, DEC-14 D14, D15; 02 J7.
- **Frames**: (a) **remove setup permissions** (end of setup, and after any task that needed extra access): the three permissions to set to "No access" on GitHub (Administration, Workflows, Pages; DEC-18), why, "Open GitHub", waiting, verified; skip with warning; (b) **persistent notice** when extra permissions are still granted (shell banner, Design 8); (c) **request again**: a task needs a permission (update the site's workflow files; change domain or Pages settings; change repo settings or protection rules), dialog naming the permission, the task and "you can remove it right after", "Open GitHub", **two GitHub steps** (add on the app's settings, then approve on the installation), waiting, granted, task running, then (a); (d) a GitHub error that names a missing permission, leading into (c); (e) permission overview in settings: kept vs setup-only, current state of each.
- **Components**: permission row (name, why, kept/setup-only badge, current state), two-step checklist, external-link button with "opens GitHub" hint, waiting indicator, banner.
- **States**: not needed; needed; waiting on GitHub; granted; removal pending; removed; skipped (warning); error.
- **Interactions**: open GitHub, return, the editor detects the change without a reload; cancel the task.
- **Responsive**: laptop, tablet.
- **Accessibility**: live region for waiting/granted; the GitHub steps as an ordered list with text, not icons only.
- **Tokens**: `--ed-perm-*`, reuse status roles.

---

## Iteration 2: composite modules (deferred by DEC-14 D4)

Designs 23, 24 and 25 (external excerpts, deferred by DEC-15) are kept here so the work can start in iteration 2. They are not needed for iteration 1.

## 23. Composite modules, published: multi-part blog navigation, minibook TOC (ITERATION 2)
- **Traces to**: M3, A6, A7.
- **Frames**: part header ("Part 2 of 5") with prev/next; series contents list; minibook table of contents (chapters, sections, current marker); chapter page with prev/next; missing part.
- **Components**: series nav bar, contents list item (current, visited, upcoming), TOC tree, prev/next links.
- **States**: current, hover, focus, not yet published/missing.
- **Interactions**: navigate; collapse/expand TOC on phones.
- **Responsive**: V7.
- **Accessibility**: `nav` landmarks, `aria-current`.
- **Tokens**: `--site-nav-*`.

## 24. Composite module editors: reorder parts, contents list (ITERATION 2)
- **Traces to**: A6, A7, M3.
- **Frames**: parts list with reorder; add existing entry as part; contents tree editor (chapters/sections, tags such as "c1s3" mapping); entry's series/part editor; gaps and duplicate part numbers warnings.
- **Components**: sortable list, tree editor, entry picker, warning row.
- **States**: dragging, drop target, invalid, empty.
- **Interactions**: drag and keyboard reorder.
- **Responsive**: laptop, tablet.
- **Accessibility**: keyboard reorder with announcements.
- **Tokens**: reuse `--ed-block-*`.

## 25. External excerpts, published and editor (ITERATION 2)
- **Traces to**: EX1-EX4, EX6.
- **Status**: deferred to iteration 2 (DEC-15). Excerpt fetching, sanitizing, selectors, re-check and the editor UI are not built in iteration 1. Iteration 1 only parses and validates the `excerpts` part of an entry file, per the approved spec.
- **Frames**: published excerpt with "as of <date>" label, source attribution and link-to-text link, optional archive link, excerpt with image (per-item allowed) and math; editor: capture by URL and selection, **manual paste** with sanitisation preview, media per-item choice, metadata fill-in, **re-check notifications** on save and "check sources" (changed, disappeared; actions Update / Keep / Remove), diff view, fetch error. Excerpt insertion in the body follows **annotation spec draft 3 (approved, draft 3)**.
- **Components**: excerpt block (quote styling), attribution line, date label, excerpt editor node, diff viewer, notification list item.
- **States**: current; changed; disappeared; checking; fetch error; media blocked.
- **Interactions**: accept or reject a change.
- **Responsive**: V7 for published.
- **Accessibility**: quote semantics; diff not colour-only.
- **Tokens**: `--site-excerpt-*`, `--ed-diff-{add,remove}`.

---

## LATER

## 26. Browser capture extension UI (LATER)
- **Traces to**: EX5, EX6.
- **Frames**: toolbar popup (connected/not connected to editor, capture button), selection bubble, capture confirmation with preview, send error, options.
- **Components**: popup, bubble, status badge, buttons.
- **States**: connected, disconnected, capturing, sent, error.
- **Responsive**: popup sizes for Chrome and Firefox.
- **Accessibility**: keyboard capture.
- **Tokens**: `--ed-*` subset (extension is separate; export a minimal sheet).

---

## How to hand designs over

- **Files and pages**: one Figma file for the published site, one for the editor. One page per design, named `NN Title` (for example `07 Noscript notice`), matching the numbers here.
- **Frames**: name `NN / state / viewport`, for example `03 / focused / 390x844`. Use the exact V7 sizes.
- **Variables**: collections `primitive`, `semantic` (modes Light, Dark), `component`. Use names that map one-to-one to the CSS names above (`site/color/text` -> `--site-color-text`). Please do not leave raw hex values in components.
- **Components**: use variants for state (`State=default|hover|focus|active|disabled`) and boolean props for optional parts. Keep auto-layout so spacing can be read as tokens.
- **Prototype links**: for the interactions marked above (3, 4, 6, 9, 10, 13, 27); one flow per interaction, named in the page.
- **Annotations**: add short Figma notes for behaviours that aren't visible (hover does nothing, scroll target, reduced motion, what happens without JavaScript).
- **Which states matter most**: focus (everywhere), dimmed/lit/active-focus (3), pop-up open (6), error and empty (9, 10, 14, 20), failed-check and local findings (10), the public notice and metadata warning (10), narrow-screen frames (4), and no-JS (16).
- **If short on time**: send 1, 2, 3, 4, 5, 6, 8, 10 first; then 9, 12, 13, 27; the rest follow.

## Revision 2026-12-11 (resolution pass)

Applies DEC-14 and the 03-related items of 05 Part B.

- **Counts:** 27 requests: 23 for iteration 1 (1–22, 27), 3 for iteration 2 (23–25), 1 LATER (26).
- **Design 10** rewritten: Save dialog with the public notice (D11), photo location/camera warnings with Strip (D10), drafts going offline or held back (D9); local pre-flight progress and results with Keep editing / Push anyway (D11); progress per engine and shard, no commit-message field (B16); result grid by page × engine × viewport × criterion (B17) with screenshots and a text fallback (D15); Discard confirmation that states the revert, the 30-day restore and the public PR (D13, B18); Recently discarded and Restore (D13); Couldn't complete with Run again (B35, publish timeout).
- **Design 9:** step order follows 02 J1 (Pages and protection rule in setup, then first Save, then domain; B19); setup writes no pages; setup-only permission markers and a final "remove setup permissions" step (D14).
- **Design 27** (new): removing setup permissions, the persistent notice, and the request-again flow (D14).
- **Design 11:** entry states unsaved / changed since live / in review / draft (B6); Draft switch and the "taken off the site" note for live entries (D9).
- **Designs 12 and 15:** metadata warning with Strip (D10); citation and transclusion constructs follow the approved spec draft 3 (B7); excerpt constructs are iteration 2 (DEC-15).
- **Design 13:** selections snap outward over formulas and code instead of being refused; orphan notes only in the raw-source view (B29).
- **Design 14:** media placeholders when the server is unreachable (D6). **Design 16:** no-JS frames, since the default page works without JavaScript (D7).
- **Design 18:** site-wide view over per-entry references, "all entries / this entry" edit scope (B30 as resolved in 01 §5.2). **Design 19:** waivers read-only except dev-linked modules (B28); lockfile install prompt (D8).
- **Designs 2 and 22:** the feed link sits in the `header` slot; standard slots listed (B24). **Design 6:** the Chicago list is labelled "Citations" (B31).
- **Designs 23–24** moved to the Iteration 2 section (D4). **Design 25** moved there too by DEC-15.

## Revision 2026-12-11 (DEC-15)

- Design 25 (external excerpts) moved to the Iteration 2 section; counts now 23 iteration 1, 3 iteration 2, 1 LATER. Excerpt button and excerpt results removed from Designs 10 and 12 for iteration 1.
- Design 10: **Push anyway** opens a confirmation step. Spec draft 3 is approved (Designs 6, 12, 15, 21 references updated). Large-file warnings are confirmed, not proposals.

## Revision 2026-12-12 (DEC-18)

- Design 9, step 5: creating a new repo opens a prefilled `github.com/new` page; the user creates the repo there and installs the app on that repo only (spike S01). The editor no longer creates repos.
- Design 27 (a): three setup-only permissions to remove (Administration, Workflows, Pages); Repository creation is no longer requested.

## Revision 2026-12-13 (DEC-19)

- Design 10: the Save dialog's metadata warning lists author credit (Artist, Copyright and similar) on its own row, kept unless ticked (spike S12); the local pre-flight gets a paused state while the tab is in the background (spike S08).
- Design 12: the picture's metadata warning lists author credit the same way (S12).

## Revision 2026-12-24 (DEC-33)

- Applies the user's Design 1 decisions (`planning/figma/design-decisions/01.md`).
- Conventions: light and dark modes for every frame are confirmed, no longer a PROPOSAL.
- Design 1, accessibility: dimmed text in annotation focus mode keeps at least 3:1, a deliberate exception to WCAG 1.4.3, and at least 4.5:1 under `prefers-contrast: more`. The focus ring's 3:1 now cites 1.4.11: in the final WCAG 2.2, 2.4.11 is "Focus Not Obscured (Minimum)". Links are always underlined.
- Design 1, tokens: the list names the tokens added while the design was built.
- Design 3: the same exception for dimmed text; dimming uses Design 1's dimmed colours for text, and opacity plus partial desaturation for pictures and blocks.

## Revision 2026-12-24 (DEC-34)

- Applies the user's Design 8 decisions (`planning/figma/design-decisions/08.md`) and answers of the same day.
- Conventions: a dark version of the main screen is enough; the mode follows the system, with a switch on the published site and in the editor.
- Design 2: contents list, side contents and light/dark switch.
- Design 8: one top bar with a "…" menu; no navigator, tabs, command menu, side panel, splitter, status bar or Save button.
- Design 10: "Save" becomes "Publish" in the interface, the public notice included.
- Design 11: an entries page instead of a navigator panel; the header editor opens as Properties.
- Design 12: selection menu, insert row (no longer a PROPOSAL) and Markdown pane instead of a toolbar.
- Design 13: notes beside the text or in a panel below it; dimming of about 2:1 in the editor.
- Design 14: the preview replaces the editor.
- After the Design 8 check (user, same day): the light/dark switch is on/off instead of System, Light, Dark (conventions, Designs 2 and 8), and Design 8 lists the Markdown pane's colours, `--ed-color-md-*`.

## Revision 2026-12-25 (DEC-35)

- Applies the user's Design 11 decisions (`planning/figma/design-decisions/11.md`).
- Design 2: the moved-post strip and the page left at an old address.
- Design 8: the Shortcuts window can turn off the single-key shortcuts; Publish in the editor is about the open entry.
- Design 10: the publish window is drawn in Design 11; the public notice has the new first sentence and keeps the second; "Recently deleted"; Discard returns new entries to the drafts; an Unpublish or Delete that didn't finish.
- Design 11 rewritten: labels and search instead of folders, addresses chosen when publishing, Unpublish and Delete, and Properties as a panel.
- Design 12: links to the writer's own entries.
