# Figma design requests

Numbered so you can reply "Design 7 is attached". Ordered by priority for iteration 1 (I1). Items marked **LATER** can wait. Structure and behaviour only: every look is yours (G6).

## Conventions used in every request

- **V7** = the seven viewports of P6 (CSS px @ DPR): laptop 1920x1080@1, tablet portrait 768x1024@2, tablet landscape 1280x800@2, phone 360x640@3, 390x844@3, 430x932@3, 414x896@3. Only the *editor* designs say "V7 optional"; the editor needs laptop, tablet landscape and tablet portrait at minimum.
- **Standard states** = default, hover, focus (visible ring), active/pressed, disabled. Listed only when relevant; extra states are named per request.
- **Tokens**: published site uses `--site-*`, editor and module editors use `--ed-*` (module editor contract). Semantic tokens only; primitives stay inside Figma. Each request lists the tokens it adds beyond Design 1.
- Light and dark modes for every frame (Figma Variables modes -> `[data-theme]`) is **PROPOSAL**; confirm if wanted.

---

## 1. Design tokens and base type scale (I1)
- **Purpose**: the single source for CSS custom properties on both sites.
- **Traces to**: G6, DEC-7 (KaTeX must match), module-editor-ui section 3.
- **Frames**: colour ramp and semantic roles; type scale specimen (display, h1-h4, body, small, caption, code, math); spacing, radius, elevation, motion, z-index, breakpoints; one specimen page of long prose with headings, lists, blockquote, links.
- **Components**: none (specimens only).
- **States**: link default/visited/hover/focus/active; text selection colour.
- **Interactions**: none; show reduced-motion variant of durations.
- **Responsive**: type scale per breakpoint (fluid or stepped); show body line length at all V7.
- **Accessibility**: contrast table for every text/background pair including dimmed text (WCAG 1.4.3), focus ring 3:1 (2.4.11), minimum target 24px (2.5.8).
- **Tokens**: `--site-color-{bg,surface,text,text-muted,text-dimmed,link,link-visited,accent,border,focus-ring,danger,warning,success,info}`, `--site-font-{body,heading,mono}`, `--site-text-{xs..3xl}`, `--site-leading-*`, `--site-space-{1..10}`, `--site-radius-{1..3}`, `--site-shadow-{1..3}`, `--site-motion-{fast,base}`, `--site-measure` (line length), `--site-bp-{sm,md,lg}`. Mirror set as `--ed-*` for editor (see Design 15).

## 2. Blog entry reader: layout, title, subtitle, body, notes list (I1)
- **Purpose**: the main published view.
- **Traces to**: B1, AN7, AN9, A7 (header fields shown).
- **Frames**: entry with side margin (laptop, tablet landscape); entry with notes list after the body (tablets portrait, phones); entry with no annotations; entry with 1 and with 12 notes; very long note; header with tags and series/part line.
- **Components**: page header (title, subtitle, date, tags, slot area "feed links"); article body (paragraph, h2-h4, lists, blockquote, link, table); margin notes column / notes list; note (number, text, toggle, back-link); site footer.
- **States**: note default, hover (no behaviour, AN10), focus, active (focused note), pressed toggle; back-link states.
- **Interactions**: highlight how the notes column sits level with its text and what happens when notes would overlap vertically (stack, push down, or scroll; you decide, show it).
- **Responsive**: V7; mark the breakpoint where the margin collapses to a list below the body.
- **Accessibility**: DOM order is body then notes (single-column order must work); heading hierarchy; tab order is numbers in text order, then notes.
- **Tokens**: `--site-note-width`, `--site-note-gap`, `--site-note-color-*`, `--site-note-active-*` (marks note without dimming others, AN18).

