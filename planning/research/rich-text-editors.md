# Rich-text / Markdown editing engines for a blog-post editor (survey, 2026-12-09)

Method: WebSearch/WebFetch only; no packages installed. Many fetched pages were cached copies (dates noted per source); GitHub release pages and npm pages usually returned no release dates, so "last release" is weak evidence below. Items marked (inferred) are my reasoning, not a sourced fact.

## Project constraints used for judging
- Stored format: Markdown + inline/display LaTeX + machine-generated annotation syntax (REQUIREMENTS 5.2, 5.2.1).
- Annotations can CROSS each other and cross Markdown formatting (AN2); never split a LaTeX expression (AN8); render as numbered margin notes (AN3, AN7); annotation content is limited rich text (bold/italic/code/link/inline math, AN4).
- Editor ships as a framework-agnostic Web Component with shadow DOM; React-only is a drawback.
- Look designed in Figma: headless / fully restyleable. Collaboration deferred.

## Summary table

| Engine | Paradigm | Framework dependency | Licence | Popularity (source date) | Fit for this project |
|---|---|---|---|---|---|
| ProseMirror | WYSIWYG toolkit (schema-driven, contentEditable) | None (vanilla) | MIT | ~8.7k GitHub stars on the archived GitHub mirror; repo moved to code.haverbeke.berlin (Mar-Apr 2026); prosemirror-view page shows MIT | Strong: flat marks allow crossing; shadow DOM works with caveats; Markdown via prosemirror-markdown is a lossy schema mapping |
| Tiptap | Headless WYSIWYG on ProseMirror | Core is vanilla; official React/Vue wrappers | MIT editor; paid cloud/platform features | ~39.0k stars (cached 2026-11-07); Snyk shows ~222k weekly dl for @tiptap/markdown | Strong: easiest ProseMirror API, Vue and React and vanilla; Markdown extension is still Beta |
| Lexical | WYSIWYG framework (Meta) | Core vanilla; React bindings first-class; others community | MIT | ~24.0k stars (cached 2026-11-17); npm `lexical` ~685k weekly (Snyk, undated); pre-1.0 (v0.54.0 seen) | Medium: documented shadow DOM support; nested-tree model makes crossing spans awkward (MarkNode ids, node state alt) |
| Milkdown | WYSIWYG markdown framework on ProseMirror + remark; Crepe = prebuilt UI | Vue, React, vanilla | MIT | ~12.0k stars (cached 2026-10-17) | Strong for Markdown fidelity (remark pipeline) and math; Crepe has a LaTeX feature; old @milkdown/plugin-math deprecated |
| CodeMirror 6 | Source-mode code editor; can be made hybrid "live preview" with decorations (Obsidian approach) | None | MIT | ~7.8k stars on archived GitHub mirror, moved to code.haverbeke.berlin; sponsors incl. Obsidian, Overleaf | Strong if the design is source + preview or live preview: stored text is the Markdown itself, so round-trip is trivial and ranges can overlap freely |
| Slate | WYSIWYG framework | React (slate-react); no official Vue/web-component layer | MIT | ~31.7k stars (cached 2026-11-17); README: "currently in beta" | Misfit: React-bound, beta, hand-rolled Markdown |
| Quill 2 | WYSIWYG, Delta model | None | BSD-3-Clause | ~47.4k stars (cached 2026-11-04); 2.0.x line; tracked as slow-moving | Misfit: no real Markdown, flat Delta fine for overlap but poor LaTeX/extension story |
| BlockNote | Block-based (Notion-like) on Tiptap/ProseMirror | React (@blocknote/react, @blocknote/mantine) | MPL-2.0; xl-* packages GPL-3.0 or commercial | ~10.4k stars (cached 2026-11-04) | Misfit: React-only, block paradigm, lossy Markdown |
| Editor.js | Block-based, JSON output | Vanilla | Apache-2.0 | ~32.0k stars (cached 2026-10-29) | Misfit: blocks cannot represent crossing inline spans; no native Markdown |
| Toast UI Editor | Markdown mode + WYSIWYG mode switch | Vanilla (React/Vue wrappers) | MIT | ~18.0k stars (cached 2026-11-04) | Misfit: repo says "no longer maintained" |

