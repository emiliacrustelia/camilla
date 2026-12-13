# S03 · Tiptap in shadow DOM, the annotation model and the adapter round trip

Phase: 02 · Date: 2026-12-12 · Verdict: confirmed with changes

## Question

00-overview "Early spikes" #3: "Tiptap inside shadow DOM, plus the Markdown/annotation round trip through `render-core.wasm`."

DEC-6 says Tiptap is the blog editor engine "(tentative)", and: "Shadow DOM compatibility is unverified; prototype before committing." DEC-5 lets the editor rely on "shadow DOM selection via getComposedRanges". research/module-editor-ui.md §6 warns: "ProseMirror/Tiptap and CodeMirror 6 have had shadow-DOM selection issues that need verification per version."

The spike tests four claims (phase 02 tasks 1–4):

1. **S03a.** Tiptap works inside a Lit custom element with an open shadow root in Chromium, Firefox and WebKit: typing, selection across marks, selection through `getComposedRanges`, IME composition, rich-text paste, undo and redo, and focus moving in and out.
2. **S03b.** The editor mapping in spec §4.2–§4.5 and §7.7 can be built as written: the `annotation{id}` mark (`excludes: ""`, `inclusive: false`), node marks on block atoms, and an `appendTransaction` plugin for I1–I5. The editor's cover set per text run matches the oracle (`annref.py check`) for v02, v03, v14, v18, v24 and v39.
3. **S03c.** A TypeScript adapter between Tiptap JSON and the §4.6 model JSON gives `toPM(fromPM(D)) = D`, with only the differences RT1 allows (§4.7).
4. **S03d.** The draft-3 nodes in §7.7 (the `anchor` mark and block attribute, `citation{key, locator}`, `embed{kind}`) coexist with annotation marks.

The render-core half of RT1 (`parse-entry` and `serialize-entry` in wasm) is out of scope; phase 19 tests it.

## Why it matters

- DEC-6 is tentative until this spike reports. If Tiptap fails in an engine, the user chooses between a light-DOM custom element, ProseMirror directly, or Tiptap with an engine-specific workaround (phase 02 wrap-up).
- Phase 19 (blog editor) builds on the schema, the invariant plugin and the adapter. Phase 18 (reader) relies on the same model JSON through render-core.
- The §4.3 fallback (a node attribute `ann: string[]` instead of node marks) depends on whether node marks survive the clipboard and drag-and-drop.

## Setup