## 3. Annotation number markers and focus/dim mode (I1)
- **Purpose**: the most intricate reader interaction.
- **Traces to**: AN10, AN11, AN12, AN14, AN17, AN18; spec section 3.6.
- **Frames**: marker specimen; paragraph with one annotation; paragraph with **nested** spans; **crossing** spans; two spans sharing the same start; span over paragraph + picture + display formula; focus on A with overlap (shared part bright, B-only part dim); focus with title and subtitle dimmed; notes list staying undimmed; numbers out of order (e.g. 2 before 1).
- **Components**: annotation number marker (superscript link, at the span end); bright/lit text segment; dimmed segment; lit block decoration (picture or formula frame); dimmed numbers of other annotations; active note.
- **States**: marker default, hover, focused (keyboard), active-focus (its annotation is the current one), pressed; dimmed marker; lit marker; marker inside lit text; marker in a heading; marker in dark mode.
- **Interactions to prototype**: click number -> text lights, rest dims, note scrolls into view and gets focus; click note -> same; click elsewhere or Esc -> clears; click another number while one is focused; back-link returns; transition timing and `prefers-reduced-motion` variant. Hover must do nothing.
- **Responsive**: V7; pay attention to 360 width (marker target size inside tight text).
- **Accessibility**: marker target >= 24px without enlarging line height; dim contrast still passes 1.4.3; focus indicator visible on both bright and dim backgrounds; no reliance on colour alone for "lit" (suggest e.g. underline or bar) is **PROPOSAL**.
- **Tokens**: `--site-ann-dim-opacity` (or dim colour), `--site-ann-lit-*`, `--site-ann-marker-{size,color,bg,hover-bg,focus-ring,active-bg}`, `--site-ann-transition`.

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
- **Frames**: (a) APA mode: "(Smith, 2020)" in text, pop-up with full reference; (b) Chicago mode: "[b3]" marker, pop-up, end list "Notes" (b1, b2, ...) beside the annotations (distinct look from AN numbers); (c) bibliography section (both styles; hanging indent for APA); (d) pop-up near right edge and near bottom; (e) touch tap and tap-away.
- **Components**: in-text citation link; b-marker; floating pop-up (card with arrow, reference text, optional URL/DOI link); end-notes list; bibliography list; back-link from end-note.
- **States**: citation default, hover, focus, active/open; pop-up open, closing; end-note targeted by hash; marker lit/dimmed under annotation focus.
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
- **Traces to**: E1, E5, G6, DEC-5.
- **Frames**: shell with left navigator, central editor, right panel (notes or properties), preview pane toggle, bottom status bar; collapsed navigator; tablet portrait layout; loading; server-unreachable banner; signed-out.
- **Components**: top bar (site name, save/publish button, status, account menu), navigator panel, tab strip for open entries, resizable splitter, side panel, status bar, toast, dialog, banner, command menu (**PROPOSAL**).
- **States**: standard; unsaved changes; saving; offline/server down; toast success/error.
- **Interactions**: open entry from navigator; toggle preview; resize panels; keyboard shortcut overlay.
- **Responsive**: V7 optional; laptop, 1280, 768 required.
- **Accessibility**: landmarks, skip link, focus order, splitter keyboard operable.
- **Tokens**: `--ed-color-*` (surface, surface-raised, text, border, accent, danger, warning, success), `--ed-space-*`, `--ed-radius-*`, `--ed-font-*`, `--ed-panel-width-*`, `--ed-z-*`.

## 9. Onboarding walkthrough (I1)
- **Purpose**: first run, from nothing to a working repo and live site.
- **Traces to**: R1, R2, R5, DEC-2, DEC-3, DEC-11.
- **Frames** (stepper, one frame per step plus error variant): 1 welcome and what will happen; 2 GitHub App registration via manifest flow (explain, "Register app on GitHub" button, waiting on redirect, success, failure/retry); 3 sign-in (R1) with loopback redirect waiting, success, denied; 4 connection check (R2); 5 choose existing repo (searchable list) or create new (name, visibility); 6 install app on selected repo and permissions summary (R5: what is requested and why, per permission); 7 repo setup progress (writes workflows, `_source/`, `site/`, enables auto-merge and required checks), each sub-step with status; 8 custom domain (optional: domain input, DNS records to copy, verification status, skip); 9 Pages (source = Actions workflow, first deploy status, link to live site); 10 done. Permission-change request later (R5) as a banner version of step 6.
- **Components**: stepper, step card, status row (pending, running, done, failed), copyable value (DNS record), repo picker, permission list, external-link button with "opens GitHub" hint, inline error with retry, progress list.
- **States**: each step: not started, in progress, waiting for user on GitHub, success, error (with cause and next action), skipped.
- **Interactions**: back/next; resume after closing the tab; retry a failed sub-step; cancel.
- **Responsive**: laptop, tablet; phone optional.
- **Accessibility**: live region announcing step status; errors tied to fields; no timeouts hiding information.
- **Tokens**: `--ed-step-*`, status colours via danger/warning/success roles.