## Details per engine

### ProseMirror
- Paradigm: WYSIWYG ("WYSIWYM") toolkit; document is a schema-constrained tree, inline formatting are marks on text nodes.
- Framework: none. Tiptap, Remirror, BlockNote build on it (Liveblocks article).
- Markdown: official prosemirror-markdown (markdown-it based) maps Markdown to schema and back; it is lossy by nature for anything not in the schema (inferred; the schema must model every construct you need, including math and annotations).
- Math: no core feature; community nodes (inline and block math nodes with KaTeX) exist (not verified in this survey). Atom nodes for math naturally enforce AN8 (a span cannot start inside an atom) (inferred).
- Overlapping annotations: marks are a flat set per text position, so A-start, B-start, A-end, B-end is representable as two marks with distinct ids; they cross bold boundaries freely. Decorations (non-document styling) are also supported (Liveblocks article). This is the best fit among WYSIWYG engines (inferred from the data model; Liveblocks notes comment examples exist but no built-in support).
- Shadow DOM: works; a 2019 Firefox selection bug (ShadowRoot lacking getSelection) was patched by the maintainer in Dec 2019 (discuss.prosemirror.net thread). Newer browsers have getComposedRanges; no recent status found.
- Licence: MIT. Popularity/maturity: described as "one of the most battle-tested editors" (Liveblocks). GitHub repos were archived/mirrored after the March-April 2026 move to the maintainer's Forgejo instance; issues now live there, npm unaffected (npm not mentioned in the announcement; verify).
- Collaboration: Yjs-based (y-prosemirror) and prosemirror-collab.

### Tiptap
- Paradigm: headless WYSIWYG; you build the UI. Extension API over ProseMirror.
- Framework: core framework-agnostic; official React and Vue bindings; vanilla usable.
- Markdown: official @tiptap/markdown (v3 docs) converts Markdown to Tiptap JSON and back; labelled Beta and "an early release ... subject to change"; no lossless guarantee; custom tokenizers supported for non-standard syntax (useful for annotation syntax). Legacy community package tiptap-markdown also exists.
- Math: official Mathematics extension exists on tiptap.dev (not verified in this survey which tier); community KaTeX nodes.
- Overlapping annotations: same as ProseMirror (flat marks).
- Shadow DOM: inherits ProseMirror behaviour; no Tiptap-specific statement found.
- Licence: MIT editor; paid platform plans from $59/mo (Start), $49/mo annual; Cloud collaboration, AI toolkit, tracked changes are priced; docs state "open source (MIT) and free" for the editor itself. Self-hosted collaboration pricing unclear (pricing page; Enterprise lists on-prem).
- Popularity: ~39.0k stars (GitHub, cached 2026-11-07); Snyk lists 3.15.3 and 222,589 weekly downloads for @tiptap/markdown (undated cache, treat as rough).

### Lexical
- Paradigm: WYSIWYG framework from Meta; node tree with editor state.
- Framework: core is vanilla; strongest React bindings (@lexical/react); Vue/Svelte via community.
- Markdown: @lexical/markdown import/export (README confirms); transformers are regex-based per node, so extra syntax requires custom transformers; fidelity is limited to what transformers capture (inferred).
- Math: KaTeX-based equation node appears in the playground; not a core package (not verified).
- Overlapping annotations: @lexical/mark MarkNode wraps text in element nodes with ids; wrapping is a tree, so crossing needs multiple ids per node (via $getMarkIDs). Docs now recommend MarkStateExtension, which stores ids as node state on text rather than wrapping, merging better under Yjs. Lexical lacks pure decorations (Liveblocks 2025 article).
- Shadow DOM: documented "supported out of the box" for open shadow roots; needs getComposedRanges (Chrome/Edge 137+, Firefox 142+, Safari 17+); CSS must be inside the shadow root; closed roots unsupported (lexical.dev/docs/concepts/shadow-dom, cached 2026-12-09). Best documented shadow DOM story of the group.
- Licence: MIT. Popularity: ~24.0k stars; npm lexical ~684,904 weekly (Snyk, undated); v0.54.0 release seen on newreleases.io (date not confirmed), still pre-1.0. Users: Meta products.
- Collaboration: Yjs (@lexical/yjs), reported buggy for edge cases in 2025 (Liveblocks).