| Item | Version |
|---|---|
| OS, CPU | macOS 26.7.3 (25G342), Apple silicon |
| Node, pnpm | 26.14.0, 12.29.0 |
| Tiptap (`@tiptap/core`, `pm`, `starter-kit`, `extension-image`, `extension-mathematics`) | 3.35.2 |
| prosemirror-view, -model, -state, -transform, -history | 1.44.3, 1.25.13, 1.4.4, 1.12.8, 1.5.3 |
| Lit | 3.3.3 |
| KaTeX (as resolved by `@tiptap/extension-mathematics` in this project) | 0.18.10 |
| Vite, TypeScript | 8.4.2, 7.0.2 |
| Playwright (the library; no test runner) | 1.66.0 |
| Chromium (headless shell, revision 1259) | 160.0.8195.19 |
| Firefox (revision 1586) | 162.0 |
| WebKit (revision 2405) | 27.2 (Playwright's WebKit build, not Safari) |
| Oracle | `planning/design/annotation_ref/annref.py` (unchanged; `annref.py test`: 94/94 cases pass) |

Code is in `spikes/02-editor/`, its own pnpm project with install scripts off:

| Path | Contents |
|---|---|
| `tiptap/src/schema.ts` | Parts (§4.1), `annotation` and `anchor` marks, block-anchor attribute, `citation`, `embed`, StarterKit overrides |
| `tiptap/src/invariants.ts` | `appendTransaction` plugin for I1–I5, and the commands `annotate`, `setExtent`, `removeAnnotation` (§4.5) |
| `tiptap/src/adapter.ts` | `fromPM` and `toPM` between Tiptap JSON and the §4.6 model JSON |
| `tiptap/src/segments.ts` | Cover sets per text run, in the shape `annref.py check` prints |
| `tiptap/src/fixtures.ts` | Hand-written Tiptap JSON for the six cases, one I5 probe and one draft-3 fixture |
| `tiptap/src/editor-element.ts`, `main.ts`, `pm-css.ts`, `index.html` | The `<s03-editor>` Lit element and the test page (unstyled) |
| `e2e/run.mjs`, `e2e/oracle.mjs` | Playwright runner in three engines, and the oracle bridge |
| `e2e/sources/d3_coexist.md` | Entry source for the draft-3 fixture (the oracle accepts it, and `annref.py canon` returns it unchanged) |

The page is served by Vite on `127.0.0.1:5303`. In every engine, the only origin requested was `http://127.0.0.1:5303`, and there were no page errors.

## Method

1. Mount Tiptap in `<s03-editor>`, a `LitElement` whose shadow root is `{ mode: "open", delegatesFocus: true }` (module-editor-ui §6). The test page also has an `<input>` before the element, an `<input>` after it and a paragraph outside it.
2. Before Tiptap loads, record whether the engine has a native `ShadowRoot.prototype.getSelection`, and wrap `Selection.prototype.getComposedRanges` with a call counter. This shows which path ProseMirror uses to read the selection.
3. Run 25 checks in each engine (`e2e/run.mjs`). Each check reloads the page and loads a fixture through one transaction that is not added to history.
   - Keyboard input uses `page.keyboard`.
   - Mouse selection drags between `view.coordsAtPos` points.
   - IME uses the Chromium DevTools protocol: `Input.imeSetComposition` three times, then `Input.insertText`.
   - Clipboard checks use two paths. The OS clipboard path writes with `navigator.clipboard.write`, or copies with `ControlOrMeta+C`, then pastes with `ControlOrMeta+V`. The synthetic path dispatches `ClipboardEvent("copy"/"paste")` carrying a `DataTransfer`, which exercises ProseMirror's own clipboard code without the OS.
4. For each fixture:
   - Run the oracle: `python3 -I -B planning/design/annotation_ref/annref.py check <entry>`. Cases with an inline source have it written to a temporary file; v24 and v39 use their `examples/*.md`.
   - Compute `segments` and `focus` from the editor's ProseMirror document after the invariant plugin has run, and compare them as JSON for equality.
   - Run the adapter: `D = editor.getJSON()`, `M = fromPM(D)`, `D2 = toPM(M)`. Both documents are canonicalized through `schema.nodeFromJSON(...).toJSON()` and compared, once exactly and once after normalizing the two differences RT1 allows. `D2.check()` must pass, and `fromPM(D2)` must equal `M`.
5. For v24, compare `fromPM` output with the model JSON example in §4.6. The comparison covers the parts the spec gives in full: front matter, title, subtitle, note t7, the "lets them" and formula items, and the picture.
6. Reproduce:

```sh
cd spikes/02-editor
pnpm install --frozen-lockfile        # already installed; no network needed
pnpm run s03:typecheck                # tsc -p tiptap/tsconfig.json
pnpm run s03:e2e                      # all three engines; prints both tables, exit 0 on success
node e2e/run.mjs webkit               # one engine
pnpm run s03:dev                      # serve the page on http://127.0.0.1:5303 to try it by hand
```

Full per-check details (selections, segments, logs) go to `spikes/02-editor/e2e/out/results.json`, which is ignored by git. The oracle for one fixture can be run by hand. `annref.py check` takes an entry file, so for a case with an inline source, the runner first writes the text between `----- source` and `----- expect` to a temporary file:

```sh
python3 -I -B planning/design/annotation_ref/annref.py check planning/design/annotation_ref/examples/ex1-on-margins.md
python3 -I -B planning/design/annotation_ref/annref.py check spikes/02-editor/e2e/sources/d3_coexist.md
```

## Results

### S03a: engine × check

25 checks, run with `pnpm run s03:e2e` (about 16 s in total, exit code 0). "n/a" means the check could not run in that engine; the reason is given under the table.

| Check | Chromium 160 | Firefox 162 | WebKit 27.2 |
|---|---|---|---|
| mount: open shadow root, ProseMirror DOM inside it, `view.root` is the shadow root | pass | pass | pass |
| ProseMirror CSS reaches the shadow root (only when adopted, see below) | pass | pass | pass |
| typing: plain text, inside a covered run, at a span's end (`inclusive: false`) | pass | pass | pass |
| selection across marks, keyboard (30 × Shift+ArrowRight over bold, k3, q9) | pass | pass | pass |
| selection across marks, mouse drag (DOM to ProseMirror) | pass | pass | pass |
| `getComposedRanges` after a programmatic selection (ProseMirror to DOM) | pass | pass | pass |
| IME composition inside a covered run, then undo | pass | n/a | n/a |
| paste HTML, synthetic `ClipboardEvent` | pass | n/a | pass |
| paste HTML, OS clipboard + `ControlOrMeta+V` | pass | pass | pass |
| copy and paste an annotated run, synthetic events | pass | n/a | pass |
| copy and paste an annotated run, keyboard and OS clipboard | pass | pass | pass |
| node marks on an image survive copy and paste | pass | pass | pass |
| node marks on an image survive drag-and-drop | pass | pass | pass |
| undo and redo (`ControlOrMeta+Z`, `Shift+ControlOrMeta+Z`) | pass | pass | pass |
| I3: deleting a span's last text deletes its note; one undo restores both | pass | pass | pass |
| focus: Tab in, Tab out, Shift+Tab back, click outside, click in | pass | pass | pass |
| Tab-order control without the editor (information only) | pass | pass | pass |
| I1 | pass | pass | pass |
| I2 | pass | pass | pass |
| I3 (deleting a note removes its marks) | pass | pass | pass |
| I4 (foreign pasted marks with no note are stripped) | pass | pass | pass |
| I5, typing at the end of covered inline code | pass | pass | pass |
| I5, `annotate` over a range starting mid-code | pass | pass | pass |
| `setExtent` and `removeAnnotation` | pass | pass | pass |
| S03d draft-3 coexistence | pass | pass | pass |

Why some checks were n/a:

- **IME in Firefox and WebKit.** Playwright has no IME API for these engines; the DevTools protocol exists only in Chromium. IME was tested in Chromium only. In Chromium, `tw日本o ` kept the cover `["a"]`, no composition text (`に`) was left behind, and one undo removed the committed text.
- **Synthetic clipboard events in Firefox.** Firefox 162 does not pass the `DataTransfer` given to `new ClipboardEvent(..., { clipboardData })` through to the handler. The event's `clipboardData` is a different object, and `getData` returns `""`. This is a limit of the test method, not an editing failure. The same flows passed in Firefox through the OS clipboard and keyboard shortcuts, and the I4 and node-mark checks fall back to that path in Firefox.

No engine showed a wrong selection. In all three engines, after the keyboard and mouse selections, ProseMirror's state was exactly `{anchor: 56, head: 86}` as expected. The composed range mapped back through `view.posAtDOM` gave the same `56–86`. The programmatic selection `71–115` came back unchanged through `getComposedRanges` in every engine.

### What ProseMirror reads in each engine

prosemirror-view 1.44.3 reads the selection through `view.root.getSelection()`. It has a Safari-only branch that uses `getComposedRanges({ shadowRoots: [root] })` when the editor has focus.

| Engine | Native `ShadowRoot.getSelection` | `document.getSelection().anchorNode` with the selection in the shadow root | `getComposedRanges` calls by ProseMirror during a mouse drag | Path ProseMirror uses |
|---|---|---|---|---|
| Chromium 160 | yes | `BODY` (retargeted) | 0 | `ShadowRoot.getSelection()`, which is non-standard |
| Firefox 162 | no | a `#text` inside the shadow root (not retargeted) | 0 | `document.getSelection()`, which ProseMirror patches onto `ShadowRoot.prototype` |
| WebKit 27.2 | no | `BODY` (retargeted) | 36 | `Selection.getComposedRanges({ shadowRoots })` |

All three engines support `getComposedRanges`, and it always returned the correct range. ProseMirror uses it only in WebKit. In Chromium and Firefox, it relies on behaviour outside the standard. Today this works, but a change in either engine could break it (see Follow-ups).

### Other S03a findings

- **Tiptap's CSS does not reach the shadow root.** With the default `injectCSS: true`, Tiptap appends `<style data-tiptap-style>` to `document.head`. Inside the shadow root, `.ProseMirror` then computes `white-space: normal` in all three engines; ProseMirror needs `pre-wrap` or `break-spaces`. The spike sets `injectCSS: false` and adopts the same functional CSS in the element's shadow root (Lit `static styles`). The computed value then becomes `break-spaces`. This CSS is ProseMirror's own behavioural CSS, copied from `@tiptap/core`, not visual design.
- **Tiptap's `focus()` command is deferred.** `editor.commands.focus()` runs in `requestAnimationFrame` and sets its own selection, which overwrote a selection set just before it. In the first Chromium run, typing, IME, undo and I3 checks failed for this reason. The tests now call `view.focus()` and dispatch the selection synchronously. This is a testing pitfall, not a shadow DOM issue.
- **WebKit leaves buttons out of the Tab order by default.** In the control page without the editor, Tab from an `<input>` skipped a `<button>` and went to the next `<input>` in WebKit, but not in Chromium or Firefox. The first focus run used a button after the editor and failed in WebKit for this reason only. With an `<input>` after the editor, Tab in, Tab out and Shift+Tab back pass in all three engines.
- **Drag-and-drop in headless Chromium.** Raw `page.mouse` moves did not start an HTML5 drag of the image in headless Chromium. `locator.dragTo` did, and it pierces the open shadow root. Firefox and WebKit moved the image either way.

### S03b and S03c: fixtures against the oracle, and RT1

"Runs" counts the oracle's segments over title, subtitle and body. "Segments" and "focus" compare the editor's output with `annref.py check` as JSON for equality. Every row passed in all three engines (the in-browser computation was run in each).

| Fixture | Oracle input | Runs | Segments = oracle | Focus = oracle | RT1 under RT1's rules | RT1 exact | Diffs RT1 allows |
|---|---|---|---|---|---|---|---|
| v02_crossing_ab | `cases/v02_crossing_ab.case` | 6 | pass | pass | pass | yes | 0 |
| v03_nesting | `cases/v03_nesting.case` | 5 | pass | pass | pass | yes | 0 |
| v14_three_way_overlap | `cases/v14_three_way_overlap.case` | 8 | pass | pass | pass | yes | 0 |
| v18_cover_inline_code | `cases/v18_cover_inline_code.case` | 8 | pass | pass | pass | yes | 0 |
| v18_partial_code_snapped (I5 probe) | `cases/v18_cover_inline_code.case` | 8 | pass | pass | pass | yes | 0 |
| v24_worked_example_1 | `examples/ex1-on-margins.md` | 17 | pass | pass | pass | yes | 0 |
| v39_worked_example_3 | `examples/ex3-margins-and-sources.md` | 17 | pass | pass | pass | yes | 0 |
| d3_coexist (S03d) | `e2e/sources/d3_coexist.md` | 11 | pass | pass | pass | yes | 0 |

- **No differences to explain.** Cover sets are compared sorted, because the editor doesn't know the numbers (§4.2), while the oracle orders covers by number.
- **I5 probe.** `v18_partial_code_snapped` loads `a` on `foo(` only and `b` on `z()` only. The plugin logged two I5 snaps and the result equals v18's segments.
- **Two oracle rules mirrored in `segments.ts`.** Inline code is one atom, written `` `text` ``. A range anchor's first atom starts a new segment (`build_segments` `cuts`). d3_coexist needs the second rule: the oracle gives `"text with "` and `"an anchor and "` as two runs. Adjacent-citation groups (DEC-15) are not mirrored, because no fixture has adjacent citations.
- **RT1 was exact.** It held without the allowed differences: the adapter keeps notes order and same-type mark order. `fromPM(toPM(M)) = M` held for every fixture, as did `D2.check()`.
- **§4.6 example.** For v24, `fromPM` gives exactly the spec's §4.6 example for the front matter, title, subtitle, note t7, the items `{"text": "lets them", "marks": ["bold"], "ann": ["k3"]}` and `{"type": "math", "tex": "e^{i\\pi}+1=0", "ann": ["q9"]}`, and the picture `{"ann": ["n5", "p4"]}`.

### S03b: invariant plugin behaviour

| Rule | What was done | Observed (all three engines) |
|---|---|---|
| I1 | `addNodeMark(annotation a)` on a paragraph | Mark stripped; log `I1` |
| I2 | Remove `a` from `"o "` in `two ` | `a` keeps `tw`; `three` gets `a_…`; note "Note A." copied; IDs = notes |
| I2 | Drag the v24 image to the start of the body | Image keeps `n5`, `p4`; the later `n5` range (`A second paragraph … ends here`) is renamed `n5_…` with its note |
| I3 | Select `beta` (all of `b`), Backspace | Note `b` deleted; one `ControlOrMeta+Z` restores the text, the mark and the note |
| I3 | Delete note `a` | Marks of `a` removed |
| I4 | Copy `three` (`a`, `b`) and paste it at the end | Pasted copy gets `a_…`, `b_…` and copied notes; 4 IDs, 4 notes |
| I4 | Copy the image and paste it after `ends here` | Pasted image gets `n5_…`, `p4_…` (renamed even though it touches `n5`'s range) |
| I4 | Paste foreign HTML `<span class="ann-edit" data-ann-id="zz">` | Text kept, `zz` stripped (no note) |
| I5 | Type `Z` at the end of covered `foo(bar)` | Segment `` `foo(bar)Z` `` covered by `a` |
| I5 | `annotate(mid foo(bar), mid now)` | Range snapped to the whole `` `foo(bar)` ``; new note inserted |

Node marks on block atoms survived every path tried in all three engines: ProseMirror's own slice through the OS clipboard and synthetic events, drag-and-drop, and external HTML. On copy, ProseMirror wrote the image as `<div class="ann-edit" data-ann-id="n5" data-pm-slice="0 0 []"><div class="ann-edit" data-ann-id="p4"><img …></div></div>`. `__parseFromClipboard` turned the external HTML `<div class="ann-edit" data-ann-id="zz"><img …></div>` into an image with the node mark `zz`.

### S03d: draft-3 nodes

- **Fixture.** d3_coexist has:
  - an annotation `a` that spans text, a range anchor `inner` and a `citation` atom;
  - an annotation `b` on a transclusion `embed`, carried as a node mark;
  - an annotation `c` over text and inline code, with an anchor `k` on the code;
  - a block anchor `intro` on the first paragraph.
- **Oracle and RT1.** The fixture matches the oracle (above) and round-trips through the adapter. v39 covers the crossing case: anchor `defn` crosses annotation `n2`, and `n1` covers a citation whole.
- **Rendered DOM** (all three engines):
  - `div.ann-edit[data-ann-id=b]` wraps the embed;
  - `span.ann-edit[data-ann-id=a]` wraps the citation;
  - the anchor and annotation spans nest;
  - `p[data-anchor-block=intro]` is present.
- **Editing.** Typing `Q` after `x()` extended both `annotation=c` and `anchor=k` over it (I5 applies to anchors). Removing `inner` from the middle of its range split it into `inner` and a fresh `inner_…` (I2 applies to anchors). RT1 still held after these edits.
- **Name clash.** §7.7 names both the embed's target attribute and the block-anchor attribute `anchor`. **Resolved by the user, 2026-12-12:** the embed's target is `anchor_ref` and the block anchor is `anchor_block`, in both the Tiptap node and the model JSON. The spike code now uses these names, and the three-engine run passes again (25 checks × 3 engines, 8/8 fixtures). See Design impact.

## Verdict

Confirmed with changes. Tiptap 3.35.2 (prosemirror-view 1.44.3) works inside an open shadow root of a Lit element in Chromium 160, Firefox 162 and WebKit 27.2.

- **Shadow DOM.** Typing, keyboard and mouse selection across marks, `getComposedRanges` in both directions, rich-text paste, copy and paste of annotated text, undo and redo, and focus in and out all passed. No engine showed a wrong selection. IME composition was tested in Chromium only, and it passed.
- **Annotation model.** The §4.2–§4.5 and §7.7 mapping can be built as written. The I1–I5 plugin prototype behaves as specified. The editor's cover sets match the oracle for all six listed cases, an I5 probe and a draft-3 fixture. The adapter half of RT1 holds exactly.
- **Node marks.** They survived the clipboard and drag-and-drop, so the §4.3 fallback is not needed.
- **Changes needed.**
  - The editor element must adopt ProseMirror's CSS in its shadow root.
  - Block mark rendering needs ProseMirror's `toDOM(mark, inline)` rather than Tiptap's `renderHTML`.
  - The §4.1 overrides need either direct dependencies on the Tiptap extension packages or the workaround used here.
  - §7.7 has an attribute-name clash.
  - §4.6 leaves the model JSON shape of anchors and of several block types open.
- **Selection path.** ProseMirror reads the selection through a different path in each engine, and only WebKit's path uses `getComposedRanges`. Keep this suite as a regression test.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| spec §7.7 table, rows "Block anchor" and "Transclusion, excerpt"; §4.6 draft-3 atoms | The table reads: "A node attribute `anchor` on block nodes (paragraph, heading, list, blockquote, codeBlock, image, blockMath, embed)", and "One block atom node `embed{kind: "tx" \| "ex", entry, anchor, capture}`". So `embed` would have two attributes named `anchor`: its own block anchor, and the target anchor of a transclusion. A ProseMirror node can't have both. The model JSON clashes in the same way: §4.6 gives `{"type": "transclusion", "entry": "01jf…", "anchor": "margins", …}`, and a block anchor on that embed would need the same key. Options: (a) rename the embed's target to `target` (or `anchor_ref`, as the spike did) in both the node and the model; (b) rename the block attribute to `anchorBlock` in the node and `anchor_block` in the model (the spike used `anchor_block` in the model); (c) both. **Resolved 2026-12-12 (user): (c), `anchor_ref` for the embed's target and `anchor_block` for the block anchor**, in the node and in the model; the spec text still needs folding in. | CONFLICT (resolved) | 19 (and render-core's model in 06) |
| spec §4.6 model JSON | The spec leaves open how range anchors sit on runs and atoms ("carried as marks and node attributes"), and gives no shapes for display formulas, rules, headings or lists. The spike used: `"anchors": [ids]` on text items and atoms; `"anchor_block": id` on blocks; `{"type": "display_math", "tex", "ann"}`, `{"type": "rule", "ann"}`, `{"type": "heading", "level", "content"}`, `{"type": "bullet_list" \| "ordered_list", "items": [[blocks]]}`; text items omit empty `ann` and `marks`, atoms always carry `ann`. Settle the shape with render-core's WIT `editor` interface (01 §3.5). Links need an href in the model; the spike adapter rejects them. | PROPOSAL | 06, 19 |
| spec §4.3 "Display. A mark view renders `div.ann-edit` when the content is not inline." | Tiptap's `renderHTML` for marks does not receive ProseMirror's `inline` flag. Supply ProseMirror's `toDOM(mark, inline)` through `extendMarkSchema` (as the spike does) or through `addMarkView`. With that, the image and the embed render inside `div.ann-edit`, and text inside `span.ann-edit`. | PROPOSAL | 19 |
| spec §4.1 (`code (mark) .extend(…)`, `bold, italic, strike, link .extend(…)`, `blockquote, listItem .extend(…)`, `Document.extend(…)`) | StarterKit 3.35.2 does not re-export its members, and with pnpm's strict layout the `@tiptap/extension-*` packages can't be imported without being direct dependencies. Options: add `@tiptap/extension-{document,bold,italic,strike,link,code,blockquote,list}` as direct dependencies (needs the user's OK, 04 M21), or take the configured members from `StarterKit`'s `addExtensions` (`getExtensionField`) and `.extend` them, as the spike does. The first is clearer. | PROPOSAL | 19 |
| research/module-editor-ui.md §6 "Rich text in shadow DOM"; DEC-6 "Shadow DOM compatibility is unverified" | Record as verified for Tiptap 3.35.2 / prosemirror-view 1.44.3 in Chromium 160, Firefox 162 and WebKit 27.2 (IME: Chromium only). Add the requirement: the editor element sets `injectCSS: false` and adopts ProseMirror's functional CSS (`white-space: pre-wrap / break-spaces` and related rules) in its shadow root, because Tiptap injects it into `document.head`, which doesn't reach the shadow root. Whether DEC-6 stops being "tentative" is the user's call. | PROPOSAL | 19 |
| DEC-5 ("shadow DOM selection via getComposedRanges") | ProseMirror 1.44.3 uses `getComposedRanges` only in WebKit. In Chromium it uses the non-standard `ShadowRoot.getSelection`, and in Firefox `document.getSelection()`, which Firefox doesn't retarget. Both work today. Add the three-engine selection checks from this spike to phase 19's end-to-end suite, and pin prosemirror-view, so an engine or library change shows up as a failing test. | PROPOSAL | 19 |
| spec §4.3 "Fallback" (node attribute `ann: string[]`) | The trigger named there ("drag-and-drop or the clipboard losing node marks") did not occur in any engine: node marks survived ProseMirror's own slice, the OS clipboard, synthetic events, external HTML and drag-and-drop. Keep node marks; the fallback is not needed. | PROPOSAL | 19 |
| spec §4.7 "Still to verify. RT1 needs the Tiptap prototype" | The adapter half is verified on 8 fixtures (exact, no allowed differences needed). The render-core half remains for phase 19, as planned. | PROPOSAL | 19 |

## Fallback (if refuted)

Not needed: S03 passed in all three engines. For reference, the phase prompt's options were a light-DOM custom element for the blog editor, ProseMirror directly, or Tiptap with an engine-specific workaround. None was tried. The §4.3 node-attribute fallback was not needed either (see Design impact).

## Follow-ups

- **User:** the §7.7 `anchor` name CONFLICT is resolved (`anchor_ref`, `anchor_block`; 2026-12-12). Still open: whether DEC-6 drops "tentative".
- **User (04 M21):** approve direct dependencies on the Tiptap extension packages for phase 19, or keep the `addExtensions` workaround.
- **Phase 19:** the I4 prototype does not yet embed notes in the clipboard. Same-document paste works: pasted IDs that already exist get fresh IDs and copied notes. Pasting into another entry would strip the marks, because their notes are missing (I3). Add notes to the copied HTML (for example through `transformCopied` and `clipboardSerializer`) and read them on paste.
- **Phase 19:** IME in Firefox and WebKit could not be automated with Playwright. Test it by hand on macOS (Japanese and Chinese input methods) in Firefox and Safari, including composition inside and at the end of an annotated run.
- **Phase 19:** this spike used Playwright's WebKit build, not Safari. Run a manual pass in Safari, especially for selection and drag-and-drop in the shadow root.
- **Phase 19:** end-to-end tests should focus with `view.focus()`, not `editor.commands.focus()`, which defers to `requestAnimationFrame` and overrides the selection. Focus tests should target an input, not a button, because of WebKit's default Tab order.
- **Phase 19:** adjacent-citation groups (DEC-15) also form one segment in the oracle. Any editor-side display that mirrors segments must group them; the editor gets numbers and groups from render-core (§4.2), so it likely needn't.
- **Phase 19:** KaTeX inside the shadow root needs its CSS and fonts adopted there too. S11 covers the KaTeX version and options.

## Sources

- planning/design/00-overview.md "Early spikes (iteration 0)" #3.
- planning/ARCHITECTURE_NOTES.md DEC-5, DEC-6, DEC-7.
- planning/design/annotation-syntax.md §3.1, §4.1–§4.7, §7.7.
- planning/research/rich-text-editors.md (Tiptap; "Open points / caveats").
- planning/research/module-editor-ui.md §1, §6.
- planning/design/annotation_ref/annref.py (`check`, `build_segments`, `cite_groups`) and the cases v02, v03, v14, v18, v24, v39.
- Source read: prosemirror-view 1.44.3 `dist/index.js` (`DOMObserver.readRange`, `safariShadowSelectionRange`, `composedRange`, `EditorView.root`, `domSelection`); `@tiptap/core` 3.35.2 (`createStyleTag`, `getSchemaByResolvedExtensions`, focus command); `@tiptap/starter-kit` 3.35.2; `@tiptap/extension-mathematics` 3.35.2; `@tiptap/extension-image` 3.35.2.