## 10. Save and publish flow incl. failed-check panel (I1)
- **Purpose**: P3/DEC-13.
- **Traces to**: P3, P5, P6, P7, DEC-11, DEC-12, DEC-13.
- **Frames**: Save/Publish button states; publish dialog (summary of changed files, commit message optional); progress sheet (committing, pushing branch, opening PR, checks running per viewport and criterion, auto-merging, deploying); success (link to live page, time); **"didn't pass responsive checks" panel** (list of failing viewports x criteria with thumbnails, waivable vs non-waivable marking, link to the Actions run, notice that live site is untouched, actions Keep editing / Discard); discard confirmation; re-save after fix; network failure while saving; draft kept notice.
- **Components**: primary save button with status badge, progress stepper with sub-rows, viewport result grid (7 columns x criteria), failure card with screenshot, link row, confirm dialog, toast.
- **States**: idle; dirty; saving; checks running; passed; failed; discarded; error.
- **Interactions**: prototype happy path and failure -> keep editing -> resave -> pass; cancel while running (if allowed, say so).
- **Responsive**: laptop and tablet.
- **Accessibility**: progress announced via live region; results not colour-only (icon and text); table semantics for the grid.
- **Tokens**: `--ed-check-{pass,fail,pending,waived}-*`.

## 11. Site and entry navigator, paths and entry headers (I1)
- **Purpose**: browse `_source/` and edit entry metadata.
- **Traces to**: R4, A2, A7, M3.
- **Frames**: tree with folders and entries (module type icon, draft/unsaved dot); path editor ("new entry at path/to/entry"), conflict (path exists); move/rename dialog with reference-warning; empty site; search; entry header editor (title, subtitle, date, tags, `series`, `part`, free-form key/value rows, null fields shown as empty).
- **Components**: tree item, breadcrumb, path input with validation, new-entry menu (by module), key/value row editor, tag chips input, context menu.
- **States**: standard; selected; drag-over; renaming; empty; loading; error (invalid path).
- **Interactions**: create, rename, move, delete with warning about incoming references; add custom key.
- **Responsive**: laptop, tablet landscape and portrait (drawer).
- **Accessibility**: tree role with arrow-key navigation; drag alternatives.
- **Tokens**: `--ed-tree-*`, `--ed-chip-*`.

## 12. Blog editor (Tiptap): canvas, toolbar, math, pictures, code (I1)
- **Purpose**: the writing surface.
- **Traces to**: DEC-6, B1, B2, AN8, AN16, DEC-7.
- **Frames**: empty entry; entry with title, subtitle, body; toolbar (marks, headings, lists, link, picture, code, math, annotation, citation, transclusion, excerpt); inline math insert (popover with LaTeX field and live KaTeX preview, error underline); display math edit; picture insert with alt text; code block with language; block selection; **atomic-node selection** (formulas, code selected as a unit).
- **Components**: toolbar button, toggle button, dropdown, bubble menu on selection, math popover, picture dialog, node view chrome (formula, picture, code), slash menu (**PROPOSAL**), drag handle.
- **States**: toolbar button standard + toggled; disabled when not allowed (e.g. annotate boundary would split math, AN8, with reason tooltip); math valid/error; node selected.
- **Interactions**: type `$`, edit formula, arrow into and out of a math node; paste.
- **Responsive**: laptop, tablet.
- **Accessibility**: toolbar role with roving focus; shortcuts shown in tooltips; errors announced.
- **Tokens**: `--ed-toolbar-*`, `--ed-editor-{measure,selection,caret}`, `--ed-node-{border,selected}`.

## 13. Annotation authoring and notes panel (I1)
- **Purpose**: create, edit, delete annotations, including crossing spans.
- **Traces to**: AN1-AN5, AN7, AN12-AN17; spec section 4.
- **Frames**: select text -> "Add note" bubble; new note in panel being typed; note editor (rich text); span highlighted in text with number at end; **crossing spans** (two highlight colours/patterns; overlapping region); nested spans; span over picture/formula; refused selection (inside math/code) with explanation; edit span ends (drag handles) and re-attach; delete with confirm and undo toast; notes panel: ordered list by number, long list, empty ("No notes yet"), orphan note warning; focus preview mirroring reader dim mode (same logic); numbering preview (out of order allowed).
- **Components**: bubble button, notes panel, note card (number, text editor, status, delete), span highlight (single, crossing, nested), span end handles, number marker (editor version), validation message, undo toast.
- **States**: note card default, hover, focus, selected/active (span highlighted in text), editing, invalid, disabled; marker default/hover/focused/active-focus.
- **Interactions**: click marker <-> note cards cross-highlight; arrow-key movement of span ends; drag reordering is not offered (numbering is computed).
- **Responsive**: laptop; panel becomes drawer below 1024.
- **Accessibility**: keyboard path to create and resize spans without a mouse; status announcements.
- **Tokens**: `--ed-ann-{span-1..4,overlap,handle,marker}` (several distinguishable span treatments).