### Milkdown
- Paradigm: WYSIWYG markdown editor framework ("plugin driven"), on ProseMirror and remark; Crepe is a ready-made UI on top.
- Framework: Vue, React, vanilla (milkdown.dev docs).
- Markdown: central design goal; remark AST parses and serialises, so Markdown round-trip is the best of the WYSIWYG options; extra syntax via remark plugins.
- Math: @milkdown/plugin-math is deprecated on npm; math now lives in Crepe's latex feature (inline-latex, remark plugin files visible in @milkdown/crepe 7.20-7.21 source on jsDelivr).
- Overlapping annotations: ProseMirror marks underneath, so crossing is fine in the editor; but the remark/mdast AST is a TREE, so serialising crossing spans to Markdown needs a custom syntax handled outside mdast nesting (inferred; this is the main risk).
- Shadow DOM: no statement found; inherits ProseMirror.
- Licence: MIT. Popularity: ~12.0k stars (cached 2026-10-17).
- Collaboration: Yjs plugin (docs list collaboration).

### CodeMirror 6
- Paradigm: source-mode text editor with a rich extension system; @codemirror/lang-markdown gives parsing. A hybrid "live preview" (hide syntax marks, render math widgets, show margin notes) is built with decorations and widgets, as Obsidian does (Obsidian is a gold sponsor on codemirror.net).
- Framework: none.
- Markdown: no round-trip problem, the document IS the Markdown string; annotation syntax sits in the text.
- Math: use Lezer/markdown extensions or decorations plus KaTeX widgets; atomic ranges can keep math all-or-nothing (inferred).
- Overlapping annotations: decorations are ranges and may overlap freely; ideal for crossing spans and margin-note positions. Constraint: marker-based syntax in text must be parseable; editing UX around markers is the design work.
- Shadow DOM: CM6 officially handles shadow roots in view code (long-standing support; no statement on the homepage, so unverified here).
- Licence: MIT. Popularity: ~7.8k stars on the archived GitHub mirror; moved to code.haverbeke.berlin (cached 2026-11-14). Sponsors: Obsidian, Overleaf, Replit, Sourcegraph.
- Collaboration: @codemirror/collab; Yjs via y-codemirror.next.

### Slate
- WYSIWYG framework; React-only editor layer. README: "currently in beta". MIT; ~31.7k stars. Users per Liveblocks: Discord, Grafana, Sanity.io, Slite. Marks are leaf properties (flat) so crossing works. Markdown and math are DIY. Collaboration via slate-yjs.

### Quill 2
- WYSIWYG, Delta (flat ops with attribute maps, so overlap works), no native Markdown, BSD-3-Clause, ~47.4k stars. 2.0 announced by Slab; 2.0.2/2.0.3 releases listed; one comparison article says development "has largely stalled". Notable: Slab. Poor fit for LaTeX and Markdown.

### BlockNote
- Block-based Notion-style editor on Tiptap/ProseMirror; React (Mantine UI); MPL-2.0 with GPL-3.0 xl-* packages (commercial licence otherwise); Markdown import/export "lossy" per its docs; recommends its JSON for storage. ~10.4k stars. Not suitable for Markdown-as-source.

### Editor.js
- Block-based, JSON output, Apache-2.0, ~32.0k stars. Inline tools wrap text; no native Markdown; crossing spans are not representable in its block/inline-tool model (inferred).

### Toast UI Editor
- Markdown mode plus WYSIWYG mode with switching (CommonMark+GFM). MIT, ~18.0k stars, but the repo states "This project is no longer maintained" and is archived. Chart/UML plugins, no math plugin listed. Drop.