## 14. Preview pane and diagnostics (I1)
- **Purpose**: live render and error reporting.
- **Traces to**: E5, DEC-1, DEC-10, P4, Q-checks.
- **Frames**: side-by-side preview; viewport switcher (the V7 sizes) with device frame; preview loading; stale preview; render error (module failed); diagnostics list (errors, warnings, info) with jump-to-source; inline squiggle examples; empty ("No problems"); validation errors from annotation rules and broken references.
- **Components**: preview frame, viewport selector, reload, diagnostics list item (severity, code, message, location link), inline marker, badge counts, collapsible bottom panel.
- **States**: loading, ready, error, offline-ready; list item hover/focus/selected.
- **Interactions**: click item scrolls editor to location; switching viewport; open preview in new tab.
- **Responsive**: laptop, tablet.
- **Accessibility**: severity by icon + text; live region for count.
- **Tokens**: `--ed-severity-{error,warning,info}-*`, `--ed-preview-frame-*`.

## 15. Module editor widget kit and shared theming (I1)
- **Purpose**: DEC-4 widgets that every module editor uses.
- **Traces to**: DEC-4, M5, B2, A2.
- **Frames**: form generated from a manifest (all field types); a custom-editor example using only kit widgets; dialogs and toasts.
- **Components**: `ek-text-field` (single, multi-line, with hint and error), `ek-markdown-field` (with annotation and math hooks), `ek-media-picker`, `ek-reference-picker`, `ek-layout-controls`, `ek-form` field wrapper (label, help, error, required), select, checkbox, radio, switch, number, colour (**PROPOSAL**), list/repeater (add, remove, reorder), toolbar, dialog, toast, tabs, disclosure.
- **States**: standard + empty, loading, error, read-only, invalid, dirty.
- **Interactions**: reorder repeater items by keyboard and drag.
- **Responsive**: field width 360-1280 container.
- **Accessibility**: label-for, described-by errors, error summary, focus ring.
- **Tokens**: full `--ed-*` set exported with `::part()` names (`control`, `label`, `hint`, `error`) documented in the frame notes.

## 16. Default SPA (published): hero, layout content area, "how to reach me" footer (I1)
- **Purpose**: the site front page.
- **Traces to**: S1, D1, D2, D3.
- **Frames**: full page; hero (graphics-library area, with static fallback); layout area with 1-, 2-, 3-column and mixed blocks; footer with contact methods; empty site; page loading.
- **Components**: hero (heading, tagline, graphic slot), layout grid and block, project card, contact footer (links, interactive element), site navigation.
- **States**: card default/hover/focus; footer link states; hero reduced-motion; loading skeleton.
- **Interactions**: hero animation outline; footer interaction; block hover (state your intent).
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
- **Frames**: insert citation dialog (search reference, optional page/locator); references manager list (search, filter, count of uses); add reference (manual form, import DOI/URL/BibTeX/CSL-JSON, paste); reference detail with usage list and style preview in both APA and Chicago; unused and duplicate warnings; site settings page with reference style radio (APA / Chicago notes-bibliography) and live preview; style switch confirmation; in-editor citation marker.
- **Components**: reference row, reference form (typed fields), style preview card, inline citation chip, settings section, radio cards.
- **States**: standard; empty ("No references yet"); import loading/error; invalid field; in-use delete warning.
- **Interactions**: switch style and watch preview change; click chip to edit.
- **Responsive**: laptop, tablet.
- **Accessibility**: radio group, form errors.
- **Tokens**: `--ed-ref-*`.

## 19. Module management: installed modules, manifest, declared checks, waivers (I1)
- **Purpose**: see and configure modules.
- **Traces to**: S2, M1-M7, P5, DEC-4, DEC-9, DEC-12.
- **Frames**: installed list (name, type, version, parent, status); module detail (manifest summary, fields, JS requirement M7, editor-api version, inheritance chain M5); **checks tab**: baseline checks, added checks, **waivers** (check, scope, stated reason; non-waivable ones locked: blank screen, broken resources); install/uninstall; incompatible-version warning; error loading module.
- **Components**: list row, detail tabs, check row with toggle and scope picker, waiver reason field, lock indicator, version badge, warning banner.
- **States**: enabled/disabled/error/incompatible; waiver pending vs set; empty.
- **Interactions**: add waiver requires reason text; locked checks explain why.
- **Responsive**: laptop, tablet.
- **Accessibility**: switches with names, lock announced.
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
- **Frames**: fragment in text (copy shown, live update replaces it); fragment attribution/link to source; **missing-content message** (reader and editor variants); update flash (no layout shift); editor: anchor placement (range or block markers in the source page, with ID label), anchor-delete warning (references exist), **transclusion picker** (site tree -> page -> anchor list with preview), picked fragment node in editor with status.
- **Components**: fragment container, source link, missing message, anchor marker, picker dialog, preview card.
- **States**: embedded copy; refreshed; loading; network failure (copy stays); missing; editor: valid/missing/stale.
- **Interactions**: pick anchor; follow source; restore after fixing.
- **Responsive**: V7 for reader; laptop/tablet for editor.
- **Accessibility**: update does not move focus; message is text.
- **Tokens**: `--site-fragment-*`, `--site-missing-*`, `--ed-anchor-*`.

## 22. Slot management: feed icon and other contributions (I1 minimal, rest LATER)
- **Purpose**: A5.
- **Traces to**: A5.
- **Frames**: published blog header with feed icon in the "feed links" slot, several contributions in one slot; editor slot manager: slots list, contributions per slot, hide, move between slots, reorder; empty slot.
- **Components**: slot container, contribution icon-link, slot manager row (toggle, drag handle, source module).
- **States**: contribution default/hover/focus; hidden; moved; conflict.
- **Interactions**: hide, reorder.
- **Responsive**: published V7; editor laptop.
- **Accessibility**: icon-only needs text label.
- **Tokens**: `--site-slot-*`, `--site-icon-size`.

## 23. Composite modules, published: multi-part blog navigation, minibook TOC (LATER)
- **Traces to**: M3, A6, A7.
- **Frames**: part header ("Part 2 of 5") with prev/next; series contents list; minibook table of contents (chapters, sections, current marker); chapter page with prev/next; missing part.
- **Components**: series nav bar, contents list item (current, visited, upcoming), TOC tree, prev/next links.
- **States**: current, hover, focus, unpublished/missing.
- **Interactions**: navigate; collapse/expand TOC on phones.
- **Responsive**: V7.
- **Accessibility**: `nav` landmarks, `aria-current`.
- **Tokens**: `--site-nav-*`.

## 24. Composite module editors: reorder parts, contents list (LATER)
- **Traces to**: A6, A7, M3.
- **Frames**: parts list with reorder; add existing entry as part; contents tree editor (chapters/sections, tags such as "c1s3" mapping); entry's series/part editor; gaps and duplicate part numbers warnings.
- **Components**: sortable list, tree editor, entry picker, warning row.
- **States**: dragging, drop target, invalid, empty.
- **Interactions**: drag and keyboard reorder.
- **Responsive**: laptop, tablet.
- **Accessibility**: keyboard reorder with announcements.
- **Tokens**: reuse `--ed-block-*`.

## 25. External excerpts, published and editor (LATER)
- **Traces to**: EX1-EX4, EX6.
- **Frames**: published excerpt with "as of <date>" label, source attribution and link-to-text link, optional archive link, excerpt with image (per-item allowed) and math; editor: capture by URL and selection, **manual paste** with sanitisation preview, media per-item choice, metadata fill-in, **re-check notifications** on save and "check sources" (changed, disappeared; actions Update / Keep / Remove), diff view, fetch error.
- **Components**: excerpt block (quote styling), attribution line, date label, excerpt editor node, diff viewer, notification list item.
- **States**: current; changed; disappeared; checking; fetch error; media blocked.
- **Interactions**: accept or reject a change.
- **Responsive**: V7 for published.
- **Accessibility**: quote semantics; diff not colour-only.
- **Tokens**: `--site-excerpt-*`, `--ed-diff-{add,remove}`.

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
- **Prototype links**: for the interactions marked above (3, 4, 6, 9, 10, 13); one flow per interaction, named in the page.
- **Annotations**: add short Figma notes for behaviours that aren't visible (hover does nothing, scroll target, reduced motion).
- **Which states matter most**: focus (everywhere), dimmed/lit/active-focus (3), pop-up open (6), error and empty (9, 10, 14, 20), failed-check (10), and narrow-screen frames (4).
- **If short on time**: send 1, 2, 3, 4, 5, 6, 8, 10 first; then 9, 12, 13; the rest follow.