## Interaction-paradigm cheat sheet for the Figma work
- Pure WYSIWYG (Tiptap, Lexical, ProseMirror, Slate, Quill): toolbar/bubble menu, formatted text inline; Markdown is an import/export format. Annotations appear as highlighted spans plus margin note cards.
- Source + live preview or hybrid (CodeMirror 6; Milkdown comes close with WYSIWYG-of-Markdown typing shortcuts): user types Markdown; syntax collapses when the cursor leaves; math rendered in place.
- Block-based (BlockNote, Editor.js): slash menu and drag handles; weaker for a long-form prose and crossing spans.
- Split source/preview (CodeMirror + separate renderer): simplest; matches the existing WASM render.preview idea in module-editor-ui.md.

## Recommendation (short)
1. Tiptap (headless, MIT, Vue/React/vanilla) or raw ProseMirror for a WYSIWYG design, using custom marks with ids for annotations and a custom serializer; Milkdown if Markdown fidelity matters more than control.
2. CodeMirror 6 for a source or live-preview design, with annotation spans as decoration ranges.
3. Lexical as the alternative with the best documented shadow-DOM support, accepting the weaker crossing-span model.

## Open points / caveats
- Release dates and npm weekly downloads for most packages were not retrievable (npm and npmtrends fetches failed or lacked data). Star counts come from cached GitHub pages (dates above).
- ProseMirror and CodeMirror GitHub numbers are for archived mirrors after the move to Forgejo and may undercount current interest.
- Shadow DOM claims for Tiptap/Milkdown/CM6 are inferred, not sourced; prototype before committing.
- Mathematics: no engine here provides all-or-nothing math protection for free; implement math as atom nodes/widgets.

## Sources
- https://github.com/ueberdosis/tiptap (stars, MIT; cached 2026-11-07)
- https://tiptap.dev/docs/editor/markdown (Beta Markdown extension)
- https://tiptap.dev/pricing.md (free MIT editor; platform plans)
- https://dev.snyk.io/advisor/npm-package/@tiptap/markdown (downloads, undated)
- https://github.com/facebook/lexical (24.0k stars, MIT, Markdown import/export)
- https://lexical.dev/docs/concepts/shadow-dom (shadow DOM support, requirements)
- https://lexical.dev/docs/packages/lexical-mark (MarkNode, MarkStateExtension)
- https://www.npmjs.com/package/lexical (weekly downloads, undated)
- https://newreleases.io/project/github/meta/lexical/release/v0.54.0 (release listing)
- https://discuss.prosemirror.net/t/prosemirrors-migration-to-forgejo/8974 (move off GitHub, 2026)
- https://discuss.codemirror.net/t/codemirrors-migration-to-forgejo/9706 (CodeMirror move, listed in search)
- https://discuss.prosemirror.net/t/prosemirror-inside-a-shadowroot/2387 (shadow DOM history)
- https://github.com/ProseMirror/prosemirror ; https://github.com/codemirror/dev (archived mirrors)
- https://codemirror.net/ (MIT, markdown, collab, sponsors)
- https://github.com/Milkdown/milkdown ; https://milkdown.dev/docs/guide/why-milkdown
- https://www.npmjs.com/package/@milkdown/plugin-math (deprecated); https://cdn.jsdelivr.net/npm/@milkdown/crepe@7.21.2/src/feature/latex/inline-latex.ts
- https://github.com/ianstormtaylor/slate ; https://github.com/slab/quill ; https://slab.com/blog/announcing-quill-2-0
- https://github.com/TypeCellOS/BlockNote ; https://www.blocknotejs.org/docs/foundations/supported-formats
- https://github.com/codex-team/editor.js ; https://github.com/nhn/tui.editor
- https://liveblocks.io/blog/which-rich-text-editor-framework-should-you-choose-in-2025
- https://dev.to/eddyter/top-10-rich-text-editors-for-developers-in-2026-tested-35f0
