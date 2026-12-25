# Blog module: annotation syntax (design spec)

Status: **Draft 3, approved by the user 2026-12-11 (DEC-15).** Draft 2 was approved earlier the same day. Draft 3 is the amendment agreed in DEC-14 D3, finalized with the DEC-15 answers (image-form citations, references per entry, adjacent APA citations merged). External excerpts are **iteration 2 for editor support; format stable** (DEC-15). Draft 3 covers: anchors (TR6), transclusion embeds (TR1–TR6), citation markers (B4–B6), and the `references` and `excerpts` parts (B1, EX1–EX6), plus the well-known header fields (A7). Composite modules are deferred (DEC-14 D4) and are not covered. Covers REQUIREMENTS §5.2 (B1–B6), §5.2.1 (AN1–AN20), TR1–TR6, EX1–EX6, A7, with P4, M1 and M7. Builds on ARCHITECTURE_NOTES DEC-6, DEC-7, DEC-8, DEC-10 and DEC-14, and on `design/01-system-architecture.md`. No visual design (G6, X3): this spec sets markup and behaviour only. Colours, sizes and layout come from Figma.

**Amended 2026-12-12 (DEC-17)** after spikes S03 and S11: math is pre-rendered by the site build (§3.5), the editor-mapping notes in §4.1, §4.3, §4.6 and §4.7 record what the Tiptap prototype verified, and §7.7 names the anchor attributes `anchor_block` and `anchor_ref`. The source syntax, the reference checker and its cases are unchanged. See "Revision 2026-12-12 (DEC-17)" at the end.

Verification (AN6): a reference checker lives in `design/annotation_ref/`.

```text
python3 -I design/annotation_ref/annref.py test      ->  96/96 cases pass, every AN, rule and draft-3 requirement covered
node design/annotation_ref/browser_check.mjs         ->  74/74 checks pass in headless Chromium (optional):
                                                          focus, narrow screens, JavaScript on and off,
                                                          citation pop-ups, merged APA groups
```

**Backward compatibility.** Every draft-2 file stays valid and means the same thing. Draft 3 only adds token names and atom schemes that draft 2 rejected (E-LEX) or had no meaning for. All 56 draft-2 cases pass unchanged, and draft-2 entries render byte-identically.

## Changelog from draft 2

| § | Change | Source |
|---|---|---|
| §0, §1.2, §4.6, §5.8 | render-core is one WASM artifact, run in wasmtime on the server and in the browser; no native build. The editor converters are `parse-entry`, `serialize-entry` and `render-preview`; draft 2's `page()` is dropped, because page assembly belongs to the site build. | DEC-14 D1; 05 B8 |
| §1.3, §7.6 | Front matter: well-known nullable fields (`id`, `module`, `draft`, `tags`, `series`, `part`, …) with fixed types (E-HEADER-TYPE), plus namespaced module tables. `slug` is derived from the path and no longer meaningful. | A7, DEC-14 D9, 01 §5.1 |
| §1.3, §1.10, §7.4, §7.5 | Two new data parts after `notes`: `references` (TOML form of CSL-JSON) and `excerpts` (TOML form of W3C Web Annotation captures). L2 doesn't run on them. | B1, B4, EX6; 05 B7 |
| §1.4, §1.9, §1.10, §7.1 | Anchors: new L2 tokens `[]{anchor-start=ID}`, `[]{anchor-end=ID}` and `[]{anchor-block=ID}`, with the annotation markers' atom rules (E-MATH, E-CODE, E-ATOM) and a canonical order at shared offsets. | TR6; 01 §3.3; 05 S10 |
| §1.7, §7.2, §7.3 | Reserved image schemes: `![](tx:ENTRY#ANCHOR)` (transclusion), `![](ex:ID)` (excerpt) and `![LOCATOR](cite:KEY)` (citation). They are indivisible atoms; `tx:` and `ex:` are blocks. | TR1–TR6, EX1, B4–B6; 05 S10 |
| §2 | 14 new rules: E-ANCHOR-BLOCK, E-EMBED-INLINE, E-EMBED-SYNTAX, E-EMBED-PART, E-REF-MISSING, E-REF-SYNTAX, E-EX-MISSING, E-EX-SYNTAX, E-EX-MEDIA, E-EX-UNSAFE, E-HEADER-TYPE, W-REF-UNUSED, W-EX-UNUSED, N-CITE. Existing pairing and atom rules now also apply to anchors. | — |
| §3.1 | A range anchor's start is also a segment boundary. Annotation focus sets are unchanged. | TR6 |
| §7.3 | Citation markup (b-numbers or APA in-text), one shared pop-up, the citation list and the bibliography; `cite-popup.js`. | B4–B6; 05 B31 |
| §7.7 | Editor mapping for anchors, embeds, citations and the data parts. | DEC-6 |
| §5, §6.3 | 34 new cases (90 in total) and worked example 3. The browser check covers the citation pop-ups. | AN6 |
| §2, §3.1, §7.3 | **Added at approval:** adjacent APA citations merge into one parenthetical (N-CITE-GROUP), with a precise adjacency rule, the group markup and pop-ups per member. Chicago keeps one b-number each. Four cases (v40–v43; 94 in total) and three browser checks. | DEC-15 |
| §7.5 | External excerpts: **iteration 2 for editor support; format stable.** The `excerpts` part format and its validation stay as specified; fetching, sanitizing, selectors, re-check and the editor UI move to iteration 2. | DEC-15 |
| §5.8 | Golden tests run the single `render-core.wasm`; a determinism test requires byte-identical output in wasmtime and in the browser, and across repeated runs. | DEC-14 D1 |
| §8 | The three draft-3 questions are answered (DEC-15). | DEC-15 |

---

## 0. Decisions at a glance

| # | Decision |
|---|----------|
| D1 | **Layered "standoff" encoding.** A source file is decoded in three layers: envelope (front matter and parts), then annotation tokens, then Markdown with math. Markers are zero-width tokens, removed **before** Markdown parsing, and their positions are mapped onto the content of the parsed document. Markdown never sees a marker, so a marker can't change how bold, links or `$` parse, and a span can cross anything except a formula. |
| D2 | **Markers reuse Pandoc/Djot empty-span attribute syntax**: `[]{ann-start=ID}` and `[]{ann-end=ID}`. One escape token, `[]{ann-esc}`, stands for a literal `[]{`. |
| D3 | **Notes reuse GFM/Pandoc footnote definitions**, `[^ID]: …`, one per line, in a `::: notes` part of the same file. |
| D4 | **Title and subtitle are parts of their own** (`::: title`, `::: subtitle`, in Pandoc/Djot fenced-div form), not front-matter strings. They carry markers and Markdown without a second layer of escaping. TOML front matter holds plain metadata only. |
| D5 | **IDs are stable and opaque; numbers are derived.** Order: title, then subtitle, then body; within a part by start position. On a tie, the shorter span comes first, then ID order (AN17). |
| D6 | **Empty spans are errors.** |
| D9 | **Code is indivisible, like formulas (AN16).** An inline code span and a code block are each one atom: a span covers them whole or not at all, and a marker inside one is E-CODE. |
| D7 | **Rendering splits content into segments.** Each segment carries the set of IDs that cover it (`data-ann="a b"`). A small dependency-free script finds the matching elements with `[data-ann~=ID]` and sets state attributes on them; the Figma CSS styles the dimmed and lit states. Focus dims the title, subtitle and body outside the span; the notes list is never dimmed (AN18). Without a side margin, a number scrolls to its note (AN19). |
| D8 | **Editor:** a Tiptap mark `annotation{id}` with `excludes: ""` and `inclusive: false`. Pictures, display formulas and code blocks carry the same mark as a ProseMirror *node mark*, which is allowed when the parent node permits it (§4.3). An annotation covers a run of inline code whole (§4.5, I5). |
| D11 | **Anchors (TR6)** are author-placed zero-width L2 tokens, either a range (`anchor-start`/`anchor-end`) or a whole block (`anchor-block`). They follow the same atom rules as annotation markers and are independent of annotations. |
| D12 | **Transclusions, excerpts and citations reuse the image atom with reserved schemes** (`tx:`, `ex:`, `cite:`), following 05's S10. This adds no new grammar, and the atoms are indivisible by construction. Images are already forbidden in notes, which gives AN4's "no citations in notes" for free. |
| D13 | **Structured data parts.** `references` (CSL-JSON as TOML) and `excerpts` (W3C Web Annotation captures as TOML) live in the same file after `notes`. A transclusion's fallback copy is **not** stored: it exists only in the build output (TR5, §7.2). Excerpts are iteration 2 for editor support; their format is stable (DEC-15). |
| D10 | **No JavaScript (AN20, M7).** The blog module declares that it requires JavaScript; that declaration triggers the noscript treatment. The entry stays in the HTML, a `<noscript>` notice replaces it only when scripts are off, and the page head carries title, description and preview-image metadata (§3.9). |

**Assumptions**

- **A1 (given, kept):** a span stays inside one of title, subtitle or body. It never crosses between them (E-CROSS-PART).
- **A2:** the Markdown dialect is CommonMark + GFM + dollar math, with **GFM footnotes switched off in title, subtitle and body**: notes live in their own part. The full Markdown profile and its serializer belong to the Markdown spec (DEC-6). This spec needs only the content-atom rules in §1.7.
- **A3:** pictures in the body are block pictures, meaning a paragraph whose only content is one image. render-core still handles an inline image in running text (as an inline atom), but the editor doesn't produce one.
- **A4 (replaced in draft 3):** references are in scope: the `references` part, §7.4.
- **A6 (draft 3):** composite modules are deferred to iteration 2 (DEC-14 D4). IDs (annotation, anchor, capture) stay unique per entry, and composite pages are not covered (05 B32).
- **A5:** one UTF-8 file per entry, generated by the editor (AN5). *Amended by DEC-34 (2026-12-24):* writers can edit the source in the editor's Markdown pane, which shows note markers and citations as tags and inserts them for the writer; nobody has to type marker syntax.

---

## 1. Source syntax

### 1.1 Example

````text
+++
format = "blog-entry/1"
slug = "on-margins"
date = 2026-12-09
+++
::: title
On []{ann-start=t7}margins[]{ann-end=t7}
:::
::: subtitle
Why notes belong []{ann-start=s2}beside the text[]{ann-end=s2}
:::
::: body
Readers skim. A **margin note []{ann-start=k3}lets them** choose how []{ann-start=q9}deep to go[]{ann-end=k3}, and $e^{i\pi}+1=0$ stays whole[]{ann-end=q9}.

[]{ann-start=n5}A second paragraph

[]{ann-start=p4}![A page with notes in the margin](margin.png)[]{ann-end=p4}

ends here[]{ann-end=n5}.
:::
::: notes
[^t7]: From Latin *margo*, "edge".
[^s2]: Tufte popularised this layout.
[^k3]: Starts inside **bold** and ends after it.
[^q9]: Crosses note 3 and covers $e^{i\pi}+1=0$ whole.
[^n5]: Runs across a picture into the next paragraph.
[^p4]: Covers the picture only.
:::
````

What this shows:

- `k3` starts inside bold and ends after it (AN2).
- `q9` crosses `k3` (A starts, B starts, A ends, B ends) and covers a formula whole (AN8).
- `n5` crosses blocks and contains `p4`, which covers a picture (AN13).
- Numbers: t7=1, s2=2, k3=3, q9=4, n5=5, p4=6. The numbers appear in the text as …3 …4 …6 …5 (AN14).

The file is `design/annotation_ref/examples/ex1-on-margins.md`. §6 walks it end to end.

### 1.2 Layers and pipeline

**Decoding** (render-core: one WASM artifact, run in wasmtime by the site build and in the browser by the editor; DEC-8, DEC-14 D1):

1. **Normalise.** Drop a UTF-8 BOM and replace CRLF with LF.
2. **Envelope (L1).** Split off the front matter and the parts, and unescape the content lines (§1.6).
3. **Annotation tokens (L2).** For each of title, subtitle, body and notes, scan for `[]{`. Remove each marker (annotation markers and, since draft 3, anchors) and record its offset in the part's **clean text**. Replace `[]{ann-esc}` with `[]{`. The data parts `references` and `excerpts` are not lexed (§7.4, §7.5).
4. **Markdown and math (L3).** Parse each part's clean text: title and subtitle as one paragraph of inline content, the body as blocks, notes by the notes grammar. This yields **content atoms** with byte ranges in the clean text (§1.7). Images with the reserved schemes `cite:`, `tx:` and `ex:` become citation, transclusion and excerpt atoms (§7.2, §7.3, §7.5). The data parts are parsed as TOML.
5. **Positions.** Map each marker offset to a gap between atoms, or reject it (E-MATH, E-ATOM). Then pair the markers, validate (§2), number them, and build segments (§3).

**Encoding** (the serializer) is the exact inverse, with one canonical choice wherever several encodings exist (§1.9).

**Annotation independence.** Removing every token from a part gives exactly the Markdown that part would have without annotations. So adding or removing an annotation never changes the clean text; it only inserts or deletes tokens. All Markdown rules, including emphasis flanking and the `$` rules, see clean text only.

### 1.3 Envelope (front matter, title, subtitle, body, notes)

- **Front matter** is optional and TOML. It opens with a first line `+++` and closes at the next line that is exactly `+++`, so it must not contain such a line. Invalid TOML is E-ENV. It holds plain metadata only: `format = "blog-entry/1"` (the format version), tags and so on. The keys `date`, `updated`, `description`, `image`, `image_alt` and `lang` feed the page head (§3.9). Draft 3 fixes the types of the well-known fields and adds namespaced module tables (§7.6). *Amended by DEC-20 (2026-12-13): the front matter is TOML 1.1, as the editor reads it; the reference checker's `tomllib` reads TOML 1.0, so the conformance cases stay within what both versions accept. The editor keeps the front matter as written, and its typed header is a parsed view.*
- **Parts** use the fenced-div form. Each opens with a line that is exactly `::: NAME` and closes with a line that is exactly `:::`. The order is fixed: `title` (required), `subtitle` (optional), `body` (required), `notes` (optional, but present whenever a span exists, because every span needs a note), then since draft 3 `references` and `excerpts` (both optional, §7.4, §7.5). Blank lines between parts are ignored. Any other part name is E-ENV. *Amended by DEC-21 (2026-12-13): any whitespace-only line counts as blank there (Python's `str.isspace()`), as the reference checker reads it.*
- **Title and subtitle** are each one paragraph of Markdown inline content: no blank lines, and one line in canonical form. They can contain emphasis, code, links and inline math. An empty subtitle is the same as no subtitle, and the canonical form omits it. Whether the title may be empty is for the blog module's publish checks, not this layer. *Amended by DEC-21 (2026-12-13), following the reference checker:* block syntax in a title or subtitle (`# x`, a list marker, `>`) is literal text, and only an inner blank line is E-ENV. A whitespace-only subtitle is absent, and a lone CR in a title is a line break.
- **Why not front matter for title and subtitle?** They need markers, Markdown and LaTeX. Inside a TOML string they would need a second escaping layer (`"$\\alpha$"`), their spans would use different coordinates from the body's, and render-core would need a second parsing path. As parts, title, subtitle and body share one pipeline; only the block parser differs.

### 1.4 Annotation markers

- `[]{ann-start=ID}` opens a span and `[]{ann-end=ID}` closes it. Both are zero-width, and the shared ID ties them together. Because the two ends are separate tokens, spans can nest, cross and overlap freely (AN2). Nothing in the syntax is tree-shaped.
- **ID syntax:** `[a-z][a-z0-9-]{0,31}`.
  - Lowercase only, so GFM's case-insensitive footnote labels can't collide.
  - Safe as an HTML `id` suffix and as a CSS `~=` token.
  - Opaque and stable: never derived from a number and never renumbered.
  - The editor mints new IDs (suggested: a letter followed by 5 random base-36 characters, redrawn on collision) and keeps them through edits, so git diffs stay small.
- **Borrowed form, own semantics.** The surface form is Pandoc's and Djot's empty bracketed span with a `key=value` attribute. The difference: L2 runs before Markdown, so markers are recognised at any position in a part. A marker inside a formula, an inline code span or a code block is therefore seen, and rejected (E-MATH for AN8, E-CODE for AN16), rather than silently read as literal text.
- **Placement.** A marker's effective position is the gap its offset maps to (§1.7). The canonical placement is in §1.9.
- **Anchors (draft 3).** `[]{anchor-start=ID}`, `[]{anchor-end=ID}` and `[]{anchor-block=ID}` share this token form and these placement rules; §7.1 has the details.

### 1.5 Notes part

```text
[^ID]: inline content
```

- **Lines.** One definition per line. Blank lines are ignored; any other line is E-NOTE-SYNTAX. Note IDs follow the marker ID syntax.
- **Allowed content (AN4).** Markdown inlines limited to:
  - emphasis `*…*` or `_…_`, and strong `**…**`;
  - code spans;
  - inline links `[text](url)`;
  - inline math `$…$`;
  - backslash escapes and entity references.
- **Not allowed (E-NOTE-CONTENT).** Images (including the draft-3 `cite:`, `tx:` and `ex:` atoms, so notes can't cite: AN4), raw HTML, display math, line breaks, reference-style links, autolinks (the editor writes every link as an inline link), footnote references and strikethrough.
- **Markers and escapes.** A marker inside the notes part is E-NOTE-MARKER: annotations don't nest into notes. `[]{ann-esc}` works as usual.
- **Order and empty notes.** The order of definitions carries no meaning; the canonical form uses number order. An empty note is allowed but raises W-NOTE-EMPTY.

### 1.6 Escaping and collisions

There are two escapes, and both are undone before Markdown runs:

| Layer | Literal content | Written as | Undone by |
|---|---|---|---|
| L1 envelope | a content line that starts, in column 0, with k ≥ 0 backslashes followed by `:::` | the same line with k+1 leading backslashes | envelope reader (drops one) |
| L2 annotation | `[]{`, anywhere | `[]{ann-esc}` | token lexer |

Both escapes apply everywhere in a part, including inside code blocks and code spans, because they are gone before Markdown sees the text. Markdown's own backslash escapes pass through untouched: `\$` stays `\$` in the clean text and means a literal dollar to the math tokenizer. The C++ lambda `[]{ return 1; }` in a code block is written `[]{ann-esc} return 1; }` (case v17). The data parts are not lexed, so only the L1 escape applies to them; their own escaping is TOML's.

**Collision analysis**

- **CommonMark/GFM.** Markers never reach the Markdown parser. In particular, a marker can't join a preceding `[text]` into a collapsed reference link `[text][]`, and a marker next to `*` or `_` can't change left- or right-flanking, because flanking is computed on clean text. GFM's `[^x]` is switched off in title, subtitle and body (it is literal text there) and has meaning only in the notes part. *DEC-21 (2026-12-13): a line `[^a]: …` there is literal text too, never a definition.*
- **`$` and `$$`.** Markers contain no `$`. Math is tokenised on clean text, so a marker can neither create nor break a formula: `[]{ann-start=a}$30` has the clean text `$30`, which is not math (v19). A marker whose offset falls inside a formula is E-MATH, including one between the two characters of a `$$` delimiter (e20).
- **Code.** Markers are recognised inside code too, so a marker in a code span or code block is E-CODE (e21, e22), including one between the backticks of a delimiter (e23). Literal `[]{` and `:::` lines inside code still use the two escapes; both are removed before Markdown sees the code (v17).
- **`:::` and `+++`** are not CommonMark syntax. In tools other than ours, such as GitHub's file preview, they show as plain paragraphs and markers show as literal text. That is harmless.
- **Pandoc** (with `fenced_divs`, `bracketed_spans` and `footnotes`) reads the parts as divs, the markers as empty spans and the notes as unused footnote definitions, so the file degrades gracefully. Nothing relies on this: Pandoc treats markers inside code and math as literal text, and it doesn't read TOML `+++` front matter.
- **Hand edits.** A line that contains only markers becomes an empty line in the clean text, which is a paragraph break. The editor never writes such a line.

### 1.7 Content atoms, gaps and positions

**Content atoms**, in document order, per part:

- Each character of literal text in paragraphs, headings, list items and table cells. A backslash escape (`\*`) or an entity or character reference (`&amp;`) is one atom covering its whole sequence.
- Each soft or hard line break: one atom. *Amended by DEC-21 (2026-12-13), following the reference checker:* a backslash before a line end is a text atom `\` followed by a soft break, and a line end after two spaces is a soft break whose spaces are syntax. *DEC-23 (2026-12-14):* in link text, a `\` and a line end right after an emphasis delimiter (`[*\` then a new line) is a hard break, as CommonMark reads it; pulldown-cmark reports it as text, and render-core follows CommonMark.
- Each formula, inline `$…$` or display `$$…$$`: one atom, delimiters included.
- Each inline code span: one atom, backticks included (AN16).
- Each code block: one block atom. For a fenced block it runs from the first character of the opening fence line to the end of the closing fence line; for an indented block, from its first to its last content character (AN16).
- Each image `![alt](src)`: one atom covering the whole construct. Draft 3 gives three destination schemes a meaning (§7): `cite:` makes a **citation atom** (always inline), and `tx:` and `ex:` make **transclusion** and **excerpt atoms**, which must be alone in their paragraph and are then block atoms. *DEC-21 (2026-12-13): the scheme is read from the destination as written (case-sensitive); a reference-style image uses its resolved destination.*
  - A paragraph whose only atom is an image is a **picture block**.
  - A paragraph whose only atom is a display formula is a **display-math block**.
- Each raw HTML tag or autolink: one atom.
- Each thematic break (`---`): one block atom.

Everything else is **syntax**: emphasis delimiters, link brackets, destinations and titles, heading `#`s, list markers, block-quote `>`s, table pipes and delimiter rows, indentation, blank lines, and the whitespace CommonMark strips at line ends.

**Gaps and spans**

- A part with n atoms has gaps 0…n. Gap k sits just before atom k.
- A marker at clean offset o maps to gap g(o), the number of atoms whose range ends at or before o. The exception: if some atom has start < o < end, the marker is E-MATH when that atom is a formula, E-CODE when it is a code span or code block, and E-ATOM otherwise.
- A marker inside syntax maps to the gap at that point. So `[]{ann-start=a}**bold**` and `**[]{ann-start=a}bold**` give the same span; only the second is canonical (v20).
- A **span** is the half-open gap interval [gs, ge). It covers atoms gs … ge−1. Atom gs is its **first atom** and atom ge−1 its **last atom**.

Block boundaries are not atoms. A span that ends at the end of a paragraph and one that ends at the start of the next paragraph cover the same atoms. The number goes after the last atom, so it appears at the end of the first paragraph.

### 1.8 Math tokens (AN8)

These rules apply to clean text outside code spans and code blocks. They are Pandoc's `tex_math_dollars` rules; render-core implements them and the checker mirrors them.

- `\$` is a literal dollar.
- `$$` opens display math, which ends at the next `$$` in the same paragraph. It may span lines but not a blank line, and its content must not be empty.
- A single `$` opens inline math only if the next character is not whitespace. It closes at the next `$` that has a non-space character before it and no digit after it; backslash escapes inside are skipped. Otherwise the `$` is a literal character, so `$20 and $30` contains no math.
- The formula atom is the whole token, delimiters included.
- *Amended by DEC-21 (2026-12-13), following the reference checker:*
  - "whitespace" and "digit" are Python's `str.isspace()` and `str.isdigit()`, so `$y$²` is not math and a no-break space is whitespace;
  - whitespace counts as content, so `$$ $$` is math;
  - math can't start inside a code span or code block, raw HTML, an autolink, or an image or link destination; link text is its own container;
  - render-core hides only a formula's interior from the Markdown parser, so the `$` delimiters stay visible to emphasis flanking: `a*$x$*b` keeps its `*`s literal.
- *Amended by DEC-23 (2026-12-14):*
  - the mask keeps backticks, and a backslash right before one, visible to the parser's second pass (S13 decision 1), so both passes agree on code spans and fences: a line such as ```` ```$`$x ```` stays a paragraph in both;
  - a formula, code span, image alt text or raw HTML that runs over several lines inside a block quote or list item leaves out each line's container prefix (the `>` or the item's indentation), as Pandoc reads it. At the top level such text stays verbatim, as in the reference checker.

Tiptap's own Markdown tokenizers use different patterns (inline math: `/^\$([^$]+)\$(?!\$)/`). That is one more reason loading and saving must go through render-core (DEC-8). The Markdown serializer must write each formula so that it tokenises back to the same atom; for example, it must never write `$x$` immediately followed by a digit.

### 1.9 Canonical form

The serializer writes exactly one form, and the editor only ever writes that form (round trip, §4.7).

1. UTF-8, no BOM, LF line endings, a final LF. The front matter is copied verbatim. Parts come in order with no blank lines between them. The subtitle is omitted when empty; the notes part is omitted when there are no notes.
2. A start marker goes immediately before the first byte of the span's first atom. An end marker goes immediately after the last byte of its last atom. So `**[]{ann-start=a}bold**` sits inside the delimiters, while indivisible atoms are wrapped whole: `[]{ann-start=p4}![…](…)[]{ann-end=p4}`, ``[]{ann-start=a}`foo(bar)`[]{ann-end=a}``, and for a code block a start marker before the opening fence and an end marker after the closing fence (v25).
3. When several markers share one offset, the order is: annotation ends (ascending number), anchor ends (by ID), block anchors (by ID), anchor starts (by ID), annotation starts (ascending number). Without anchors this is draft 2's rule: ends first, then starts (`left[]{ann-end=a}[]{ann-start=b}right`). An anchor therefore encloses an annotation with the same extent (v30).
4. A block anchor goes at the block's start offset (§7.1), for example before the `#` of a heading or the opening fence of a code block.
5. Notes: one line each, `[^ID]: content`, in number order, with the content trimmed.
6. The §1.6 escapes are applied after the markers are inserted.
7. The data parts are written back verbatim. render-core never rewrites them; the editor's reference and excerpt forms write them in the canonical TOML form of §7.4.

A valid but non-canonical source is accepted with W-NONCANON. It renders byte-identically to its canonical form and becomes canonical at the next save (v11, v20).

*Amended by DEC-23 (2026-12-14).* The Markdown spellings, settled in phase 08 and listed in full in `docs/dev/entry-model.md`: `*em*`, `**strong**`, `~~strike~~`, the shortest code-span fence, ```` ``` ```` fences, ATX headings, `-` and `N.` lists, `>` quotes, `---` rules, GFM tables, inline links and images, raw HTML verbatim, one blank line between blocks, and escapes only where reading the block back shows a character would be syntax. W-NONCANON also flags other spellings. Where a spelling can't read back the same, the writer uses these instead:

- a setext heading for a heading that holds a line feed (a hard break, or one inside a formula, alt text, raw HTML or a link title); a soft break in a heading reads and renders as a space;
- `___` for a rule right after a bullet marker, or right under a paragraph in a tight list item;
- markers that alternate (`-`/`*`, `.`/`)`) for lists of one kind in a row; a run of lists that starts a `-` item's content starts with `*`, since `- - -` is a rule;
- in a tight list item, a blank line after a block quote before another quote, after a table before another table, and after an HTML block that only a blank line ends;
- a `~~~` fence when the info string holds a backtick, with the info string's escapes kept;
- entities for a backtick and a leading space, and `\|` for every `|` in a table cell. Where escaping can't help, the writer tries lazy lines for a formula over several lines in a container, then longer code-span fences, and writes an inline formula whose closing `$` would start a quote line after a bare `>`.

A model the writer can't write so that it reads back the same is refused with E-MODEL (§2).

### 1.10 Formal grammar (PEG)

`<-` is ordered choice PEG notation. `!e` is a negative lookahead and `.` matches any character.

```peg
# ---- Layer 1: envelope. Input: file without BOM, CRLF -> LF, ending in LF. ----
Entry        <- FrontMatter? Blanks Title Blanks Subtitle? Blanks Body Blanks Notes? Blanks
                References? Blanks Excerpts? Blanks !.                  # References, Excerpts: draft 3
FrontMatter  <- '+++' NL (!('+++' NL) Line)* '+++' NL
Title        <- '::: title'    NL Content* Close
Subtitle     <- '::: subtitle' NL Content* Close
Body         <- '::: body'     NL Content* Close
Notes        <- '::: notes'    NL Content* Close
References   <- '::: references' NL Content* Close  # TOML, §7.4; not lexed by L2
Excerpts     <- '::: excerpts' NL Content* Close    # TOML, §7.5; not lexed by L2
Close        <- ':::' NL
Content      <- !Close !Open Line                 # then apply Unescape
Open         <- '::: ' ('title' / 'subtitle' / 'body' / 'notes' / 'references' / 'excerpts') NL
Blanks       <- ([ \t]* NL)*
# DEC-21: any whitespace-only line also counts (Python str.isspace), as the checker reads it.
Line         <- (!NL .)* NL
NL           <- '\n'
# Unescape: a Content line matching  '\'+ ':::'  loses its first '\'.
# A part's text is the concatenation of its unescaped Content lines.

# ---- Layer 2: annotation tokens. Input: the text of title, subtitle, body or notes. ----
PartText     <- (Token / Plain)* !.
Token        <- Start / End / AnchorStart / AnchorEnd / AnchorBlock / Esc / BadToken
Start        <- '[]{ann-start=' Id '}'            # zero-width; records (start, Id, clean offset)
End          <- '[]{ann-end=' Id '}'              # zero-width; records (end, Id, clean offset)
AnchorStart  <- '[]{anchor-start=' Id '}'         # draft 3, §7.1
AnchorEnd    <- '[]{anchor-end=' Id '}'
AnchorBlock  <- '[]{anchor-block=' Id '}'
Esc          <- '[]{ann-esc}'                     # emits the three characters "[]{"
BadToken     <- '[]{'                             # any other '[]{': E-LEX
Plain        <- !'[]{' .                          # copied to the clean text
Id           <- [a-z] [a-z0-9-]*                  # at most 32 characters in total

# ---- Notes part. Input: the notes part's clean text. ----
NotesText    <- (NoteDef / BlankLine / BadLine)* !.
NoteDef      <- '[^' Id ']:' ([ \t]+ NoteInline)? [ \t]* NL
NoteInline   <- (!NL .)+                          # Markdown inlines, profile §1.5
BlankLine    <- [ \t]* NL
BadLine      <- Line                              # E-NOTE-SYNTAX

# ---- Draft 3: destinations of image atoms with reserved schemes (L3, §7). ----
CiteDest     <- 'cite:' RefKey                    # alt text = optional locator
TxDest       <- 'tx:' EntryId '#' Id              # alt text must be empty
ExDest       <- 'ex:' Id                          # alt text must be empty
RefKey       <- [A-Za-z0-9] [A-Za-z0-9_-]*        # at most 64 characters; a bare TOML key
EntryId      <- [a-z0-9] [a-z0-9-]*               # at most 64 characters (01 §5.1 entry IDs)
# An image whose destination starts with cite:, tx: or ex: but doesn't match is E-EMBED-SYNTAX.
```

Layer 3 is CommonMark + GFM + the math tokens of §1.8, run on the clean text. Positions and validity are then defined by §1.7 and §2. The checker implements L1, L2 and the notes grammar exactly, plus enough of L3 to locate every atom (§5.7).

---

## 2. Validation rules

render-core runs these on every parse and every serialize. `E-` codes are **errors**: rendering and publishing stop, and the editor opens its raw-source fallback with the diagnostics. `W-` codes are **warnings**. render-core reports every error it finds; the one exception is E-ENV, which stops at the first. *DEC-21 (2026-12-13): a missing title and a missing body are both reported.*

| Code | Rule | Req. | Minimal error case | Cases |
|---|---|---|---|---|
| E-ENV | Title and body parts present; parts in order and closed; no unknown part names; title and subtitle are single paragraphs; front matter is valid TOML. | B1 | `::: body` … before `::: title`; `format = blog-entry/1` | e17, e19, e24 |
| E-LEX | Every `[]{` starts a valid token, and every ID matches `[a-z][a-z0-9-]{0,31}`. | — | `[]{ann-start=A1}` | e14 |
| E-UNMATCHED-START | **Matched pairs:** every start marker has an end marker with the same ID… | AN15 | `[]{ann-start=a}never closed.` | e06 |
| E-UNMATCHED-END | …and every end marker has a start marker. | AN15 | `closed[]{ann-end=a}.` | e07 |
| E-END-BEFORE-START | A start marker comes before its end marker. | — | `[]{ann-end=a}x[]{ann-start=a}` | e08 |
| E-DUP-ID | **Unique IDs:** an ID has at most one start and one end marker. This is also AN15: one span per note. | AN15 | `[]{ann-start=a}one[]{ann-end=a} and []{ann-start=a}two[]{ann-end=a}` | e05 |
| E-CROSS-PART | Both markers of an ID are in the same part: **spans don't cross title, subtitle and body** (A1). | A1 | title `T []{ann-start=a}x`, body `y[]{ann-end=a}` | e09, m03 |
| E-MATH | **No boundary inside math.** No marker offset falls inside a formula, including between the characters of a delimiter. | AN8 | `$a = b[]{ann-end=a} + d$` | e01, e02, e20 |
| E-CODE | **No boundary inside code.** No marker offset falls inside an inline code span or a code block, including between the backticks of a delimiter. | AN16 | ``Call `foo([]{ann-start=a}bar)` now``; an end marker on a line inside a fenced block | e21, e22, e23 |
| E-ATOM | No marker offset falls inside any other atom: an image construct, an escape, an entity, an HTML tag or an autolink. Pictures are covered whole. | AN1 | `![A []{ann-start=a}cat](cat.png)` | e13 |
| E-EMPTY | **Empty spans are not allowed:** a span covers at least one atom. | AN10 | `x []{ann-start=a}[]{ann-end=a}y`; also a span that covers only a blank line | e10, e11 |
| E-NOTE-MISSING | **One-to-one:** every span ID has a note definition… | AN7 | span `a` with no `[^a]` | e03 |
| E-NOTE-ORPHAN | …and every note definition has a span. | AN7 | `[^z]: …` with no span `z` | e04 |
| E-NOTE-DUP | Note IDs are unique. | AN15 | `[^a]:` defined twice | e15 |
| E-NOTE-SYNTAX | The notes part contains only definitions and blank lines. | — | `stray text` | e18 |
| E-NOTE-MARKER | No markers in the notes part. | AN4 | `[^a]: x []{ann-start=b}y[]{ann-end=b}` | e12 |
| E-NOTE-CONTENT | Note content is limited to the AN4 constructs (§1.5). | AN4 | `[^a]: ![x](x.png)` | e16 |
| E-DISCONTIGUOUS | *Serializer input only.* Each ID covers one contiguous range of atoms. Source can't express this (it would be E-DUP-ID); the rule guards the editor-to-source direction. | AN15 | model where `a` covers atoms 0–2 and 8–12 | m02 |
| W-NONCANON | Valid, but not in canonical form (§1.9). It renders the same and is normalised at the next save. | AN5 | markers outside `**…**`; start markers out of order at a tie | v11, v20 |
| W-NOTE-EMPTY | A note has no content. | AN4 | `[^a]:` | v23 |
| E-ANCHOR-BLOCK | *(Draft 3)* A block anchor sits exactly at the start offset of a block (§7.1). | TR6 | `Some []{anchor-block=x}text.` | e28 |
| E-EMBED-INLINE | *(Draft 3)* A `tx:` or `ex:` atom is alone in its paragraph. | TR4, EX1 | `See ![](tx:…#margins) here.` | e33 |
| E-EMBED-SYNTAX | *(Draft 3)* A reserved-scheme destination matches §1.10 (`cite:KEY`, `tx:ENTRY#ANCHOR`, `ex:ID`); `tx:` and `ex:` have empty alt text. | TR4, B5 | `![](tx:01jfz…)` (no anchor); `![](cite:Smith!)` | e34, e40 |
| E-EMBED-PART | *(Draft 3)* Citation, transclusion and excerpt atoms appear only in the body. | B5 | `::: title` with `![](cite:smith2020)` | e35, e38 |
| E-REF-MISSING | *(Draft 3)* Every cited key and every excerpt's `ref` exists in the `references` part. | B1, EX1 | `![](cite:nobody2000)` | e36, e44 |
| E-REF-SYNTAX | *(Draft 3)* `references` is valid TOML; each key matches `RefKey` and holds a table with a CSL `type`. | B1, B4 | `[smith2020]` without `type` | e39 |
| E-EX-MISSING | *(Draft 3)* Every `ex:` atom names a capture in the `excerpts` part. | EX1 | `![](ex:nope)` | e41 |
| E-EX-SYNTAX | *(Draft 3)* `excerpts` is valid TOML; each capture has `ref`, `source` (http/https), `captured`, `html` and `selector.quote.exact`, and valid `media` items. | EX6 | capture without `captured` | e45 |
| E-EX-MEDIA | *(Draft 3)* Every `img`, `video`, `audio` or `source` in a capture's HTML has a `copy` or `omit` choice. | EX4 | an `<img>` with no `media` item | e42 |
| E-EX-UNSAFE | *(Draft 3)* A capture's stored HTML is already sanitized: no `script`, `style`, `iframe`, `object`, `embed`, `form`, `on*=` or `javascript:`. render-core requires it to be unchanged by the excerpt sanitizer profile; the checker approximates that with this deny list. | EX4, SEC5 | `<p onclick="…">` | e43 |
| E-HEADER-TYPE | *(Draft 3)* Well-known header fields have their fixed types (§7.6). | A7 | `part = "two"` | e46 |
| W-REF-UNUSED | *(Draft 3)* Warning: a reference is neither cited nor an excerpt's source. | B1 | an extra `[doe2021]` | v35 |
| W-EX-UNUSED | *(Draft 3)* Warning: a capture is stored but not placed in the body. | EX3 | `[q2]` with no `![](ex:q2)` | v37 |

**Formula budget (DEC-17; limits by DEC-21, 2026-12-13).** render-core also reports **E-MATH-BUDGET**, an error, for a formula whose TeX source (without delimiters) is longer than 8,192 bytes or nests deeper than 64 levels. Nesting counts `{…}` groups, `\left…\right` and `\begin…\end` pairs; escaped braces and `%` comments don't count. The reference checker doesn't model it; render-core's own tests cover it (§5.7).

**Entry budget and model refusals (DEC-23, 2026-12-14).** render-core also reports two errors the reference checker doesn't model:

- **E-BUDGET** (04 M9): an entry source over 1 MiB, more than 1,000 annotations or more than 1,000 anchors, or block or inline nesting deeper than 32 levels. The envelope is read before the size check, so a malformed or wrongly typed oversized entry still fails the publish view closed (04 M12(a)); the editor calls refuse an oversized source without reading it. *Amended by DEC-24 (2026-12-14): 1 MiB, down from 4 MiB. At 4 MiB, the Markdown parser's first pass and the per-line structures could exhaust render-core's 256 MiB memory budget on one entry of dense markup before any element was counted, so no cap on elements could prevent it; at 1 MiB every dense pattern measured fits.* *Amended by the DEC-24 follow-up (2026-12-15): also a body whose tables could hold more than 262,144 (2^18) cells. A table's cells are its columns times its rows, not bounded by its bytes: the parser pads every short row to the delimiter row's columns and takes a line without pipes as a row, so six padded tables of 49 KiB exhausted the memory budget at the site's load. The count is an upper bound taken before the body is parsed: for each run of lines between blank lines, the widest delimiter-like line's columns times the run's lines (render-core only, as for every budget: the reference checker checks none).* *Amended by DEC-27 (2026-12-17): also more than 250 references (an entry's, or a module's `refs`, valid or not), or more than 500 citations in the body or 100 in one group of adjacent citations, counted before any is formatted.*
- **E-MODEL** (RT4, §4.7): `serialize-entry` refuses a model it can't write so that the file reads back to the same model, and `parse-entry` refuses a valid entry the writer couldn't save, so the editor shows the raw source. Cases: a span or anchor that ends inside a hard break where moving it past the break changes the numbering, and an empty link whose removal leaves a line break that can't be written (§4.6).

**Draft 3: anchors under the existing rules.** The pairing rules (E-UNMATCHED-START, E-UNMATCHED-END, E-END-BEFORE-START, E-DUP-ID, E-CROSS-PART, E-EMPTY) and the atom rules (E-MATH, E-CODE, E-ATOM) also apply to anchors. Anchor IDs form their own namespace, separate from annotation IDs, and an anchor marker in the notes part is E-NOTE-MARKER. Cases e25–e32.

**Empty spans: not allowed.** An empty span has nothing to keep bright (AN10 and AN11 would have no effect). Its "end", where the number goes, would be the same gap as its start. And it can't exist in the editor, because ProseMirror marks live on content (§4.5, I3).

**Derivation rules** (not errors):

- **N-ORDER (AN3).** Annotations are numbered 1…n by the key (part rank, gs, ge, ID), where the part ranks are title 0, subtitle 1, body 2, and IDs compare in byte order. One sequence per entry (v10).
- **N-TIE (deterministic tie-breaking, AN17).** When spans start at the same gap, the one that **ends first gets the lower number**. Spans with identical extents are ordered by ID.
  - *Effect on numbering:* at a tie, the number that appears first in the text also has the lower number. v11 reads `alpha[1] beta[2]`, not `alpha[2] beta[1]`. Out-of-order numbers then arise only from nesting with different starts (AN14: v03, v13, v24).
  - Ties never depend on the order of markers in the source: v11 writes them in the "wrong" order and gets the same numbers.
- **N-MARKER (AN14).** The number for annotation X goes immediately after X's last atom, inside the innermost element that contains that atom. Several numbers after the same atom appear in ascending order (v12: `hello[1][2]`).
- **N-META (AN20).** Page-head metadata is derived from the entry as set out in §3.9 (v24, v26, v27).
- **N-CITE-GROUP (B6, DEC-15).** Adjacent citations (§7.3) form a group. In APA a group renders as one parenthetical; in Chicago nothing changes. Grouping doesn't depend on the style, so segments and focus sets are the same in both (v40–v43).
- **N-CITE (B5, draft 3).** Citations are numbered b1, b2, … in body order, separately from annotation numbers. A citation with the same key and the same locator (after collapsing spaces) reuses its b-number; a new locator gets a new number. The first b-number of a source uses the full note, and later ones use the short note (v32, v33, v39). §7.3.

---

## 3. Rendering model (HTML emitted by render-core)

### 3.1 Segments

For each part, render-core walks the atoms. A **segment** is a maximal run of consecutive text atoms that share the same block, the same inline element path (the particular `strong`, `em` and link instances) and the same **cover set** (the IDs covering them). Each non-text atom (formula, inline code span, code block, image, HTML, and since draft 3 citation, transclusion and excerpt atoms) is a segment on its own. A group of adjacent citations (§7.3, DEC-15) is one segment, including the whitespace between its members.

Invariants, all checked by the reference checker on every valid case:

- Segments partition the atoms.
- The cover set is constant within a segment.
- Every annotation boundary and every element boundary is also a segment boundary. Since draft 3, so is the start of a range anchor (§7.1). This adds a boundary but never changes which atoms an annotation lights.
- **For each X, the segments whose cover set contains X are exactly X's atoms.** This is AN12: a part shared with another annotation is in both annotations' sets; a part of an overlapping annotation outside X is in neither.

An entry with at least one annotation uses the markup below. An entry without annotations renders plain HTML, with no segment wrappers and no focus script; it still gets the page head and the noscript treatment of §3.9.

### 3.2 Markup

| Thing | Markup |
|---|---|
| Entry root | `<article class="ann-entry" data-ann-entry data-requires-js>`. The script adds `data-ann-focus="ID"` while an annotation is focused. `data-requires-js` is the noscript hook (§3.9). |
| Title, subtitle | `<header>` containing `<h1 class="entry-title" data-ann-in="…">` and `<p class="entry-subtitle" data-ann-in="…">` |
| Every block container | Every block element: `p`, `h2`–`h6`, `ul`/`ol`, `li`, `blockquote`, `table`/`tr`/`td` and `div.ann-blk`. Each carries `data-ann-in`: the space-separated union of the IDs covering any segment inside it. The attribute is present even when empty, so the CSS can address "every block". |
| Text segment | `<span class="ann-seg" data-ann="ID ID">text</span>`, with IDs in number order. `data-ann` is omitted when the segment is uncovered. |
| Inline formula | `<span class="ann-seg" data-ann="…"><span class="math math-inline">TeX</span></span>` |
| Inline code | `<span class="ann-seg" data-ann="…"><code>text</code></span>`: always a segment of its own, never split (AN16). |
| Code block | `<div class="ann-blk" data-ann-in="…"><pre class="ann-seg" data-ann="…"><code>text</code></pre>NUMBERS</div>`: one segment, never split (AN16). |
| Display formula | `<div class="ann-blk" data-ann-in="…"><div class="ann-seg" data-ann="…"><div class="math math-display">TeX</div></div>NUMBERS</div>` |
| Picture | `<div class="ann-blk" data-ann-in="…"><figure class="ann-seg" data-ann="…"><img src alt></figure>NUMBERS</div>`. A caption, if any, goes inside the `figure`, so it is covered with the picture. |
| Number (one per annotation) | `<sup class="ann-mark"><a class="ann-ref" id="ann-ref-ID" href="#ann-note-ID" data-ann-ref="ID" role="doc-noteref" aria-label="Note N" aria-describedby="ann-note-ID_body">N</a></sup>` |
| Note list | `<aside class="ann-notes" aria-label="Notes"><ol>`, then one `<li class="ann-note" id="ann-note-ID" data-ann-note="ID">` per note, in number order. The script adds `data-ann-active` to the focused note. Each `li` contains `<button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note N: highlight annotated text">N</button>`, `<span class="ann-note-body" id="ann-note-ID_body">rich text</span>`, `<span class="ann-sr-only">Annotates: “excerpt”</span>` and `<a class="ann-backref" href="#ann-ref-ID" aria-label="Back to note N in the text">↩</a>`. |

*Amended by DEC-23 (2026-12-14):* a note's body is `ann-note-ID_body`; it was `ann-note-ID-body`, which equals the item id `ann-note-ID` of a note whose ID ends in `-body` (`x` and `x-body`), so one page could hold two equal ids. `_` can't occur in an ID, so the two never meet (v44). Heading levels: `#` renders as `h2`, each further `#` one level lower, and `#####` and `######` both as `h6`, since the title is the page's `h1`.

- **Well-formed nesting.** Inline formatting elements (`strong`, `em`, `a`) are emitted around segments. Because segments split at element boundaries, each segment sits inside exactly one element path, and the HTML stays well-formed however spans cross formatting. In §6, `k3` is cut into `<strong>…lets them</strong>` plus `choose how` and `deep to go`.
- **DOM order: header, body, notes.** Linear reading (screen readers, no CSS, reader modes) gets the text and then the notes. Putting the notes in the side margin (AN7, AN9) is CSS from Figma. Numbers and notes are cross-linked by `id`, so a layout can align each note with its number without changing the markup.
- **Placeholder copy.** "Note N", "highlight annotated text", "Annotates:" and "↩" are placeholders for content design.
- **Draft-3 markup.** Anchors, transclusions, excerpts, citation markers, the citation list, the bibliography and the citation pop-up are specified in §7.1–§7.5.
- **Excerpt.** The excerpt is the plain text of the span: formulas as TeX, code as its text, pictures as their alt text. Spans longer than 12 words are cut to the first 5 and last 5 words with "…" between.

### 3.3 Spans that cross blocks (AN13)

No element ever crosses a block boundary. A span across blocks is simply segments in several blocks carrying the same ID in `data-ann`, and each block lists the ID in `data-ann-in`. Whole blocks inside a span (a paragraph, a picture, a display formula, a code block) are covered segment by segment; a picture, a display formula or a code block is a single segment. Cases: v05, v06, v08, v22, v24.

### 3.4 Pictures, display formulas and code blocks

A block atom is a single segment (`figure.ann-seg`, `div.ann-seg` or `pre.ann-seg`), so it is always covered whole: E-ATOM, E-MATH and E-CODE rule out partial cover (v06, v08, v22, v25). Inline code is the inline counterpart: a segment of its own, covered whole or not at all (v18). It sits inside a `div.ann-blk` that also holds any numbers ending there. The numbers are kept outside the segment for two reasons: dimming a picture never dims the number of another annotation, and no `<sup>` floats between blocks.

### 3.5 Math and KaTeX (DEC-7, amended by DEC-17)

render-core passes TeX through, HTML-escaped and without delimiters, inside `.math` elements. This is render-core's output, and the reference checker's cases test it. *DEC-21 (2026-12-13): a formula over the budget in §2 (8,192 bytes, 64 levels) is E-MATH-BUDGET and is never passed to KaTeX.*

**Pre-rendering (DEC-17, 2026-12-12).** The site build then renders each formula with the pinned KaTeX (0.18.10) and the options in 04 M16, replacing the children of each `.math` element with KaTeX's output (`displayMode` is true for `.math-display`). Published pages carry KaTeX's CSS in head and its fonts, and no KaTeX script. The TeX stays readable to assistive technology in KaTeX's MathML `annotation`. Spike S11 measured why: rendering in the reader's browser gave CLS 0.19–0.24 at 390x844 in all three engines, above DEC-12 check 1, while pre-rendered HTML with the CSS in head stayed at or below 0.007. How the build runs KaTeX (an embedded JavaScript engine, or the editor's browser handing the HTML over) is settled before phase 18.

The browser-side form below is kept for the preview frame and as the reference for what the pre-render step does. Any page script that renders math this way wraps each call in `try`/`catch` and skips elements that are already rendered:

```js
for (const el of document.querySelectorAll(".math"))
  katex.render(el.textContent, el, { displayMode: el.classList.contains("math-display"), throwOnError: false });
```

`katex.render` replaces the children of the `.math` element. The annotation attributes live on the enclosing `.ann-seg` wrapper, which KaTeX never touches, so focus keeps working after math renders, whether rendered at build time or in the browser. Use explicit `render` calls, not KaTeX's auto-render delimiter scanning: render-core has already found the formulas. The browser check imitates KaTeX's child replacement and confirms focus still lights the formula. Real KaTeX was not run, because the network is off.

### 3.6 Focus: AN10, AN11, AN12 and AN18 (click or tap only)

**State:** either *none* or *focused(X)*.

| Event | Effect |
|---|---|
| Activate number X (click, tap, or Enter on the link) | If focused(X), go to none. Otherwise go to focused(X), **bring note X into view** (`block: "nearest"`, smooth unless `prefers-reduced-motion`; on narrow screens this scrolls to the notes, §3.7) and move keyboard focus to note X's toggle (AN11, AN19). |
| Activate note X (click or tap anywhere on the note except a link in its content; Enter or Space on its toggle) | Toggle focused(X) (AN10). |
| Back-link in note X | Scroll to number X and focus it. The state doesn't change. |
| Escape, or a click or tap **anywhere else** on the page (entry text, the notes list outside a note, or outside the entry) | Go to none (AN18). A pointer drag that ends by selecting text is not a tap and leaves the state as it is. |
| Page load, or hash change to `#ann-note-X` / `#ann-ref-X` | Go to focused(X), so a shared link to a note opens with that note focused. |
| Hover | **Nothing** (AN10). |

**In focused(X):**

- The root gets `data-ann-focus="X"`.
- Every element in the header and body matching `[data-ann~="X"], [data-ann-in~="X"], [data-ann-ref="X"]` gets `data-ann-lit`.
- Note X gets `data-ann-active`, and its toggle gets `aria-pressed="true"`.

**Scope (AN18).** Everything in the entry outside X's span is dimmed: the title, the subtitle, the rest of the body and the other numbers. Lit are X's segments, X's number and the decoration of the blocks that contain X's segments. **The notes list is never dimmed**: no note ever receives `data-ann-lit`. `data-ann-active` only marks which note belongs to the focus, as a hook in case Figma wants to mark it; it must not dim the others. `~=` matches any token in the list, so a segment shared by X and Y (`data-ann="X Y"`) lights for either of them, while a segment covered only by Y stays dimmed when X is focused (AN12).

**CSS contract.** The Figma CSS supplies the values; this spec fixes only the hooks.

| Selector | State |
|---|---|
| `.ann-entry[data-ann-focus] .ann-seg:not([data-ann-lit])` | dimmed content |
| `.ann-entry[data-ann-focus] .ann-seg[data-ann-lit]` | full-brightness content |
| `.ann-entry[data-ann-focus] .ann-ref:not([data-ann-lit])` | dimmed number |
| `.ann-entry[data-ann-focus] [data-ann-in]:not([data-ann-lit])` | a block with no lit content, whose own decoration (bullets, rules, borders, backgrounds) dims |
| `.ann-note[data-ann-active]` | the focused note: optional marking only, never a dimming of other notes |

Behavioural constraints on that CSS:

1. **Dim the leaves only.** Never put opacity or a filter on a block container: opacity multiplies, so it would dim the lit content inside. A container's dimming may touch only its own decoration.
2. **Paint-only properties.** Use properties such as colour, or opacity or a filter on leaves; nothing that affects layout. Then a focus change causes no reflow and no layout shift (P4). This is testable in the P3 GitHub Actions check: click every number and assert zero layout shift.
3. **No `:hover` rule** may change the dimmed or lit state.
4. **Nothing in `.ann-notes` is dimmed** while an annotation is focused (AN18).
5. **Transitions**, if any, respect `prefers-reduced-motion`.

**Script** (`annotation_ref/ann-focus.js`, no dependencies, sets attributes only):

```js
// ann-focus.js: reader focus for annotated blog entries (AN10-AN12, AN18, AN19).
// Click/tap and keyboard only, never hover. It only sets attributes; the Figma
// CSS decides what "dimmed" looks like. Markup contract: annotation-syntax.md section 3.
(() => {
  const LIT = "data-ann-lit";        // header/body content that stays bright
  const ACTIVE = "data-ann-active";  // the focused note (the notes list is never dimmed)
  const motion = () =>
    matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth";
  for (const root of document.querySelectorAll("[data-ann-entry]")) {
    let current = null;
    const lit = (id) => {
      const v = CSS.escape(id);
      return root.querySelectorAll(`[data-ann~="${v}"],[data-ann-in~="${v}"],[data-ann-ref="${v}"]`);
    };
    const note = (id) => root.querySelector(`#ann-note-${CSS.escape(id)}`);
    const set = (id) => {
      if (current !== null) {
        for (const el of lit(current)) el.removeAttribute(LIT);
        const n = note(current);
        n.removeAttribute(ACTIVE);
        n.querySelector(".ann-note-toggle").setAttribute("aria-pressed", "false");
      }
      current = id;
      if (id === null) {
        root.removeAttribute("data-ann-focus");
        return;
      }
      root.setAttribute("data-ann-focus", id);
      for (const el of lit(id)) el.setAttribute(LIT, "");
      const n = note(id);
      n.setAttribute(ACTIVE, "");
      n.querySelector(".ann-note-toggle").setAttribute("aria-pressed", "true");
    };
    const toggle = (id) => set(current === id ? null : id);

    // One listener on the document: a click anywhere outside this entry's numbers and
    // notes counts as "elsewhere" and clears the focus (AN18).
    document.addEventListener("click", (e) => {
      const t = e.target instanceof Element ? e.target : e.target.parentElement;
      const mine = t !== null && root.contains(t);
      const ref = mine && t.closest(".ann-ref");
      if (ref) {                                     // AN11, AN19: a number in the text
        e.preventDefault();
        const id = ref.dataset.annRef;
        toggle(id);
        if (current === id) {
          // Brings the note into view: no movement when it is already visible beside
          // the text; a scroll down to the notes list when there is no side margin.
          const n = note(id);
          n.scrollIntoView({ block: "nearest", behavior: motion() });
          n.querySelector(".ann-note-toggle").focus({ preventScroll: true });
        }
        return;
      }
      const back = mine && t.closest(".ann-backref");
      if (back) {                                    // return to the number; focus is kept
        e.preventDefault();
        const id = back.closest(".ann-note").dataset.annNote;
        const r = root.querySelector(`#ann-ref-${CSS.escape(id)}`);
        r.scrollIntoView({ block: "nearest", behavior: motion() });
        r.focus({ preventScroll: true });
        return;
      }
      const item = mine && t.closest(".ann-note");
      if (item) {                                    // AN10: the note itself
        if (t.closest("a, button") && !t.closest(".ann-note-toggle")) return; // links in notes navigate
        toggle(item.dataset.annNote);
        return;
      }
      // Anywhere else on the page. A drag that selects text is not a tap.
      if (current !== null && document.getSelection().isCollapsed) set(null);
    });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && current !== null) set(null);
    });
    const fromHash = () => {
      const m = /^#ann-(?:note|ref)-([a-z][a-z0-9-]{0,31})$/.exec(location.hash);
      if (m && note(m[1])) set(m[1]);
    };
    addEventListener("hashchange", fromHash);
    fromHash();
  }
})();
```

`browser_check.mjs` checks this script against the checker's segment model in headless Chromium, on a page built from example 1 by `annref.py page`:

- For each of the 6 annotations, clicking its number and clicking its note each light exactly its segments and its number; the title and subtitle dim like the body; the note is marked active, and nothing in the notes list is dimmed (AN18).
- A second click clears the focus, and so do Escape, a click on entry text and a click outside the entry (AN18). A click that ends a text selection does not.
- Switching directly between the crossing annotations k3 and q9 works.
- Keyboard: Enter on a number, then Space on the note's toggle.
- Focus still works after a KaTeX-style re-render of the math.
- A `#ann-note-p4` deep link focuses p4.
- Narrow and wide layouts (§3.7) and JavaScript on and off (§3.9).

Result: these 55 checks pass (74/74 in total with the draft-3 citation and group checks, §7.8). Five deliberate faults were each caught: notes dimmed, clearing only inside the entry, no scroll to the note, no noscript style, and the notice outside `<noscript>`.

### 3.7 Narrow screens (AN19)

**Behaviour.** Where there is no side margin, tapping an annotation number scrolls to the notes. The steps:

1. Tapping number X focuses X, as in §3.6.
2. Note X is brought into view inside the notes list, which follows the body.
3. Keyboard focus moves to note X's toggle without a second scroll.
4. Note X's back-link scrolls back to number X and keeps the focus, so the reader returns to the lit text.

**No layout detection.** The script doesn't test the layout or a breakpoint; it always calls `scrollIntoView({ block: "nearest" })` on the note. When the note is already visible beside the text, nothing moves. When the notes list is below the body, the page scrolls to the note. So the behaviour follows whatever layout the Figma CSS produces, at every width.

**Markup.** Nothing beyond §3.2 is needed:

- The notes `<aside>` comes after the body in DOM order, so a single-column layout puts the notes list after the text with no reordering.
- Numbers link to `#ann-note-ID` and notes link back to `#ann-ref-ID`.
- No element is inserted or moved when the layout changes.

**Verified.** The browser check covers both layouts:

- **Narrow** (360 px wide, touch, notes below the body): tapping number 1 brings note 1 into view, and the back-link returns to the number with the focus kept.
- **Wide** (notes held beside the text): clicking a number doesn't scroll the page.

### 3.8 Accessibility

- **Keyboard.**
  - The numbers are links, in text order (which may be numerically out of order, AN14). The notes follow the body in tab order.
  - Enter on a number focuses the annotation and moves keyboard focus to that note's toggle button. Enter or Space on a toggle toggles focus. The back-link returns to the number. Escape clears, and so does activating any other control on the page.
  - All controls are native `a` and `button` elements; no `tabindex` tricks.
- **Screen readers.**
  - A number's accessible name is "Note N", and `aria-describedby` gives it the note's text as its description.
  - The toggle exposes the state through `aria-pressed`.
  - Each note carries a visually hidden excerpt ("Annotates: …"), so users who can't see the highlighting still learn what the note is about.
  - Dimmed content is never `aria-hidden`: it is still content.
- **Visual (for Figma).** Numbers, toggles and back-links need visible focus indicators (WCAG 2.4.7) and adequate target sizes (2.5.8). Dimmed text is still text, so check its contrast. *Amended by DEC-33 (2026-12-24):* it keeps at least 3:1, a deliberate exception to 1.4.3's 4.5:1, and at least 4.5:1 under `prefers-contrast: more`. *DEC-34 (2026-12-24):* this is the published site's floor; in the editor, text dimmed while a note is edited is about 2:1, and at least 4.5:1 under `prefers-contrast: more`.

### 3.9 Without JavaScript (AN20, M7)

**Trigger (M7).** The blog module declares that it requires JavaScript. That declaration, and nothing in the entry, is what makes render-core apply the treatment below to every page the module produces. The format of the declaration belongs to the module manifest, which isn't designed yet. Modules that don't declare it must render usable pages without JavaScript.

**Behaviour.**

- **JavaScript off.** The reader sees a notice that the entry needs JavaScript, and the article (title, subtitle, body, notes) is hidden.
- **JavaScript on.** The notice is never rendered, not even briefly, and the article shows normally.
- **Content always present.** The entry's full content is always in the HTML, so crawlers, link previews, RSS and reader modes, and archives get the real text.
- **Script fails to load.** If JavaScript is on but `ann-focus.js` fails to load, the article still shows. Only focus is lost. Math is pre-rendered at build time (§3.5, DEC-17), so it doesn't depend on a script.

**Markup** (the notice's look comes from Figma; the copy is a placeholder for content design):

```html
<head>
  …metadata, below…
  <noscript><style>[data-requires-js]{display:none!important}</style></noscript>
</head>
<body>
  <noscript><div class="requires-js-notice"><p>This entry needs JavaScript. Turn on JavaScript in your browser to read it.</p></div></noscript>
  <article class="ann-entry" data-ann-entry data-requires-js> …the entry, unchanged… </article>
</body>
```

- **No flash.** When scripting is on, browsers treat `<noscript>` content as unparsed text. Neither the notice nor the hiding rule ever applies, so there is no flash of the notice. When scripting is off, the `<noscript>` in `<head>` may hold a `<style>` (HTML allows `link`, `style` and `meta` there), and the rule hides every element marked `data-requires-js`.
- **Hiding is behaviour, not design.** `display:none` is part of the behaviour: it hides the content from assistive technology too, which is right because the entry isn't usable without the script.
- **`data-requires-js`** goes on the root element of each page part a requiring module renders: here, the article. It is the only hook, so the same mechanism serves any other module that declares M7.

**Page head** (N-META). These values are derived from the entry:

| Head element | Value |
|---|---|
| `<title>`, `og:title` | Plain text of the title part. Markers are removed; formatting is dropped; formulas give their TeX source; code gives its text. Any site-name suffix comes from site configuration. |
| `<meta name="description">`, `og:description` | Front matter `description` if present. Otherwise the plain text of the subtitle. Otherwise the plain text of the body, cut to at most 160 characters at a word boundary, ending in "…". |
| `og:image`, `og:image:alt` | Front matter `image` and `image_alt` if present. Otherwise the first picture block in the body, with its alt text. Otherwise the site's default image from site configuration, or nothing. The path is resolved to an absolute URL against the site's domain (G2). *Amended by DEC-25 (2026-12-17):* an empty `image` or alt text counts as absent. An image that is external, absolute, `data:`, outside the entry's folder or not a safe file name (04 M8) isn't used: the site's default image is, with no alt text. Without alt text, `og:image:alt` is left out. |
| `og:type` | `article` |
| `article:published_time`, `article:modified_time` | Front matter `date` and `updated` |
| `twitter:card` | `summary_large_image` when there is an image, else `summary` |
| `og:url`, `<link rel="canonical">`, `og:site_name`, `<html lang>` | Site configuration and the entry's slug. `lang` comes from front matter `lang` if present, else the site default. *Amended by DEC-25 (2026-12-17):* `og:url` and canonical use the page's path, not its slug (DEC-20 D10, 01 §3.2), since the slug is only the path's last segment. |

Notes, annotation IDs and numbers never reach the metadata.

**Verified.** Cases v24, v26 and v27 check the derived title, description, image, image alt text and dates; `annref.py page` emits the head and the noscript treatment. *Amended by DEC-25 (2026-12-17):* `annref.py page` applies the image rules above except two refusals it doesn't model: an unsafe file name, and the entry's folder itself. It also doesn't add the site's default image. The derived `meta` keeps the image as written, so no case checks them. The browser check loads the same page twice:

- **JavaScript disabled:** the notice is visible, the article and its title are hidden, and the full content is still in the DOM.
- **JavaScript enabled:** no notice element exists and the article is visible.
- **Both:** `og:title` and the description match the checker.

### 3.10 Repaint (P4)

A focus change only changes attributes: no DOM nodes are inserted or removed and no text changes. Segment spans are unstyled inline elements by default and have no layout effect. The note list is static. Layout shift as math renders is a DEC-7 matter and is not made worse by these wrappers. Since DEC-17, math is pre-rendered at build time (§3.5), so no shift comes from it.

### 3.11 Section ids and contents (DEC-34)

A **section** is a Markdown heading at the top level of the body. Headings inside a list, a block quote, raw HTML or a transcluded copy are not sections.

**Ids.** Every section's heading element has an `id`, so links can point at it:

- A heading with a block anchor keeps `anchor-ID` (§7.1), since an element has one id.
- Any other gets `sec-` and its text: lowercase, letters and digits of any script kept, every other run of characters turned into one `-`, none at either end, at most 64 characters. With nothing left, it is the section's position (`sec-3`).
- If the page already has that id, `-2`, `-3` and so on is added.

The id changes when the heading's text does. For a link that has to last, the author places an anchor (§7.1).

**Contents list.** With `contents = true` in `[blog]` (§7.6), `<nav class="entry-contents" aria-label="Contents">` follows the `<header>` inside the article. It lists the `#` sections, with the `##` sections nested. It is part of the entry, so it dims with it (AN18). An entry with no sections has no list.

**Side contents.** An entry with two or more `#` and `##` sections has `<nav class="entry-sections" aria-label="Sections" data-requires-js>` before the article, with the same links. It doesn't depend on `contents`. It is outside the entry, so focus doesn't dim it. A script marks the current section; the links work without it.

**Link text** is the heading's content without annotation wrappers, numbers, anchors or links.

render-core adds the ids and both lists when it assembles the page (01 §3.2), not in the article this section's other rules describe. The reference checker, its cases and the conformance fixtures are unchanged.

---

## 4. Editor mapping: Tiptap / ProseMirror (DEC-6)

### 4.1 Document schema

```ts
Document.extend({ content: "entryTitle entrySubtitle entryBody entryNotes" })

entryTitle      content "(text | inlineMath)*"   // marks: annotation + inline formatting; no breaks
entrySubtitle   content "(text | inlineMath)*"   // same; serialized only when non-empty
entryBody       content "block+",   marks "annotation"   // lets block atoms in it carry the mark (4.3)
blockquote, listItem   .extend({ marks: "annotation" })  // same, for block atoms nested in them
codeBlock       (unchanged: Tiptap default marks: "", so no boundary can fall inside; covered as a node, 4.3)
code (mark)     .extend({ excludes: "formatting" })      // Tiptap default excludes: "_" would refuse annotations
bold, italic, strike, link   .extend({ group: "formatting" })
entryNotes      content "annotationNote*", marks ""
annotationNote  attrs { id }, content "(text | inlineMath)*", marks "bold italic code link"
```

Code is indivisible (AN16): an annotation can cover inline code or a code block whole, but no boundary may fall inside either.

**Verified (S03, DEC-17).** This schema works with Tiptap 3.35.2 inside the editor's open shadow root in Chromium, Firefox and WebKit. StarterKit doesn't re-export its parts, so the `.extend` overrides take the extensions from StarterKit's `addExtensions`. The editor sets `injectCSS: false` and adopts ProseMirror's CSS (and KaTeX's) in its shadow root, because Tiptap's injected CSS in `document.head` doesn't reach it. The Mathematics extension never sets `displayMode`, so `BlockMath` and `InlineMath` are each configured with their own KaTeX options (04 M16).

- **Inline code (`Code` mark).** Tiptap's default `excludes: '_'` excludes every other mark, so an annotation couldn't cover inline code at all. The override puts bold, italic, strike and link in a `formatting` group and lets `code` exclude only that group: `code` still refuses bold and italic, but coexists with `annotation`. That allows whole coverage; rule I5 (§4.5) forbids partial coverage.
- **Code block (`CodeBlock` node).** Its default `marks: ''` is kept: no mark can sit on its text, so no boundary can fall inside it. A code block is covered whole as a node, like a picture (§4.3).

### 4.2 The annotation mark

```ts
const Annotation = Mark.create({
  name: "annotation",
  group: "annotation",
  excludes: "",        // several annotations, with different ids, can share text and cross
  inclusive: false,    // typing at a span's end does not extend it
  addAttributes: () => ({ id: { default: null } }),
  renderHTML: ({ mark }) => ["span", { class: "ann-edit", "data-ann-id": mark.attrs.id }, 0],
});
```

- **Why these settings.** ProseMirror's `excludes` defaults to "only being exclusive with marks of the same type". Setting it to `""` lets several `annotation` marks with different `id`s sit on the same text. `inclusive` defaults to true; `false` stops a span from growing when the user types at its end. Text typed inside a span inherits the mark, so the span stays continuous.
- **The mark holds only the ID** (DEC-6).
- **Numbers in the editor** come from render-core's WASM build, on the same call that renders the preview (DEC-10). The editor doesn't compute them in TypeScript, so they can't disagree with the site build.

### 4.3 Pictures, display formulas and code blocks (block nodes)

**Can block nodes carry marks? Yes**, judging from the current docs and changelogs (sources at the end):

- ProseMirror `NodeSpec.marks`: *"When not given, nodes with inline content default to allowing all marks, other nodes default to not allowing marks."* `marks` lists the marks allowed **inside** a node, that is, on its children. A block node can therefore carry a mark when its **parent's** `marks` allows it. Tiptap exposes the same `marks` setting on nodes.
- `Transform.addMark` adds a mark only to *"the inline content between from and to"*. Marks go on a node through `Transform.addNodeMark(pos, mark)` and `removeNodeMark`, which arrived in prosemirror-transform 1.7.0 (2022-08-16).
- Marks on block nodes are parsed and rendered. prosemirror-model 1.4.1 fixed DOMParser to parse marks on block nodes. Since prosemirror-view 1.5.0, mark views are told whether their content is inline. The mark's DOM wraps the node's DOM.
- **Caveat** (community thread, 2018): that wrapping produces invalid HTML around list items and table cells.
- In Tiptap, `image` is a block node unless `inline: true`. `blockMath` is `group: 'block', atom: true` with a `latex` attribute. `inlineMath` is an inline atom, so it takes marks like text does.

**Design**

- **Node marks on block atoms.** The block atoms `image`, `blockMath`, `codeBlock` and `horizontalRule` carry `annotation` marks as node marks. The containers that can hold them (`entryBody`, `blockquote`, `listItem`) set `marks: "annotation"`.
- **Normalisation.** Rule I1 (§4.5) strips `annotation` node marks from every other block node, so the list-item and table-cell caveat never arises. It also means "a whole paragraph is annotated" has a single representation: marks on its text.
- **Commands** use `addMark` for inline content and `addNodeMark` for the block atoms in the range.
- **Display.** A mark view renders `div.ann-edit` when the content is not inline. Tiptap's `renderHTML` isn't told whether the content is inline, so this goes through ProseMirror's `toDOM(mark, inline)` (Tiptap's `extendMarkSchema`) or `addMarkView` (S03, DEC-17).

**Fallback (dropped by DEC-17).** If the Tiptap prototype had shown trouble (for example drag-and-drop or the clipboard losing node marks), a node attribute `ann: string[]` on those four node types would have been used instead. Spike S03 found node marks survive the clipboard, pasted HTML and drag-and-drop in Chromium, Firefox and WebKit, so the fallback is not needed.

**Rejected:** boundary nodes, meaning zero-width start and end inline nodes that mirror the source. The cursor would stop at invisible positions, and users could delete one end of a span.

### 4.4 Notes section

- **Where.** Notes live in `entryNotes` in the same document (DEC-6), one `annotationNote` per ID, with rich text limited by the schema to AN4.
- **Order.** Their order inside `entryNotes` carries no meaning. The margin UI shows them in the derived number order (for example with CSS `order`, using the numbers render-core returns). So renumbering never moves nodes and doesn't clutter undo history.

### 4.5 Invariants and normalisation (an `appendTransaction` plugin)

**I1. Block marks only on block atoms.** `annotation` node marks are allowed only on `image`, `blockMath`, `codeBlock` and `horizontalRule`.

**I2. One continuous range per ID, inside one part** (AN15, A1). If a transaction leaves an ID in several ranges (drag-move, paste, removing an annotation from part of its text):

- The first range in document order keeps the ID.
- Each further range gets a fresh ID and a copy of the note.

No text loses its coverage, and the author can delete the copies.

**I3. One note per span.**

- A transaction that removes the last content of ID X also deletes note X; one undo step restores both.
- Deleting a note removes its marks.
- Empty spans therefore never exist.

**I4. Paste.**

- The editor's clipboard serializer embeds the notes of every annotation in the copied slice.
- On paste, any pasted ID that already exists in the document gets a fresh ID, and its note is inserted.
- Pasted annotation marks that arrive without notes are stripped.

**I5. Inline code is covered whole (AN16).** A maximal run of `code`-marked text is one code span. Every `annotation` mark must cover all of the run or none of it. If an edit leaves a boundary inside a run, the boundary moves outward to the run's edge. Examples: typing at the end of covered code, a selection that starts mid-code, a paste.

- Moving outward never uncovers text the author had covered.
- `annotate` and `setExtent` snap their range outward the same way before adding marks.
- The adapter (§4.6) turns each run into one code atom, so a split can't even be expressed on the way to `serialize`.

**Commands:**

- `annotate(range)`: snap the range outward over inline code and formulas, mint an ID, add the marks, insert an empty note and focus it.
- `setExtent(id, range)`: remove all marks with that ID and re-add them on the new range. This is the only way to change a span's extent, so partial un-annotation can't happen.
- `removeAnnotation(id)`.

### 4.6 Loading and saving through render-core (DEC-8)

render-core is one WASM artifact (DEC-14 D1). Its `editor` interface uses the names in 01 §3.5:

- `parse-entry(source) -> { model, diagnostics }`
- `serialize-entry(model) -> { source } | { diagnostics }`: always canonical, and it refuses invalid models (E-DISCONTIGUOUS, E-NOTE-…, E-EMPTY, E-CROSS-PART, E-REF-…, E-EX-…).
- `render-preview(model) -> html`: the preview (DEC-10).

*Amended by DEC-23 (2026-12-14):* `render-preview(id)` renders the snapshot's entry with that id as render-core's article and N-META head, calling no module; an id that isn't in the snapshot is E-SNAPSHOT. `parse-entry` returns `{model, diagnostics}`, and an entry with errors is an `Err` with its diagnostics (RT4). `serialize-entry` and `parse-entry` also refuse with E-MODEL (§2).

Draft 2's `page()` is dropped (05 B8). The full page (head metadata, noscript treatment, scripts) is assembled by the site build (01 §3.2) from the same render-core code. The round-trip formulas in §4.7 abbreviate these names as `parse`, `serialize` and `render`.

The model JSON is neutral and mark-based (a cover set per run), which keeps it close to ProseMirror JSON:

```json
{ "front_matter": "format = \"blog-entry/1\"\nslug = \"on-margins\"\ndate = 2026-12-09",
  "title": [{"text": "On "}, {"text": "margins", "ann": ["t7"]}],
  "subtitle": [{"text": "Why notes belong "}, {"text": "beside the text", "ann": ["s2"]}],
  "body": [
    {"type": "paragraph", "content": [
      {"text": "lets them", "marks": ["bold"], "ann": ["k3"]},
      {"type": "math", "tex": "e^{i\\pi}+1=0", "ann": ["q9"]},
      {"type": "code", "text": "foo(bar)", "ann": []}]},
    {"type": "code_block", "info": "sh", "text": "cargo build\n", "ann": []},
    {"type": "picture", "src": "margin.png", "alt": "A page with notes in the margin", "ann": ["n5", "p4"]}],
  "notes": {"t7": [{"text": "From Latin "}, {"text": "margo", "marks": ["italic"]}, {"text": ", \"edge\"."}]},
  "numbers": {"t7": 1, "s2": 2, "k3": 3, "q9": 4, "n5": 5, "p4": 6}
}
```

(Abbreviated; the code items are illustrative and not part of example 1.) Draft 3 adds an `anchors` map (`{"defn": {"kind": "range"}}`, carried as marks and node attributes, §7.7) and atoms `{"type": "citation", "key": "smith2020", "locator": "p. 45", "ann": […]}`, `{"type": "transclusion", "entry": "01jf…", "anchor_ref": "margins", "ann": […]}` and `{"type": "excerpt", "capture": "q1", "ann": […]}`. It also adds `references` and `excerpts`, the parsed TOML of the data parts, with the raw text kept for the verbatim round trip. Formulas, inline code and code blocks are atoms with one `ann` list each, so the model can't express a boundary inside them (AN8, AN16). `numbers` is derived and read-only, and `serialize` ignores it. A thin TypeScript adapter maps the model to and from Tiptap JSON: `ann` becomes `annotation` marks, or node marks on block atoms. The adapter knows no syntax; all syntax lives in render-core.

**Amended 2026-12-12 (DEC-17).** A transclusion's target is `anchor_ref` (the example above used `anchor`, which clashed with the block anchor). A block anchor is carried as `"anchor_block": id` on its block, and range anchors as `"anchors": [ids]` on text items and atoms. The remaining shapes (display formulas, rules, headings, lists, links) are settled with render-core's WIT `editor` interface (01 §3.5) in phase 06, starting from the shapes in `spikes/S03-tiptap-shadow-dom.md`. *Amended by DEC-21 (2026-12-13): they are settled in phase 08, with `parse-entry` and `serialize-entry`; the model travels as `json`, so the WIT doesn't change.* *Amended by DEC-23 (2026-12-14):* settled, and documented in `docs/dev/entry-model.md`: S03's shapes plus `link`, `strike`, `hard_break`, `html`, `blockquote`, `table`, `html_block`, `transclusion` and `excerpt`. `marks` holds `link` alongside the `link` object, and nested elements of one kind count once (`*_a_*` is one italic), as the editor's mark sets hold each mark once. A hard break is one item for its two atoms; a span or anchor that ends between them is moved past the break on save. An empty link (`[](…)`) has no atoms and isn't in the model; a paragraph left empty is dropped, and `serialize-entry` drops empty paragraphs that carry no block anchor.

### 4.7 Round-trip guarantee

- **RT1 (editor → source → editor).** For every editor document D that satisfies I1–I4 and stays inside the Markdown profile, `toPM(parse(serialize(fromPM(D)))) = D`. The only differences allowed are (a) the order of notes inside `entryNotes` and (b) the order of same-type marks within a mark set.
- **RT2 (canonical fixed point).** For every canonical source S, `serialize(parse(S)) = S` byte for byte. Opening an entry and saving it without edits produces no git diff.
- **RT3 (normalisation).** For a valid non-canonical S, `C = serialize(parse(S))` is canonical, `parse(C)` has the same model as `parse(S)`, `render(C) = render(S)`, and `serialize(parse(C)) = C`.
  - *Amended by DEC-23 (2026-12-14):* `render(C) = render(S)` holds except where the model, like the editor, merges what Markdown keeps apart: adjacent elements of one kind (`*a*_b_` becomes `*ab*`), nested elements of one kind (`*_a_*`), two adjacent links to the same place, an empty link, and a span or anchor that ends inside a hard break (§4.6). Everything else in RT3 holds without exception.
- **RT4 (no silent repair).** A source with errors is never loaded into the WYSIWYG view. The editor shows the diagnostics and the raw source. *DEC-34 (2026-12-24):* the raw source is the Markdown pane. When an edit there makes the source invalid, the WYSIWYG view keeps the last valid version, read-only, until the source is valid again.

**Verified now.** The checker checks RT2 and RT3 on every valid case, for the annotation and envelope layers. Model cases m01, m04 and m05 check the serializer side from coverage to canonical source. *DEC-23 (2026-12-14):* render-core checks RT2 and RT3 on every valid case it doesn't defer, natively and in render-core.wasm, and on six Markdown goldens beyond the checker's subset (§5.7); a property test checks them on generated entries, up to the RT3 exceptions above.

**Verified by S03 (DEC-17).** The adapter half of RT1, `toPM(fromPM(D)) = D`, holds exactly on v02, v03, v14, v18 (cover and snapped), v24, v39 and a draft-3 fixture, in Chromium, Firefox and WebKit, and the editor's cover sets match the checker's.

**Still to verify.** The render-core half of RT1 (phase 19): port the conformance cases to a Playwright test that loads each source into the editor through `parse-entry`, saves it through `serialize-entry` and compares the result.

---

## 5. Conformance suite (AN6)

### 5.1 Layout and running

```text
design/annotation_ref/
  annref.py             reference checker (stdlib only): test | check | render | canon | page FILE
  cases/*.case          96 cases: v* valid, e* invalid, m* model-to-source (serializer);
                        draft 3 added v28-v43 and e25-e46; DEC-23 added v44 and v45
  examples/*.md         worked examples (ex1 is case v24, ex3 is case v39)
  ann-focus.js          the focus script quoted in §3.6
  cite-popup.js         the citation pop-up script quoted in §7.3 (draft 3)
  browser_check.mjs     optional: drives both scripts in headless Chromium (Playwright)
```

Run with `python3 -I design/annotation_ref/annref.py test`. The output ends with the coverage matrix and `96/96 cases pass`.

### 5.2 Case format and what a case asserts

A case file has `name:` and `covers:` headers and an optional `canonical: yes`, `kind: model`, `source-file:` or `style: apa` (the site citation style; default `chicago`). It then has `----- source`, an optional `----- coverage` (for model cases), an optional `----- canonical`, and `----- expect` (JSON).

For a **valid** case the runner checks:

- the warning set;
- `numbers`;
- `markers`: per part, the plain text of the content. Atoms print as text, formulas as `$tex$`, pictures as `![alt]`, a block break as ` ¶ `, and each number as `[n]` at its rendered position.
- `focus`: per annotation, the segments that stay bright, in document order;
- optionally `segments`, `notes_html`, `notes_order` and `meta` (the derived page-head values, §3.9);
- draft 3, optionally:
  - `anchors`: kind, part and covered text;
  - `fragments`: the fragment-profile HTML of each anchor;
  - `cites`: the b-number of each citation in body order;
  - `cite_groups`: the adjacent-citation groups, as keys in source order (DEC-15);
  - `citation_list`: key, locator and note form per b-number;
  - `bibliography`: order;
  - `excerpts`: "as of" date, ref, text-fragment link and media choices;
  - `html_has` and `html_lacks`: substrings of the rendered HTML.

On every valid case it also checks automatically:

- the source re-serialises to a canonical form that validates;
- that form gives the same model and renders identically, and re-serialising it again gives the same bytes;
- if the case is marked `canonical: yes`, the source equals its canonical form;
- the AN12 segment self-check of §3.1.

For an **invalid** case the runner checks that the set of error codes equals the expected set exactly.

The suite's ability to catch mistakes was itself checked by mutation. Seven one-rule changes to the checker were each caught, by 1 to 4 failing cases: the opposite tie rule, a lenient math check, a lenient code check (e21–e23 fail), no sigil escape, segments that ignore element boundaries, start markers before end markers at a shared offset, and allowing empty spans. In `ann-focus.js` and the page markup, six faults were each caught by the browser check: matching `data-ann` exactly instead of with `~=`, dimming notes, clearing only inside the entry, no scroll to the note, no noscript style, and the notice outside `<noscript>`. The draft-3 mutations are listed in §7.8.

### 5.3 Valid cases: numbering, number positions, bright segments

Source lines are shown per part. `markers` shows where the numbers render. `bright` lists, for each annotation, the segments at full brightness while it is focused; everything else in the header and body is dimmed, and the notes list never is (AN18). `meta` lists the derived page-head values (§3.9).

**v01_single_span** (AN1 AN3 AN7 AN9 AN10 AN11)

````text
title:    A post
body:     Alpha []{ann-start=a}beta gamma[]{ann-end=a} delta.
numbers:  a=1
markers:  title: A post
markers:  body: Alpha beta gamma[1] delta.
bright:   a → "beta gamma"
````

**v02_crossing_ab** (AN2 AN10 AN11 AN12)

````text
title:    Crossing
body:     One []{ann-start=a}two []{ann-start=b}three[]{ann-end=a} four[]{ann-end=b} five.
numbers:  a=1  b=2
markers:  body: One two three[1] four[2] five.
bright:   a → "two " + "three"
bright:   b → "three" + " four"
````

**v03_nesting** (AN2 AN12 AN14)

````text
title:    Nesting
body:     []{ann-start=a}Alpha []{ann-start=b}beta[]{ann-end=b} gamma[]{ann-end=a} delta.
numbers:  a=1  b=2
markers:  body: Alpha beta[2] gamma[1] delta.
bright:   a → "Alpha " + "beta" + " gamma"
bright:   b → "beta"
````

**v04_cross_bold** (AN2)

````text
title:    Crossing bold
body:     Plain **bold []{ann-start=a}start** and after[]{ann-end=a} end.
numbers:  a=1
markers:  body: Plain bold start and after[1] end.
bright:   a → "start" + " and after"
````

**v05_across_paragraphs** (AN13)

````text
title:    Across paragraphs
body:     First paragraph []{ann-start=a}ends here.

          Second paragraph[]{ann-end=a} continues.
numbers:  a=1
markers:  body: First paragraph ends here. ¶ Second paragraph[1] continues.
bright:   a → "ends here." + "Second paragraph"
````

**v06_cover_picture** (AN1 AN13)

````text
title:    Pictures
body:     Before []{ann-start=b}the picture.

          []{ann-start=a}![A cat](cat.png)[]{ann-end=a}

          After[]{ann-end=b} it.
numbers:  b=1  a=2
markers:  body: Before the picture. ¶ ![A cat][2] ¶ After[1] it.
bright:   b → "the picture." + "![A cat]" + "After"
bright:   a → "![A cat]"
````

**v07_cover_inline_formula** (AN1 AN8)

````text
title:    Formulas
body:     Euler: []{ann-start=a}$e^{i\pi}+1=0$[]{ann-end=a} is neat, and []{ann-start=b}so is $a^2+b^2=c^2$ here[]{ann-end=b}.
numbers:  a=1  b=2
markers:  body: Euler: $e^{i\pi}+1=0$[1] is neat, and so is $a^2+b^2=c^2$ here[2].
bright:   a → "$e^{i\pi}+1=0$"
bright:   b → "so is " + "$a^2+b^2=c^2$" + " here"
````

**v08_cover_display_formula** (AN1 AN8 AN13)

````text
title:    Display math
body:     We have []{ann-start=a}the identity

          $$
          \int_0^1 x\,dx = \tfrac12
          $$

          which[]{ann-end=a} is classic.

          []{ann-start=b}$$E = mc^2$$[]{ann-end=b}
numbers:  a=1  b=2
markers:  body: We have the identity ¶ $$\int_0^1 x\,dx = \tfrac12$$ ¶ which[1] is classic. ¶ $$E = mc^2$$[2]
bright:   a → "the identity" + "$$\int_0^1 x\,dx = \tfrac12$$" + "which"
bright:   b → "$$E = mc^2$$"
````

**v09_title_annotation** (AN1 AN3)

````text
title:    A []{ann-start=t}remarkable[]{ann-end=t} title
body:     Body []{ann-start=a}text[]{ann-end=a}.
numbers:  t=1  a=2
markers:  title: A remarkable[1] title
markers:  body: Body text[2].
bright:   t → "remarkable"
bright:   a → "text"
````

**v10_part_order** (AN1 AN3 AN18 N-ORDER)

````text
title:    Title []{ann-start=z}word[]{ann-end=z}
subtitle: []{ann-start=y}Sub[]{ann-end=y}title
body:     []{ann-start=x}First[]{ann-end=x} body word.
numbers:  z=1  y=2  x=3
markers:  title: Title word[1]
markers:  subtitle: Sub[2]title
markers:  body: First[3] body word.
bright:   z → "word"
bright:   y → "Sub"
bright:   x → "First"
````

**v11_same_start_tie** (AN3 AN17 N-TIE W-NONCANON N-CANON)

````text
title:    Tie
body:     []{ann-start=a}[]{ann-start=b}alpha[]{ann-end=b} beta[]{ann-end=a} gamma.
numbers:  b=1  a=2
markers:  body: alpha[1] beta[2] gamma.
bright:   a → "alpha" + " beta"
bright:   b → "alpha"
warnings: W-NONCANON
canonical body:
          []{ann-start=b}[]{ann-start=a}alpha[]{ann-end=b} beta[]{ann-end=a} gamma.
````

**v12_identical_extent** (AN17 N-TIE N-MARKER AN12)

````text
title:    Same extent
body:     Say []{ann-start=k}[]{ann-start=m}hello[]{ann-end=k}[]{ann-end=m} twice.
numbers:  k=1  m=2
markers:  body: Say hello[1][2] twice.
bright:   k → "hello"
bright:   m → "hello"
````

**v13_out_of_order_numbers** (AN14 AN3 AN12)

````text
title:    Out of order
body:     []{ann-start=a}One []{ann-start=b}two []{ann-start=c}three[]{ann-end=c} four[]{ann-end=b} five[]{ann-end=a}.
numbers:  a=1  b=2  c=3
markers:  body: One two three[3] four[2] five[1].
bright:   a → "One " + "two " + "three" + " four" + " five"
bright:   b → "two " + "three" + " four"
bright:   c → "three"
````

**v14_three_way_overlap** (AN2 AN12)

````text
title:    Chain
body:     A []{ann-start=p}b []{ann-start=q}c []{ann-start=r}d[]{ann-end=p} e[]{ann-end=q} f[]{ann-end=r} g.
numbers:  p=1  q=2  r=3
markers:  body: A b c d[1] e[2] f[3] g.
bright:   p → "b " + "c " + "d"
bright:   q → "c " + "d" + " e"
bright:   r → "d" + " e" + " f"
````

**v15_adjacent_spans** (N-MARKER)

````text
title:    Adjacent
body:     []{ann-start=a}left[]{ann-end=a}[]{ann-start=b}right[]{ann-end=b} done.
numbers:  a=1  b=2
markers:  body: left[1]right[2] done.
bright:   a → "left"
bright:   b → "right"
````

**v16_note_rich_text** (AN4 AN7 AN9)

````text
title:    Rich notes
body:     Some []{ann-start=a}claim[]{ann-end=a}.
notes:    [^a]: See **bold**, *italic*, `code`, [a link](https://example.org) and $x^2$.
numbers:  a=1
bright:   a → "claim"
note a html: See <strong>bold</strong>, <em>italic</em>, <code>code</code>, <a href="https://example.org">a link</a> and <span class="math math-inline">x^2</span>.
````

**v17_escapes** (N-ESC N-ENV-ESC AN16)

````text
title:    Escapes
body:     Literal []{ann-esc}ann-start=x} text and `[]{ann-esc}}` in code; []{ann-start=a}marked[]{ann-end=a}.

          ```text
          \:::
          []{ann-esc} return 1; }
          ```
numbers:  a=1
markers:  body: Literal []{ann-start=x} text and `[]{}` in code; marked[1]. ¶ ```text⏎:::⏎[]{ return 1; }⏎```
bright:   a → "marked"
````

**v18_cover_inline_code** (AN1 AN16)

````text
title:    Inline code
body:     Call []{ann-start=a}`foo(bar)`[]{ann-end=a} now, and []{ann-start=b}then `baz()` too[]{ann-end=b}.
numbers:  a=1  b=2
markers:  body: Call `foo(bar)`[1] now, and then `baz()` too[2].
bright:   a → "`foo(bar)`"
bright:   b → "then " + "`baz()`" + " too"
````

**v19_dollar_not_math** (AN8)

````text
title:    Dollars
body:     Prices: $20 and []{ann-start=a}$30[]{ann-end=a} today.
numbers:  a=1
markers:  body: Prices: $20 and $30[1] today.
bright:   a → "$30"
````

**v20_noncanonical_accepted** (AN5 W-NONCANON N-CANON)

````text
title:    Non-canonical
body:     Plain []{ann-start=a}**bold**[]{ann-end=a} text.
numbers:  a=1
markers:  body: Plain bold[1] text.
bright:   a → "bold"
warnings: W-NONCANON
canonical body:
          Plain **[]{ann-start=a}bold[]{ann-end=a}** text.
````

**v21_formula_edges** (AN8 N-MARKER)

````text
title:    Edges
body:     See []{ann-start=a}$x$[]{ann-end=a}[]{ann-start=b} and $y$[]{ann-end=b}.
numbers:  a=1  b=2
markers:  body: See $x$[1] and $y$[2].
bright:   a → "$x$"
bright:   b → " and " + "$y$"
````

**v22_heading_through_code_block** (AN13 AN16)

````text
title:    Blocks
body:     ## Setup []{ann-start=a}steps

          ```sh
          cargo build
          cargo test
          ```

          Then []{ann-start=b}deploy[]{ann-end=b}.[]{ann-end=a}
numbers:  a=1  b=2
markers:  body: Setup steps ¶ ```sh⏎cargo build⏎cargo test⏎``` ¶ Then deploy[2].[1]
bright:   a → "steps" + "```sh⏎cargo build⏎cargo test⏎```" + "Then " + "deploy" + "."
bright:   b → "deploy"
````

**v23_empty_note_warning** (W-NOTE-EMPTY)

````text
title:    Empty note
body:     X []{ann-start=a}y[]{ann-end=a}.
notes:    [^a]:
numbers:  a=1
bright:   a → "y"
warnings: W-NOTE-EMPTY
````

**v24_worked_example_1** (AN1 AN2 AN3 AN4 AN8 AN18 AN20 N-META AN12 AN13 AN14)

````text
front:    slug = "on-margins"
          date = 2026-12-09
title:    On []{ann-start=t7}margins[]{ann-end=t7}
subtitle: Why notes belong []{ann-start=s2}beside the text[]{ann-end=s2}
body:     Readers skim. A **margin note []{ann-start=k3}lets them** choose how []{ann-start=q9}deep to go[]{ann-end=k3}, and $e^{i\pi}+1=0$ stays whole[]{ann-end=q9}.

          []{ann-start=n5}A second paragraph

          []{ann-start=p4}![A page with notes in the margin](margin.png)[]{ann-end=p4}

          ends here[]{ann-end=n5}.
numbers:  t7=1  s2=2  k3=3  q9=4  n5=5  p4=6
markers:  title: On margins[1]
markers:  subtitle: Why notes belong beside the text[2]
markers:  body: Readers skim. A margin note lets them choose how deep to go[3], and $e^{i\pi}+1=0$ stays whole[4]. ¶ A second paragraph ¶ ![A page with notes in the margin][6] ¶ ends here[5].
bright:   t7 → "margins"
bright:   s2 → "beside the text"
bright:   k3 → "lets them" + " choose how " + "deep to go"
bright:   q9 → "deep to go" + ", and " + "$e^{i\pi}+1=0$" + " stays whole"
bright:   n5 → "A second paragraph" + "![A page with notes in the margin]" + "ends here"
bright:   p4 → "![A page with notes in the margin]"
meta:     title = On margins
meta:     description = Why notes belong beside the text
meta:     image = margin.png
meta:     image_alt = A page with notes in the margin
meta:     published = 2026-12-09
````

**v25_cover_code_block** (AN1 AN16)

````text
title:    Code block
body:     Build it:

          []{ann-start=a}```sh
          cargo build
          ```[]{ann-end=a}

          Done.
numbers:  a=1
markers:  body: Build it: ¶ ```sh⏎cargo build⏎```[1] ¶ Done.
bright:   a → "```sh⏎cargo build⏎```"
````

**v26_meta_from_front_matter** (AN20 N-META)

````text
front:    description = "A short summary written for link previews."
          image = "cover.png"
          image_alt = "Cover picture"
          date = 2026-12-10
          updated = 2026-12-11
title:    The *[]{ann-start=a}shape[]{ann-end=a}* of $x^2$
subtitle: A subtitle that the front-matter description overrides
body:     ![Body picture](body.png)

          Text.
numbers:  a=1
markers:  title: The shape[1] of $x^2$
bright:   a → "shape"
meta:     title = The shape of x^2
meta:     description = A short summary written for link previews.
meta:     image = cover.png
meta:     image_alt = Cover picture
meta:     published = 2026-12-10
meta:     modified = 2026-12-11
````

**v27_meta_body_fallback** (AN20 N-META)

````text
title:    No subtitle
body:     Margin notes let a reader choose how deep to go. This paragraph is long enough that the []{ann-start=a}description[]{ann-end=a} has to be cut at a word boundary close to one hundred and sixty characters.
numbers:  a=1
bright:   a → "description"
meta:     title = No subtitle
meta:     description = Margin notes let a reader choose how deep to go. This paragraph is long enough that the description has to be cut at a word boundary close to one hundred and…
````

**v28_anchor_range** (TR5 TR6 AN8)

````text
title:    Anchors
body:     One []{ann-start=a}two []{anchor-start=x}three $x^2$[]{ann-end=a} four.

          Five[]{anchor-end=x} six.
numbers:  a=1
markers:  body: One two three $x^2$[1] four. ¶ Five six.
bright:   a → "two " + "three " + "$x^2$"
anchor:   x (range, body) = "three $x^2$ four. ¶ Five"
fragment: x = <p>three <span class="math math-inline">x^2</span> four.</p><p>Five</p>
html has: <span class="anchor" id="anchor-x"></span>
````

**v29_anchor_block** (TR5 TR6 AN16)

````text
title:    Block anchors
body:     []{anchor-block=setup}## Setup

          []{anchor-block=build}```sh
          cargo build
          ```

          []{anchor-block=fig}![A cat](cat.png)
anchor:   setup (block, body) = "Setup"
anchor:   build (block, body) = "```sh⏎cargo build⏎```"
anchor:   fig (block, body) = "![A cat]"
fragment: setup = <h3>Setup</h3>
fragment: build = <pre><code>cargo build⏎</code></pre>
fragment: fig = <figure><img src="cat.png" alt="A cat"></figure>
html has: <h3 id="anchor-setup"
html has: id="anchor-build"
html has: id="anchor-fig"
````

**v30_anchor_marker_order** (TR6 W-NONCANON N-CANON)

````text
title:    Order
body:     []{ann-start=a}[]{anchor-start=k}Alpha beta[]{anchor-end=k}[]{ann-end=a} gamma.
numbers:  a=1
markers:  body: Alpha beta[1] gamma.
bright:   a → "Alpha beta"
anchor:   k (range, body) = "Alpha beta"
warnings: W-NONCANON
canonical body:
          []{anchor-start=k}[]{ann-start=a}Alpha beta[]{ann-end=a}[]{anchor-end=k} gamma.
````

**v31_transclusion_embed** (TR4 TR5 AN1 AN13)

````text
title:    Transclusion
body:     Before.

          []{ann-start=a}![](tx:01jfz3k2q8m4v7x9b2c5d8e1f0#margins)[]{ann-end=a}

          After.
numbers:  a=1
markers:  body: Before. ¶ [tx:01jfz3k2q8m4v7x9b2c5d8e1f0#margins][1] ¶ After.
bright:   a → "[tx:01jfz3k2q8m4v7x9b2c5d8e1f0#margins]"
html has: class="ann-seg tx"
html has: data-tx-entry="01jfz3k2q8m4v7x9b2c5d8e1f0"
html has: data-tx-anchor="margins"
````

**v32_citations_chicago** (B1 B4 B5 N-CITE AN12)

````text
title:    Citations
body:     Smith argues []{ann-start=a}this ![p. 45](cite:smith2020)[]{ann-end=a}. Doe disagrees ![](cite:doe2021).

          Again ![p. 45](cite:smith2020), but later ![p. 50](cite:smith2020).
(+ references part: doe2021, smith2020)
numbers:  a=1
markers:  body: Smith argues this [@smith2020, p. 45][1]. Doe disagrees [@doe2021]. ¶ Again [@smith2020, p. 45], but later [@smith2020, p. 50].
bright:   a → "this " + "[@smith2020, p. 45]"
cites:    b1 b2 b1 b3
list:     b1. smith2020, p. 45 (full note)
list:     b2. doe2021 (full note)
list:     b3. smith2020, p. 50 (short note)
bibliog.: doe2021, smith2020
html has: class="cite" href="#cite-b1"
html has: data-cite="b3"
html has: id="cite-b2"
html has: id="ref-smith2020"
html has: class="cite-list"
````

**v33_citation_locator_normalized** (B5 N-CITE)

````text
title:    Locators
body:     A ![p.  45 ](cite:smith2020) and B ![p. 45](cite:smith2020).
references:[smith2020]
          type = "book"
          title = "Margins and Meaning"
          author = [{family = "Smith", given = "Jane"}]
          issued = {date-parts = [[2020]]}
cites:    b1 b1
list:     b1. smith2020, p. 45 (full note)
````

**v34_citations_apa** (B4 B6; style: apa)

````text
title:    APA
body:     Smith argues this ![p. 45](cite:smith2020).
(+ references part: smith2020)
cites:    b1
html has: >(Smith, 2020, p. 45)</a>
html has: href="#ref-smith2020"
html has: class="bibliography"
html lacks: class="cite-list"
````

**v35_unused_reference_warning** (B1 W-REF-UNUSED)

````text
title:    Unused
body:     Only Smith ![](cite:smith2020).
(+ references part: doe2021, smith2020)
cites:    b1
bibliog.: doe2021, smith2020
warnings: W-REF-UNUSED
````

**v36_excerpt** (EX1 EX2 EX3 EX4 EX6 B1)

````text
title:    Excerpt
body:     As one essay puts it:

          ![](ex:q1)
(+ references part: essay2025, q1)
(+ excerpts part: capture q1; see the case file)
bibliog.: essay2025
excerpt:  q1: as of 2026-12-10, ref essay2025, media {'https://example.org/fig1.png': 'copy', 'https://example.org/ad.png': 'omit'}
          link https://example.org/essay#:~:text=The%20margin-,is%20where%20readers%20think,-.
html has: <blockquote cite="https://example.org/essay">
html has: src="q1-fig1.png"
html has: class="ex-omitted"
html has: <time datetime="2026-12-10">
html has: href="https://example.org/essay#:~:text=The%20margin-,is%20where%20readers%20think,-."
html has: href="https://web.archive.org/web/20261210140300/https://example.org/essay"
html lacks: src="https://example.org/fig1.png"
html lacks: src="https://example.org/ad.png"
````

**v37_excerpt_unused_warning** (EX3 W-EX-UNUSED)

````text
title:    Unused excerpt
body:     No excerpt placed.
(+ references part: essay2025, q2)
(+ excerpts part: capture q2; see the case file)
warnings: W-EX-UNUSED
````

**v38_header_fields** (A7)

````text
front:    id = "01jfz3k2q8m4v7x9b2c5d8e1f0"
          module = "core.blog@1"
          date = 2026-12-11
          draft = false
          tags = ["margins", "notes"]
          series = "on-writing"
          part = 2
          mood = "calm"

          [blog]
          theme-note = "a namespaced module key"
title:    Header fields
body:     Body.
meta:     title = Header fields
meta:     description = Body.
meta:     published = 2026-12-11
````

**v39_worked_example_3** (TR4 TR5 TR6 B1 B4 B5 EX1 EX3 A7 AN2 AN12 N-CITE)

````text
(source: examples/ex3-margins-and-sources.md, shown in §6.3)
numbers:  t1=1  n1=2  n2=3
markers:  title: Margins and sources[1]
markers:  body: Margin notes help readers [@smith2020, p. 45], though some disagree [@doe2021][2]. ¶ A margin is the space beside the text, where notes live[3] [@smith2020, p. 45]. ¶ An earlier post said it best: ¶ [tx:01jfz3k2q8m4v7x9b2c5d8e1f9#margins] ¶ And one essay puts it this way: ¶ [ex:q1]
bright:   t1 → "sources"
bright:   n1 → "some disagree " + "[@doe2021]"
bright:   n2 → "beside the text, where notes live"
anchor:   claim (block, body) = "Margin notes help readers [@smith2020, p. 45], though some disagree [@doe2021]."
anchor:   defn (range, body) = "A margin is the space beside the text"
fragment: claim = <p>Margin notes help readers <cite>(Smith, Margins and Meaning, p. 45)</cite>, though some disagree <cite>(Doe, Notes on Notes)</cite>.</p>
fragment: defn = <p>A margin is the space beside the text</p>
cites:    b1 b2 b1
list:     b1. smith2020, p. 45 (full note)
list:     b2. doe2021 (full note)
bibliog.: doe2021, essay2025, smith2020
excerpt:  q1: as of 2026-12-10, ref essay2025, media none
          link https://example.org/essay#:~:text=The%20margin-,is%20where%20readers%20think,-.
meta:     title = Margins and sources
meta:     description = Why margin notes help, with sources.
meta:     published = 2026-12-11
````

**v40_apa_adjacent_merge** (B6 N-CITE-GROUP; style: apa)

````text
title:    APA groups
body:     Margins help ![](cite:smith2020) ![p. 4](cite:doe2021) and also ![](cite:essay2025).
(+ references part: doe2021, essay2025, smith2020)
groups:   [smith2020 doe2021]
html has: <span class="cite-group" data-cite-refs="doe2021 smith2020">(<a class="cite" href="#ref-doe2021" id="cite-ref-2" data-cite-ref="doe2021" aria-describedby="reftext-doe2021">Doe, 2021, p. 4</a>; <a class="cite" href="#ref-smith2020" id="cite-ref-1" data-cite-ref="smith2020" aria-describedby="reftext-smith2020">Smith, 2020</a>)</span>
html has: >(Rivera, 2025)</a>
````

**v41_chicago_adjacent_unchanged** (B5 N-CITE-GROUP)

````text
title:    Chicago groups
body:     Margins help ![](cite:smith2020) ![p. 4](cite:doe2021) and also ![](cite:essay2025).
(+ references part: doe2021, essay2025, smith2020)
cites:    b1 b2 b3
groups:   [smith2020 doe2021]
html has: aria-describedby="cite-b1-text">[b1]</a> <a class="cite" href="#cite-b2"
html lacks: class="cite-group"
````

**v42_apa_no_merge_across_boundaries** (B6 N-CITE-GROUP AN12 TR6; style: apa)

````text
title:    No merge
body:     Comma ![](cite:smith2020), ![](cite:doe2021).

          Note []{ann-start=a}![](cite:smith2020)[]{ann-end=a} ![](cite:doe2021).

          Block end ![](cite:smith2020)

          ![](cite:doe2021) block start.

          Emphasis *![](cite:smith2020)* ![](cite:doe2021).

          Anchor ![](cite:smith2020) []{anchor-start=k}![](cite:doe2021) ![](cite:essay2025)[]{anchor-end=k}.
(+ references part: doe2021, essay2025, smith2020)
numbers:  a=1
bright:   a → "[@smith2020]"
anchor:   k (range, body) = "[@doe2021] [@essay2025]"
fragment: k = <p><cite>(Doe, 2021; Rivera, 2025)</cite></p>
groups:   [doe2021 essay2025]
html has: >(Smith, 2020)</a></span><span class="ann-seg">, </span>
html has: data-cite-refs="doe2021 essay2025"
````

**v43_apa_group_three_annotated** (B6 N-CITE-GROUP AN12 TR5; style: apa)

````text
title:    Three
body:     []{anchor-block=p}See []{ann-start=a}![](cite:smith2020)
          ![](cite:doe2021) ![](cite:essay2025)[]{ann-end=a}.
(+ references part: doe2021, essay2025, smith2020)
numbers:  a=1
markers:  body: See [@smith2020]⏎[@doe2021] [@essay2025][1].
bright:   a → "[@smith2020]⏎[@doe2021] [@essay2025]"
fragment: p = <p>See <cite>(Doe, 2021; Rivera, 2025; Smith, 2020)</cite>.</p>
groups:   [smith2020 doe2021 essay2025]
html has: <span class="ann-seg" data-ann="a"><span class="cite-group" data-cite-refs="doe2021 essay2025 smith2020">(
````

**v44_note_body_ids_distinct** (AN7; DEC-23)

````text
title:    Note ids
body:     []{ann-start=x}One[]{ann-end=x} and []{ann-start=x-body}two[]{ann-end=x-body}.
notes:    [^x]: First.
          [^x-body]: Second.
numbers:  x=1  x-body=2
markers:  body: One[1] and two[2].
bright:   x → "One"
bright:   x-body → "two"
html has: aria-describedby="ann-note-x_body"
html has: <span class="ann-note-body" id="ann-note-x_body">First.</span>
html has: aria-describedby="ann-note-x-body_body"
html has: <span class="ann-note-body" id="ann-note-x-body_body">Second.</span>
html has: <li class="ann-note" id="ann-note-x-body" data-ann-note="x-body">
html lacks: aria-describedby="ann-note-x-body"
html lacks: id="ann-note-x-body">First.
````

**v45_reference_text_ids_distinct** (B4; style: apa; DEC-23)

````text
title:    Reference ids
body:     One work ![](cite:smith) and another ![](cite:smith-text).
(+ references part: smith, smith-text)
html has: aria-describedby="reftext-smith"
html has: aria-describedby="reftext-smith-text"
html has: <li id="ref-smith"><span id="reftext-smith">
html has: <li id="ref-smith-text"><span id="reftext-smith-text">
html lacks: <span id="ref-smith-text">
html lacks: aria-describedby="ref-smith-text"
````

### 5.4 Model cases (editor to source, serializer)

`coverage` gives each ID's covered atoms as half-open atom-index ranges in one part, which is what the editor adapter hands to `serialize`.

**m01_serialize_cross_bold** (AN2 AN5 N-CANON)

````text
title:    Model case
body:     Plain **bold start** and after end.
coverage: {"a": [["body", 11, 26]]}   (atom ranges [from, to))
numbers:  a=1
bright:   a → "start" + " and after"
canonical body:
          Plain **bold []{ann-start=a}start** and after[]{ann-end=a} end.
````

**m02_discontiguous** (AN15 E-DISCONTIGUOUS)

````text
title:    Model case
body:     One two three four.
coverage: {"a": [["body", 0, 3], ["body", 8, 13]]}   (atom ranges [from, to))
errors:   E-DISCONTIGUOUS
````

**m03_cross_part_model** (E-CROSS-PART)

````text
title:    Model case
body:     One two three four.
coverage: {"a": [["title", 0, 5], ["body", 0, 3]]}   (atom ranges [from, to))
errors:   E-CROSS-PART
````

**m04_serialize_picture** (AN1 AN5 AN13 AN14 N-CANON)

````text
title:    Model case
body:     Intro.

          ![Cat](cat.png)

          Outro.
notes:    [^b]: Covers the picture.
          [^a]: Runs through the picture.
coverage: {"a": [["body", 3, 13]], "b": [["body", 6, 7]]}   (atom ranges [from, to))
numbers:  a=1  b=2
markers:  body: Intro. ¶ ![Cat][2] ¶ Outro.[1]
bright:   a → "ro." + "![Cat]" + "Outro."
bright:   b → "![Cat]"
canonical body:
          Int[]{ann-start=a}ro.

          []{ann-start=b}![Cat](cat.png)[]{ann-end=b}

          Outro.[]{ann-end=a}
````

**m05_serialize_tie** (AN17 N-TIE N-CANON)

````text
title:    Model case
body:     alpha beta gamma.
coverage: {"a": [["body", 0, 10]], "b": [["body", 0, 5]]}   (atom ranges [from, to))
numbers:  b=1  a=2
markers:  body: alpha[1] beta[2] gamma.
canonical body:
          []{ann-start=b}[]{ann-start=a}alpha[]{ann-end=b} beta[]{ann-end=a} gamma.
````

### 5.5 Invalid cases

Unless shown otherwise, each case has the title `Invalid` and a notes part containing `[^a]: Note A.`. Cases e03, e14 and e24 have no notes part, nor do the draft-3 cases e25–e29, e31–e36 and e38–e46 unless they show one. Cases with an excerpts part show only what is wrong with the capture; see the case files.

| Case | Covers | Source | Expected errors |
|---|---|---|---|
| e01_boundary_inside_formula | AN8 E-MATH | body: `[]{ann-start=a}Foo is a bar, and $a = b[]{ann-end=a} + d$.` | E-MATH |
| e02_boundary_inside_display_formula | AN8 E-MATH | body: `Text here.`<br>body: `$$`<br>body: `a + []{ann-start=a}b`<br>body: `$$`<br>body: `More[]{ann-end=a}.` | E-MATH |
| e03_missing_note | AN7 E-NOTE-MISSING | body: `X []{ann-start=a}y[]{ann-end=a}.` | E-NOTE-MISSING |
| e04_orphan_note | E-NOTE-ORPHAN | body: `X []{ann-start=a}y[]{ann-end=a}.`<br>notes: `[^z]: Nothing points here.` | E-NOTE-ORPHAN |
| e05_two_spans_one_id | AN15 E-DUP-ID | body: `[]{ann-start=a}one[]{ann-end=a} and []{ann-start=a}two[]{ann-end=a}.` | E-DUP-ID |
| e06_unmatched_start | E-UNMATCHED-START | body: `[]{ann-start=a}never closed.` | E-UNMATCHED-START |
| e07_unmatched_end | E-UNMATCHED-END | body: `closed but never opened[]{ann-end=a}.` | E-UNMATCHED-END |
| e08_end_before_start | E-END-BEFORE-START | body: `[]{ann-end=a}backwards[]{ann-start=a}.` | E-END-BEFORE-START |
| e09_cross_part | E-CROSS-PART | title: `Title []{ann-start=a}starts`<br>body: `ends[]{ann-end=a} here.` | E-CROSS-PART |
| e10_empty_span | E-EMPTY | body: `Here []{ann-start=a}[]{ann-end=a}nothing.` | E-EMPTY |
| e11_empty_across_blank_line | E-EMPTY | body: `First.[]{ann-start=a}`<br>body: `[]{ann-end=a}Second.` | E-EMPTY |
| e12_marker_in_note | E-NOTE-MARKER | body: `X []{ann-start=a}y[]{ann-end=a}.`<br>notes: `[^a]: Note with []{ann-start=b}marker[]{ann-end=b}.` | E-NOTE-MARKER |
| e13_boundary_inside_picture | AN1 E-ATOM | body: `![A []{ann-start=a}cat](cat.png) and more[]{ann-end=a}.` | E-ATOM |
| e14_malformed_token | E-LEX | body: `Bad []{ann-start=A1}token[]{ann-end=A1}.` | E-LEX |
| e15_duplicate_note | E-NOTE-DUP | body: `X []{ann-start=a}y[]{ann-end=a}.`<br>notes: `[^a]: One.`<br>notes: `[^a]: Two.` | E-NOTE-DUP |
| e16_note_disallowed_content | AN4 E-NOTE-CONTENT | body: `X []{ann-start=a}y[]{ann-end=a}.`<br>notes: `[^a]: Has a picture ![x](x.png).` | E-NOTE-CONTENT |
| e17_missing_body | E-ENV | title: `Only a title` | E-ENV |
| e18_note_syntax | E-NOTE-SYNTAX | body: `X []{ann-start=a}y[]{ann-end=a}.`<br>notes: `[^a]: Fine.`<br>notes: `stray text` | E-NOTE-SYNTAX |
| e19_parts_out_of_order | E-ENV | body: `Body first.`<br>title: `Title second` | E-ENV |
| e20_marker_splits_dollar_delimiter | AN8 E-MATH | body: `[]{ann-start=a}$[]{ann-end=a}$x$$` | E-MATH |
| e21_marker_inside_inline_code | AN16 E-CODE | body: ``Call `foo([]{ann-start=a}bar)` now[]{ann-end=a}.`` | E-CODE |
| e22_marker_inside_code_block | AN16 E-CODE | body: `## Setup []{ann-start=a}steps`<br>body: `````sh``<br>body: `cargo build[]{ann-end=a}`<br>body: `cargo test`<br>body: ``````` | E-CODE |
| e23_marker_splits_backticks | AN16 E-CODE | body: ``x `[]{ann-start=a}`code`` y[]{ann-end=a}.`` | E-CODE |
| e24_front_matter_not_toml | E-ENV | front matter: `format = blog-entry/1` | E-ENV |
| e25_anchor_inside_math | TR6 AN8 E-MATH | body: `Text $a []{anchor-start=x}+ b$ more[]{anchor-end=x}.` | E-MATH |
| e26_anchor_inside_code | TR6 AN16 E-CODE | body: ``Call `foo([]{anchor-start=x}bar)` now[]{anchor-end=x}.`` | E-CODE |
| e27_anchor_duplicate_id | TR6 E-DUP-ID | body: `[]{anchor-block=x}First.`<br>body: `[]{anchor-start=x}Second[]{anchor-end=x}.` | E-DUP-ID |
| e28_block_anchor_not_at_block_start | TR6 E-ANCHOR-BLOCK | body: `Some []{anchor-block=x}text.` | E-ANCHOR-BLOCK |
| e29_anchor_cross_part | TR6 E-CROSS-PART | title: `T []{anchor-start=x}x`<br>body: `y[]{anchor-end=x}.` | E-CROSS-PART |
| e30_anchor_in_notes | TR6 E-NOTE-MARKER | body: `X []{ann-start=a}y[]{ann-end=a}.`<br>notes: `[^a]: Note []{anchor-start=n}x[]{anchor-end=n}.` | E-NOTE-MARKER |
| e31_anchor_unmatched | TR6 E-UNMATCHED-START | body: `[]{anchor-start=x}open.` | E-UNMATCHED-START |
| e32_anchor_empty | TR6 E-EMPTY | body: `x []{anchor-start=e}[]{anchor-end=e}y` | E-EMPTY |
| e33_transclusion_inline | TR4 E-EMBED-INLINE | body: `See ![](tx:01jfz3k2q8m4v7x9b2c5d8e1f0#margins) here.` | E-EMBED-INLINE |
| e34_transclusion_bad_target | TR4 E-EMBED-SYNTAX | body: `![](tx:01jfz3k2q8m4v7x9b2c5d8e1f0)` | E-EMBED-SYNTAX |
| e35_embed_in_title | TR4 E-EMBED-PART | title: `![](tx:01jfz3k2q8m4v7x9b2c5d8e1f0#margins)`<br>body: `Body.` | E-EMBED-PART |
| e36_citation_key_missing | B1 E-REF-MISSING | body: `See ![](cite:nobody2000).` | E-REF-MISSING |
| e37_citation_in_note | AN4 E-NOTE-CONTENT | body: `X []{ann-start=a}y[]{ann-end=a} ![](cite:smith2020).`<br>notes: `[^a]: See ![](cite:smith2020).` | E-NOTE-CONTENT |
| e38_citation_in_title | B5 E-EMBED-PART | title: `Title ![](cite:smith2020)`<br>body: `Body ![](cite:smith2020).` | E-EMBED-PART |
| e39_references_invalid | B1 E-REF-SYNTAX | body: `See ![](cite:smith2020).`<br>references: [smith2020] without type | E-REF-SYNTAX |
| e40_citation_bad_key | B5 E-EMBED-SYNTAX | body: `See ![](cite:Smith!).` | E-EMBED-SYNTAX |
| e41_excerpt_missing | EX1 E-EX-MISSING | body: `![](ex:nope)` | E-EX-MISSING |
| e42_excerpt_media_unchosen | EX4 E-EX-MEDIA | body: `![](ex:q1)`<br>excerpts: capture q1: two images, no media items | E-EX-MEDIA |
| e43_excerpt_unsafe_html | EX4 E-EX-UNSAFE | body: `![](ex:q1)`<br>excerpts: capture q1: html with onclick and script | E-EX-UNSAFE |
| e44_excerpt_ref_missing | EX1 E-REF-MISSING | body: `![](ex:q1)`<br>excerpts: capture q1: ref = "nobody" | E-REF-MISSING |
| e45_excerpt_missing_field | EX6 E-EX-SYNTAX | body: `![](ex:q1)`<br>excerpts: capture q1: no captured | E-EX-SYNTAX |
| e46_header_wrong_type | A7 E-HEADER-TYPE | front matter: `part = "two"`<br>front matter: `draft = "yes"` | E-HEADER-TYPE |

### 5.6 Coverage matrix (from the runner)

AN6 is the suite itself, so it isn't listed. The N- rows are the derivation and escaping rules. AN19, and the browser halves of AN20, B5 and B6, are checked by `browser_check.mjs`.

```text
Coverage: 31 requirement IDs, 42 rules; uncovered: none
  AN1                  e13_boundary_inside_picture m04_serialize_picture v01_single_span v06_cover_picture v07_cover_inline_formula v08_cover_display_formula v09_title_annotation v10_part_order v18_cover_inline_code v24_worked_example_1 v25_cover_code_block v31_transclusion_embed
  AN2                  m01_serialize_cross_bold v02_crossing_ab v03_nesting v04_cross_bold v14_three_way_overlap v24_worked_example_1 v39_worked_example_3
  AN3                  v01_single_span v09_title_annotation v10_part_order v11_same_start_tie v13_out_of_order_numbers v24_worked_example_1
  AN4                  e16_note_disallowed_content e37_citation_in_note v16_note_rich_text v24_worked_example_1
  AN5                  m01_serialize_cross_bold m04_serialize_picture v20_noncanonical_accepted
  AN7                  e03_missing_note v01_single_span v16_note_rich_text v44_note_body_ids_distinct
  AN8                  e01_boundary_inside_formula e02_boundary_inside_display_formula e20_marker_splits_dollar_delimiter e25_anchor_inside_math v07_cover_inline_formula v08_cover_display_formula v19_dollar_not_math v21_formula_edges v24_worked_example_1 v28_anchor_range
  AN9                  v01_single_span v16_note_rich_text
  AN10                 v01_single_span v02_crossing_ab
  AN11                 v01_single_span v02_crossing_ab
  AN12                 v02_crossing_ab v03_nesting v12_identical_extent v13_out_of_order_numbers v14_three_way_overlap v24_worked_example_1 v32_citations_chicago v39_worked_example_3 v42_apa_no_merge_across_boundaries v43_apa_group_three_annotated
  AN13                 m04_serialize_picture v05_across_paragraphs v06_cover_picture v08_cover_display_formula v22_heading_through_code_block v24_worked_example_1 v31_transclusion_embed
  AN14                 m04_serialize_picture v03_nesting v13_out_of_order_numbers v24_worked_example_1
  AN15                 e05_two_spans_one_id m02_discontiguous
  AN16                 e21_marker_inside_inline_code e22_marker_inside_code_block e23_marker_splits_backticks e26_anchor_inside_code v17_escapes v18_cover_inline_code v22_heading_through_code_block v25_cover_code_block v29_anchor_block
  AN17                 m05_serialize_tie v11_same_start_tie v12_identical_extent
  AN18                 v10_part_order v24_worked_example_1
  AN20                 v24_worked_example_1 v26_meta_from_front_matter v27_meta_body_fallback
  TR4                  e33_transclusion_inline e34_transclusion_bad_target e35_embed_in_title v31_transclusion_embed v39_worked_example_3
  TR5                  v28_anchor_range v29_anchor_block v31_transclusion_embed v39_worked_example_3 v43_apa_group_three_annotated
  TR6                  e25_anchor_inside_math e26_anchor_inside_code e27_anchor_duplicate_id e28_block_anchor_not_at_block_start e29_anchor_cross_part e30_anchor_in_notes e31_anchor_unmatched e32_anchor_empty v28_anchor_range v29_anchor_block v30_anchor_marker_order v39_worked_example_3 v42_apa_no_merge_across_boundaries
  B1                   e36_citation_key_missing e39_references_invalid v32_citations_chicago v35_unused_reference_warning v36_excerpt v39_worked_example_3
  B4                   v32_citations_chicago v34_citations_apa v39_worked_example_3 v45_reference_text_ids_distinct
  B5                   e38_citation_in_title e40_citation_bad_key v32_citations_chicago v33_citation_locator_normalized v39_worked_example_3 v41_chicago_adjacent_unchanged
  B6                   v34_citations_apa v40_apa_adjacent_merge v42_apa_no_merge_across_boundaries v43_apa_group_three_annotated
  EX1                  e41_excerpt_missing e44_excerpt_ref_missing v36_excerpt v39_worked_example_3
  EX2                  v36_excerpt
  EX3                  v36_excerpt v37_excerpt_unused_warning v39_worked_example_3
  EX4                  e42_excerpt_media_unchosen e43_excerpt_unsafe_html v36_excerpt
  EX6                  e45_excerpt_missing_field v36_excerpt
  A7                   e46_header_wrong_type v38_header_fields v39_worked_example_3
  E-ENV                e17_missing_body e19_parts_out_of_order e24_front_matter_not_toml
  E-LEX                e14_malformed_token
  E-UNMATCHED-START    e06_unmatched_start e31_anchor_unmatched
  E-UNMATCHED-END      e07_unmatched_end
  E-END-BEFORE-START   e08_end_before_start
  E-DUP-ID             e05_two_spans_one_id e27_anchor_duplicate_id
  E-CROSS-PART         e09_cross_part e29_anchor_cross_part m03_cross_part_model
  E-MATH               e01_boundary_inside_formula e02_boundary_inside_display_formula e20_marker_splits_dollar_delimiter e25_anchor_inside_math
  E-CODE               e21_marker_inside_inline_code e22_marker_inside_code_block e23_marker_splits_backticks e26_anchor_inside_code
  E-ATOM               e13_boundary_inside_picture
  E-EMPTY              e10_empty_span e11_empty_across_blank_line e32_anchor_empty
  E-NOTE-MISSING       e03_missing_note
  E-NOTE-ORPHAN        e04_orphan_note
  E-NOTE-DUP           e15_duplicate_note
  E-NOTE-SYNTAX        e18_note_syntax
  E-NOTE-MARKER        e12_marker_in_note e30_anchor_in_notes
  E-NOTE-CONTENT       e16_note_disallowed_content e37_citation_in_note
  E-DISCONTIGUOUS      m02_discontiguous
  W-NONCANON           v11_same_start_tie v20_noncanonical_accepted v30_anchor_marker_order
  W-NOTE-EMPTY         v23_empty_note_warning
  N-ORDER              v10_part_order
  N-TIE                m05_serialize_tie v11_same_start_tie v12_identical_extent
  N-MARKER             v12_identical_extent v15_adjacent_spans v21_formula_edges
  N-ESC                v17_escapes
  N-ENV-ESC            v17_escapes
  N-CANON              m01_serialize_cross_bold m04_serialize_picture m05_serialize_tie v11_same_start_tie v20_noncanonical_accepted v30_anchor_marker_order
  N-META               v24_worked_example_1 v26_meta_from_front_matter v27_meta_body_fallback
  E-ANCHOR-BLOCK       e28_block_anchor_not_at_block_start
  E-EMBED-INLINE       e33_transclusion_inline
  E-EMBED-SYNTAX       e34_transclusion_bad_target e40_citation_bad_key
  E-EMBED-PART         e35_embed_in_title e38_citation_in_title
  E-REF-MISSING        e36_citation_key_missing e44_excerpt_ref_missing
  E-REF-SYNTAX         e39_references_invalid
  E-EX-MISSING         e41_excerpt_missing
  E-EX-SYNTAX          e45_excerpt_missing_field
  E-EX-MEDIA           e42_excerpt_media_unchosen
  E-EX-UNSAFE          e43_excerpt_unsafe_html
  E-HEADER-TYPE        e46_header_wrong_type
  W-REF-UNUSED         v35_unused_reference_warning
  W-EX-UNUSED          v37_excerpt_unused_warning
  N-CITE               v32_citations_chicago v33_citation_locator_normalized v39_worked_example_3
  N-CITE-GROUP         v40_apa_adjacent_merge v41_chicago_adjacent_unchanged v42_apa_no_merge_across_boundaries v43_apa_group_three_annotated
  AN19                 browser_check.mjs only (narrow-screen scroll)
  AN20                 + browser_check.mjs (notice shown and article hidden only without JS)
```

### 5.7 Checker scope

The checker implements **exactly** the envelope, the annotation and anchor tokens, the notes grammar, positions and gaps, validation, numbering (annotations and b-numbers), segments, numbers, focus sets, anchor coverage, fragments, the excerpt attribution link and the canonical serializer.

Its Markdown is a documented **subset**, which is enough to locate every atom:

- paragraphs, ATX headings and fenced code blocks;
- emphasis and strong, for delimiter runs of 1 or 2, with CommonMark flanking but simplified pairing;
- code spans and fenced code blocks as single atoms (AN16), inline links, images, backslash escapes, entities and raw HTML tags;
- the full §1.8 math rules.

Front matter and the data parts are parsed with Python's `tomllib`, for E-ENV, E-HEADER-TYPE, E-REF-…, E-EX-… and the page metadata. Formatted citation text is a stand-in for CSL (§7.3). E-EX-UNSAFE uses a deny list in place of the real sanitizer profile. Indented code blocks, lists, block quotes, tables and setext headings are not modelled. Their markers are syntax, so they don't change the annotation rules, but render-core must cover them in its own golden tests.

### 5.8 Porting to render-core

The `.case` files are the golden tests for render-core. Since DEC-14 D1 there is a single artifact, `render-core.wasm`, with no native build. The golden tests run each case through it and compare diagnostics, numbers, number positions, focus sets, b-numbers, citation groups, anchors, fragments and canonical output with the expectations.

**Determinism test.** The same `render-core.wasm` must give byte-identical results:

- **In both hosts.** Run every case in wasmtime (the site build) and in the browser through the jco bindings (the editor preview). The outputs compared are `serialize-entry` source, `render-preview` HTML, the diagnostics list (codes, locations, order) and the model JSON.
- **Across runs.** Repeated runs in the same host must also match. So no hash-map iteration order, clock, locale, random seed or host floating-point formatting may reach the output.

The test fails on any byte difference. It replaces draft 2's native-versus-WASM comparison. Formatted citation text is the exception: it is Hayagriva's CSL output, so render-core's own tests check it against the CSL test suite rather than these placeholders (§7.3). Cases added for real Markdown constructs (lists, block quotes, tables) should be added here first and run through the checker, so the spec, the checker and render-core stay in step.

*Amended by DEC-23 (2026-12-14):* the port exists. The runner in `crates/render-core/tests/conformance/` reads every `.case` in place and checks what `annref.py` checks, plus RT2, RT3 and the canonical form on every valid case. It runs natively (`cargo test -p render-core --test conformance`, for tests only) and on render-core.wasm in wasmtime (`cargo xtask conformance`), and the two must agree byte for byte; the jco half comes with the editor preview. Expectations for features a later phase builds are deferred by key (`DEFERRED_KEYS`) and by case (`DEFERRED_CASES`), naming the phase: citations, the citation list, the bibliography and excerpts in phase 10, fragments in phase 11. A deferred check must still fail, so a stale deferral is caught. Markdown beyond the checker's subset is tested by render-core's own goldens in `crates/render-core/tests/golden/markdown/` (§5.7).

---

## 6. Worked examples

### 6.1 Example 1: source → validated model → HTML

**Source:** §1.1 (`examples/ex1-on-margins.md`; it is canonical).

**Validated model** (output of `annref.py check`). Atom indices are per part; the body's first 16 atoms are "Readers skim. A ". Segment texts are quoted exactly, spaces included.

| ID | Part | Atoms [gs, ge) | Number | Number placed after | Bright segments when focused |
|---|---|---|---|---|---|
| t7 | title | [3, 10) | 1 | "margins" | "margins" |
| s2 | subtitle | [17, 32) | 2 | "beside the text" | "beside the text" |
| k3 | body | [28, 59) | 3 | "deep to go" | "lets them" (in bold) + " choose how " + "deep to go" |
| q9 | body | [49, 78) | 4 | "stays whole" | "deep to go" + ", and " + formula + " stays whole" |
| n5 | body | [79, 107) | 5 | "ends here" | "A second paragraph" + picture + "ends here" |
| p4 | body | [97, 98) | 6 | the picture | picture |

The body has 13 segments, each shown with its cover set:

- "Readers skim. A " {}
- **"margin note "** {}
- **"lets them"** {k3}
- " choose how " {k3}
- "deep to go" {k3 q9}
- ", and " {q9}
- formula `$e^{i\pi}+1=0$` {q9}
- " stays whole" {q9}
- "." {}
- "A second paragraph" {n5}
- picture {n5 p4}
- "ends here" {n5}
- "." {}

Bold marks the two segments inside `<strong>`. The numbers appear in the text in the order 3, 4, 6, 5 (AN14). Diagnostics: none.

**HTML** (output of `annref.py render`, unedited):

```html
<article class="ann-entry" data-ann-entry data-requires-js>
  <header>
    <h1 class="entry-title" data-ann-in="t7"><span class="ann-seg">On </span><span class="ann-seg" data-ann="t7">margins</span><sup class="ann-mark"><a class="ann-ref" id="ann-ref-t7" href="#ann-note-t7" data-ann-ref="t7" role="doc-noteref" aria-label="Note 1" aria-describedby="ann-note-t7_body">1</a></sup></h1>
    <p class="entry-subtitle" data-ann-in="s2"><span class="ann-seg">Why notes belong </span><span class="ann-seg" data-ann="s2">beside the text</span><sup class="ann-mark"><a class="ann-ref" id="ann-ref-s2" href="#ann-note-s2" data-ann-ref="s2" role="doc-noteref" aria-label="Note 2" aria-describedby="ann-note-s2_body">2</a></sup></p>
  </header>
  <div class="entry-body">
    <p data-ann-in="k3 q9"><span class="ann-seg">Readers skim. A </span><strong><span class="ann-seg">margin note </span><span class="ann-seg" data-ann="k3">lets them</span></strong><span class="ann-seg" data-ann="k3"> choose how </span><span class="ann-seg" data-ann="k3 q9">deep to go</span><sup class="ann-mark"><a class="ann-ref" id="ann-ref-k3" href="#ann-note-k3" data-ann-ref="k3" role="doc-noteref" aria-label="Note 3" aria-describedby="ann-note-k3_body">3</a></sup><span class="ann-seg" data-ann="q9">, and </span><span class="ann-seg" data-ann="q9"><span class="math math-inline">e^{i\pi}+1=0</span></span><span class="ann-seg" data-ann="q9"> stays whole</span><sup class="ann-mark"><a class="ann-ref" id="ann-ref-q9" href="#ann-note-q9" data-ann-ref="q9" role="doc-noteref" aria-label="Note 4" aria-describedby="ann-note-q9_body">4</a></sup><span class="ann-seg">.</span></p>
    <p data-ann-in="n5"><span class="ann-seg" data-ann="n5">A second paragraph</span></p>
    <div class="ann-blk" data-ann-in="n5 p4"><figure class="ann-seg" data-ann="n5 p4"><img src="margin.png" alt="A page with notes in the margin"></figure><sup class="ann-mark"><a class="ann-ref" id="ann-ref-p4" href="#ann-note-p4" data-ann-ref="p4" role="doc-noteref" aria-label="Note 6" aria-describedby="ann-note-p4_body">6</a></sup></div>
    <p data-ann-in="n5"><span class="ann-seg" data-ann="n5">ends here</span><sup class="ann-mark"><a class="ann-ref" id="ann-ref-n5" href="#ann-note-n5" data-ann-ref="n5" role="doc-noteref" aria-label="Note 5" aria-describedby="ann-note-n5_body">5</a></sup><span class="ann-seg">.</span></p>
  </div>
  <aside class="ann-notes" aria-label="Notes">
    <ol>
      <li class="ann-note" id="ann-note-t7" data-ann-note="t7">
        <button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note 1: highlight annotated text">1</button>
        <span class="ann-note-body" id="ann-note-t7_body">From Latin <em>margo</em>, &quot;edge&quot;.</span>
        <span class="ann-sr-only">Annotates: “margins”</span>
        <a class="ann-backref" href="#ann-ref-t7" aria-label="Back to note 1 in the text">↩</a>
      </li>
      <li class="ann-note" id="ann-note-s2" data-ann-note="s2">
        <button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note 2: highlight annotated text">2</button>
        <span class="ann-note-body" id="ann-note-s2_body">Tufte popularised this layout.</span>
        <span class="ann-sr-only">Annotates: “beside the text”</span>
        <a class="ann-backref" href="#ann-ref-s2" aria-label="Back to note 2 in the text">↩</a>
      </li>
      <li class="ann-note" id="ann-note-k3" data-ann-note="k3">
        <button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note 3: highlight annotated text">3</button>
        <span class="ann-note-body" id="ann-note-k3_body">Starts inside <strong>bold</strong> and ends after it.</span>
        <span class="ann-sr-only">Annotates: “lets them choose how deep to go”</span>
        <a class="ann-backref" href="#ann-ref-k3" aria-label="Back to note 3 in the text">↩</a>
      </li>
      <li class="ann-note" id="ann-note-q9" data-ann-note="q9">
        <button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note 4: highlight annotated text">4</button>
        <span class="ann-note-body" id="ann-note-q9_body">Crosses note 3 and covers <span class="math math-inline">e^{i\pi}+1=0</span> whole.</span>
        <span class="ann-sr-only">Annotates: “deep to go, and e^{i\pi}+1=0 stays whole”</span>
        <a class="ann-backref" href="#ann-ref-q9" aria-label="Back to note 4 in the text">↩</a>
      </li>
      <li class="ann-note" id="ann-note-n5" data-ann-note="n5">
        <button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note 5: highlight annotated text">5</button>
        <span class="ann-note-body" id="ann-note-n5_body">Runs across a picture into the next paragraph.</span>
        <span class="ann-sr-only">Annotates: “A second paragraph A page with notes in the margin ends here”</span>
        <a class="ann-backref" href="#ann-ref-n5" aria-label="Back to note 5 in the text">↩</a>
      </li>
      <li class="ann-note" id="ann-note-p4" data-ann-note="p4">
        <button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note 6: highlight annotated text">6</button>
        <span class="ann-note-body" id="ann-note-p4_body">Covers the picture only.</span>
        <span class="ann-sr-only">Annotates: “A page with notes in the margin”</span>
        <a class="ann-backref" href="#ann-ref-p4" aria-label="Back to note 6 in the text">↩</a>
      </li>
    </ol>
  </aside>
</article>
```

When the reader clicks number 4, `ann-focus.js` sets `data-ann-focus="q9"`. It then puts `data-ann-lit` on:

- the four segments whose `data-ann` contains `q9`, including the shared `deep to go`;
- the paragraph, through `data-ann-in~="q9"`;
- number 4;

and `data-ann-active` on note 4.

Everything else in the header and body dims, including the title, the subtitle, and "lets them" and " choose how ", which belong only to k3 (AN12, AN18). Nothing in the notes list dims. Note 4 is brought into view (beside the text, or by scrolling down to the notes list on a narrow screen), and keyboard focus moves to its toggle (AN11, AN19). A click anywhere else, or Escape, clears the focus.

### 6.2 Example 2: an illegal boundary (AN8)

```text
::: body
[]{ann-start=a}Foo is a bar, and $a = b[]{ann-end=a} + d$.
:::
```

- **L2** removes the markers. The clean text is `Foo is a bar, and $a = b + d$.`, with the start marker at offset 0 and the end marker at offset 24.
- **L3** finds the inline formula `$a = b + d$` at [18, 29).
- 18 < 24 < 29, so render-core reports:

```text
E-MATH end marker of 'a' falls inside math '$a = b + d$'
```

Nothing is rendered or published, and the editor shows the raw source with this diagnostic. The same source is case e01 and `examples/ex2-illegal-boundary.md`.

---

### 6.3 Example 3 (draft 3): anchors, transclusion, citations and an excerpt

**Source:** `examples/ex3-margins-and-sources.md` (canonical; also case v39). The front matter uses the A7 fields; the body is shown here, and the `references` and `excerpts` parts are in the file.

````text
::: body
[]{anchor-block=claim}Margin notes help readers ![p. 45](cite:smith2020), though []{ann-start=n1}some disagree ![](cite:doe2021)[]{ann-end=n1}.

[]{anchor-start=defn}A margin is the space []{ann-start=n2}beside the text[]{anchor-end=defn}, where notes live[]{ann-end=n2} ![p. 45](cite:smith2020).

An earlier post said it best:

![](tx:01jfz3k2q8m4v7x9b2c5d8e1f9#margins)

And one essay puts it this way:

![](ex:q1)
:::
````

**Validated model** (`annref.py check`; diagnostics: none):

- **Annotations:** t1=1 (title), n1=2, n2=3. n1 covers "some disagree" and the citation atom whole. n2 crosses the anchor `defn`: it starts inside it and ends after it.
- **Anchors:**
  - `claim` is a block anchor on paragraph 1 (atoms [0, 52)).
  - `defn` is a range anchor (atoms [52, 89)): "A margin is the space beside the text".
  - Their fragments (TR5):
    - `claim`: `<p>Margin notes help readers <cite>(Smith, Margins and Meaning, p. 45)</cite>, though some disagree <cite>(Doe, Notes on Notes)</cite>.</p>`
    - `defn`: `<p>A margin is the space beside the text</p>`
- **Citations:** `b1 b2 b1`. The third citation repeats key and locator, so it reuses b1. The citation list holds b1 (smith2020, p. 45, full) and b2 (doe2021, full).
- **Bibliography order:** doe2021, essay2025, smith2020. essay2025 is listed because it is excerpt q1's source.
- **Excerpt q1:** as of 2026-12-10, with link `https://example.org/essay#:~:text=The%20margin-,is%20where%20readers%20think,-.`
- **Head:** title "Margins and sources"; description from the front matter.

**HTML** (`annref.py render`, Chicago style, unedited; the build later completes the `tx` placeholder, §7.2):

```html
<article class="ann-entry" data-ann-entry data-requires-js>
  <header>
    <h1 class="entry-title" data-ann-in="t1"><span class="ann-seg">Margins and </span><span class="ann-seg" data-ann="t1">sources</span><sup class="ann-mark"><a class="ann-ref" id="ann-ref-t1" href="#ann-note-t1" data-ann-ref="t1" role="doc-noteref" aria-label="Note 1" aria-describedby="ann-note-t1_body">1</a></sup></h1>
  </header>
  <div class="entry-body">
    <p id="anchor-claim" data-ann-in="n1"><span class="ann-seg">Margin notes help readers </span><span class="ann-seg"><a class="cite" href="#cite-b1" id="cite-ref-1" data-cite="b1" aria-describedby="cite-b1-text">[b1]</a></span><span class="ann-seg">, though </span><span class="ann-seg" data-ann="n1">some disagree </span><span class="ann-seg" data-ann="n1"><a class="cite" href="#cite-b2" id="cite-ref-2" data-cite="b2" aria-describedby="cite-b2-text">[b2]</a></span><sup class="ann-mark"><a class="ann-ref" id="ann-ref-n1" href="#ann-note-n1" data-ann-ref="n1" role="doc-noteref" aria-label="Note 2" aria-describedby="ann-note-n1_body">2</a></sup><span class="ann-seg">.</span></p>
    <p data-ann-in="n2"><span class="anchor" id="anchor-defn"></span><span class="ann-seg">A margin is the space </span><span class="ann-seg" data-ann="n2">beside the text, where notes live</span><sup class="ann-mark"><a class="ann-ref" id="ann-ref-n2" href="#ann-note-n2" data-ann-ref="n2" role="doc-noteref" aria-label="Note 3" aria-describedby="ann-note-n2_body">3</a></sup><span class="ann-seg"> </span><span class="ann-seg"><a class="cite" href="#cite-b1" id="cite-ref-3" data-cite="b1" aria-describedby="cite-b1-text">[b1]</a></span><span class="ann-seg">.</span></p>
    <p data-ann-in=""><span class="ann-seg">An earlier post said it best:</span></p>
    <div class="ann-blk" data-ann-in=""><div class="ann-seg tx" data-tx-entry="01jfz3k2q8m4v7x9b2c5d8e1f9" data-tx-anchor="margins"><!-- build adds data-tx-src, data-tx-hash and the fallback copy (TR5) --></div></div>
    <p data-ann-in=""><span class="ann-seg">And one essay puts it this way:</span></p>
    <div class="ann-blk" data-ann-in=""><figure class="ann-seg ex" data-ex="q1"><blockquote cite="https://example.org/essay"><p>The margin is where readers think.</p></blockquote><figcaption class="ex-attr">Source: <a href="https://example.org/essay#:~:text=The%20margin-,is%20where%20readers%20think,-.">Thinking in the Margin</a>, as of <time datetime="2026-12-10">2026-12-10</time>.</figcaption></figure></div>
  </div>
  <aside class="ann-notes" aria-label="Notes">
    <ol>
      <li class="ann-note" id="ann-note-t1" data-ann-note="t1">
        <button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note 1: highlight annotated text">1</button>
        <span class="ann-note-body" id="ann-note-t1_body">Each source is listed at the end.</span>
        <span class="ann-sr-only">Annotates: “sources”</span>
        <a class="ann-backref" href="#ann-ref-t1" aria-label="Back to note 1 in the text">↩</a>
      </li>
      <li class="ann-note" id="ann-note-n1" data-ann-note="n1">
        <button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note 2: highlight annotated text">2</button>
        <span class="ann-note-body" id="ann-note-n1_body">Covers a citation whole.</span>
        <span class="ann-sr-only">Annotates: “some disagree”</span>
        <a class="ann-backref" href="#ann-ref-n1" aria-label="Back to note 2 in the text">↩</a>
      </li>
      <li class="ann-note" id="ann-note-n2" data-ann-note="n2">
        <button type="button" class="ann-note-toggle" aria-pressed="false" aria-label="Note 3: highlight annotated text">3</button>
        <span class="ann-note-body" id="ann-note-n2_body">Crossed by the anchor <code>defn</code>.</span>
        <span class="ann-sr-only">Annotates: “beside the text, where notes live”</span>
        <a class="ann-backref" href="#ann-ref-n2" aria-label="Back to note 3 in the text">↩</a>
      </li>
    </ol>
  </aside>
  <section class="cite-list" aria-labelledby="cite-list-h">
    <h2 id="cite-list-h">Citations</h2>
    <ol>
      <li id="cite-b1" data-cite="b1"><span class="cite-label">b1.</span> <span class="cite-text" id="cite-b1-text">Jane Smith, Margins and Meaning (2020), p. 45.</span> <a class="cite-back" href="#cite-ref-1" aria-label="Back to citation b1 in the text">↩</a></li>
      <li id="cite-b2" data-cite="b2"><span class="cite-label">b2.</span> <span class="cite-text" id="cite-b2-text">John Doe, Notes on Notes (2021).</span> <a class="cite-back" href="#cite-ref-2" aria-label="Back to citation b2 in the text">↩</a></li>
    </ol>
  </section>
  <section class="bibliography" aria-labelledby="bib-h">
    <h2 id="bib-h">Bibliography</h2>
    <ul>
      <li id="ref-doe2021"><span id="reftext-doe2021">Doe, John. Notes on Notes. 2021.</span></li>
      <li id="ref-essay2025"><span id="reftext-essay2025">Rivera, Ana. Thinking in the Margin. 2025. https://example.org/essay</span></li>
      <li id="ref-smith2020"><span id="reftext-smith2020">Smith, Jane. Margins and Meaning. 2020.</span></li>
    </ul>
  </section>
  <div class="cite-pop" id="cite-pop" role="tooltip" aria-hidden="true" hidden></div>
</article>
```

## 7. Draft-3 additions

This section adds anchors, transclusion embeds, citations, the `references` and `excerpts` parts, and the entry header fields. It keeps draft 2's design throughout:

- zero-width L2 tokens are removed before Markdown parsing;
- positions are gaps between atoms;
- indivisible atoms are covered whole or not at all (AN8, AN16);
- each entry is one file with TOML front matter.

Worked example 3 (§6.3, `examples/ex3-margins-and-sources.md`) uses all of these together.

### 7.1 Anchors (TR6)

**Syntax.** Anchors are author-placed L2 tokens of the same form as annotation markers:

| Token | Meaning |
|---|---|
| `[]{anchor-start=ID}` … `[]{anchor-end=ID}` | a **range anchor**: the atoms between the two markers |
| `[]{anchor-block=ID}` | a **block anchor**: the whole block that starts at the token's offset |

Example line: `[]{anchor-start=defn}A margin is the space beside the text[]{anchor-end=defn}, where notes live.`

**IDs.**

- Anchor IDs use the annotation ID syntax `[a-z][a-z0-9-]{0,31}`.
- They are unique within the entry, and so within its page: range and block anchors share one namespace (E-DUP-ID).
- That namespace is separate from annotation IDs.
- The author names an anchor; the editor suggests a name and checks that it's unique.
- Anchor IDs are stable, because other pages refer to them (`tx:…#ID`).

**Rules.** Anchors follow the annotation markers' rules exactly:

- A marker offset maps to a gap (§1.7). Inside a formula it is E-MATH (AN8), inside code E-CODE (AN16), inside any other atom E-ATOM.
- Range-anchor markers pair like annotation markers (E-UNMATCHED-START, E-UNMATCHED-END, E-END-BEFORE-START).
- An anchor stays in one part (E-CROSS-PART) and covers at least one atom (E-EMPTY).
- Anchors are allowed in the title, the subtitle and the body. In the notes they are E-NOTE-MARKER; the data parts aren't lexed.

**Block anchors.**

- A block anchor's offset must equal a block's **start offset**: the first character of the block's first line, after any container prefixes (such as a block quote's `>` or a list item's `-`, with the space after them) and indentation. Examples: the `#` of a heading, the opening fence of a code block, the `!` of a picture paragraph, the first character of a paragraph. Any other offset is E-ANCHOR-BLOCK.
- The anchor names the **outermost** block that starts at that offset. For a list that is the list itself, not its first item; to anchor a single item, use a range anchor.
- *Amended by DEC-23 (2026-12-14), as the reference checker reports:* a block anchor at a list item other than a list's first, at a table cell, or at the first paragraph of a tight list item is E-ANCHOR-BLOCK. The editor doesn't offer a block anchor there.
- In the editor a block anchor stays attached to its block as the block is edited (§7.7), which is why it is a separate form from "a range around the block".

**Interaction with annotations.**

- Anchors and annotations are independent. An anchor may nest in, cross, contain or coincide with annotation spans and other anchors.
- Anchors never change annotation numbers, cover sets or focus sets, and readers never see them.
- At a shared offset the canonical order is §1.9 rule 3, so an anchor encloses an annotation with the same extent (v30).

**Markup.**

- A range anchor renders as an empty `<span class="anchor" id="anchor-ID"></span>` immediately before its first atom. That position is a segment boundary (§3.1).
- A block anchor adds `id="anchor-ID"` to its block element: `div.ann-blk` for pictures, formulas, code blocks and embeds.
- Anchor ends have no markup.
- Either way, `page/#anchor-ID` links to the anchored place.

**Fragment profile (TR5).** The fallback copy of an anchor is the HTML of its atoms, rendered as follows:

- Every block the anchor touches keeps its block element; a partly covered block holds only its covered atoms.
- There are no annotation wrappers, numbers, note links or anchor spans.
- Formulas pass through as `.math`, and inline code and pictures as they are. *Amended by DEC-30 (2026-12-19):* "as they are" holds for the fragment and for `fragments.json`. In a copy the build inserts on another page, a relative picture `src` becomes `data-tx-src` followed by the `src`, so it names the file the source page publishes, and a picture with neither `width` nor `height` gets that file's size. URLs, absolute paths and fragment-only `src` stay. `data-tx-hash` is still the hash of the copy as `fragments.json` holds it, and `tx-refresh.js` must rebase a fetched copy's pictures the same way (phase 28; 01 §3.3). Only pictures are rewritten; links, `srcset`, `video` and `source` are open (phase 28). The conformance runner compares case v29's fragment in this form; no case changed.
- Citations become plain text in the site style's short in-text form, wrapped in `<cite>`, with no b-number and no pop-up. The b-sequence belongs to the source page. *Amended by DEC-28 (2026-12-17):* in APA the parenthetical, one `<cite>` per group; in Chicago the short note in parentheses without its final period, as the reference checker writes them. The text is CSL's, so a Chicago `<cite>` keeps the `<i>` around a title.
- A transclusion inside the anchor becomes `<p class="tx-ref" data-tx-entry=… data-tx-anchor=…>`, which the build turns into a link to its source. Only one level is expanded, so transclusion cycles are impossible. *Amended by DEC-28 (2026-12-17):* until a design gives the link's text, the build leaves the `p.tx-ref` as it is.
- An excerpt inside the anchor becomes its `<blockquote>` copy.
- *Amended by DEC-28 (2026-12-17):* raw HTML inside the anchor goes through the `module` sanitizer profile with no custom elements, so the copy's tags are balanced (01 §3.3); DEC-25 also drops its `id`, `name` and runtime vocabulary.

Cases v28, v29 and v39 check fragments exactly.

**Editor warning (TR6).** The SiteIndex knows every `tx:` reference (01 §3.3), so the editor warns before an anchor that other pages use is renamed or deleted.

### 7.2 Transclusion embeds (TR1–TR6)

**Syntax.** A transclusion is an image atom with the reserved scheme `tx:`, alone in a body paragraph:

```text
![](tx:01jfz3k2q8m4v7x9b2c5d8e1f9#margins)
```

- `ENTRY` is the source entry's stable `id` (§7.6, 01 §5.1), and `ANCHOR` is an anchor ID in that entry.
- Only entries can be named, so a source is always on this site (TR4), and the reference survives the source page moving.
- The alt text is empty.
- Errors: E-EMBED-INLINE (not alone in its paragraph), E-EMBED-SYNTAX, E-EMBED-PART (outside the body).
- A missing source entry or anchor is a site-level check, outside the single-file checker. The build reports W-TX-MISSING and renders the TR2 message, in the editor too (01 §3.3).
- An annotation can cover a transclusion whole (v31). An anchor can include one, and in a fragment it becomes a link (§7.1).

**The fallback copy (TR5) lives only in the build output, never in the source.**

- Storing it in the entry would freeze it (against TR1) and create a second copy that must be kept in sync.
- Every save rebuilds the whole site (DEC-14 D5), so the copy is fresh at every publish.
- In the editor preview, the copy comes from the snapshot SiteIndex (DEC-10).

**Markup.** render-core's entry renderer emits the placeholder:

```html
<div class="ann-blk" data-ann-in="a">
  <div class="ann-seg tx" data-ann="a" data-tx-entry="01jfz3k2q8m4v7x9b2c5d8e1f9" data-tx-anchor="margins">
    <!-- the build adds data-tx-src, data-tx-hash and the fallback copy -->
  </div>NUMBERS
</div>
```

The site build then completes it:

- It resolves `data-tx-src` to a **page-relative** URL (`../on-margins/`, 05 B9) and adds `data-tx-hash`.
- It inserts the source anchor's fragment-profile HTML as the copy, which is shown from first paint (TR5).
- On the source side, it writes the page's `fragments.json` (`{anchor: {hash, html}}`, a reserved host output name, 05 B26).
- *Amended by DEC-28 (2026-12-17):* `data-tx-hash` is `sha256-` plus the lowercase hex SHA-256 of the copy's HTML, the string `fragments.json` holds. A missing entry or anchor, a draft source, a source with errors and an anchor whose copy can't be made (a citation or sanitizer limit) get the TR2 message instead of a copy, with the link only when the anchor alone is gone, and W-TX-MISSING. In the publish profile the warning doesn't tell a draft from a missing entry (04 T4.7). Without a loaded site the placeholder stays as it is, with no warning.

The runtime `tx-refresh.js` (01 §3.3; TR1, TR3) may only replace the **children** of `div.tx`, never the element itself. The annotation attributes on it then survive, as they do around KaTeX (§3.5).

- When the source is deleted, the children become `<p class="tx-missing" role="note">` with a link to the source page if it still exists (TR2).
- On a network failure the copy stays.

### 7.3 Citations (B4–B6)

**Syntax.** A citation is an inline image atom with the reserved scheme `cite:`. Its image description is the optional **locator**:

```text
Margin notes help readers ![p. 45](cite:smith2020), though some disagree ![](cite:doe2021).
```

- `KEY` names an item in the `references` part (E-REF-MISSING otherwise).
- The locator is plain text (`p. 45`, `pp. 33–35`, `chap. 2`): backslash escapes are resolved and runs of whitespace collapse to one space.
- One citation atom cites one source.
- Citations appear only in the body. They are not allowed in the title or subtitle (E-EMBED-PART), which keeps head metadata and the b-sequence simple. In notes, images are already E-NOTE-CONTENT, which enforces AN4's "no citations in notes".
- A citation is one atom, so an annotation covers it whole or not at all (v32).

**Style (B4).** Site-wide: `citation-style = "chicago"` (notes-bibliography) or `"apa"` in the site configuration (01 §5.1); never per entry. render-core formats with Hayagriva and the official CSL styles (01 §3.1). The checker's formatted strings (for example "Jane Smith, Margins and Meaning (2020), p. 45.") are stand-ins: they let the cases check numbering and markup, but the real text is CSL output. *Amended by DEC-27 (2026-12-17):* until a site configuration is loaded, Chicago is used. From CSL's output render-core writes only `<i>`, `<b>`, `<sup>` and `<sub>`; URLs and DOIs stay text. A style that can't load is E-CITE-ENGINE, an error the checker doesn't model.

**Numbering (N-CITE, B5).**

- Citations get b-numbers in body order: b1, b2, ….
- The sequence is separate from annotation numbers, which don't change.
- A citation with the same key **and** the same locator reuses its b-number; a different locator gets a new one.
- A source's first b-number uses Chicago's full note, and its later b-numbers use the short note (v32: `b1 b2 b1 b3`, with b3 short).
- In APA mode the numbers exist in the model but are never shown.

**Adjacent citations (DEC-15).** Two citation atoms are **adjacent** when **all** of these hold:

1. They are in the same block. A block boundary always separates citations.
2. Every atom between them is whitespace: a space, a tab or a soft line break. Any other content stops a group, including punctuation (`![](cite:a), ![](cite:b)` doesn't merge).
3. They, and the whitespace between them, have the same inline element path (the same `em`, `strong` and link instances) and the same annotation cover set. So an annotation boundary between them stops a group, as does emphasis around only one of them.
4. No range-anchor boundary (start or end) falls between them, so a group never straddles an anchor's edge.

A **group** is a maximal chain of adjacent citations; a single citation is not a group. Grouping doesn't depend on the style, so segments and focus sets are the same in APA and Chicago (N-CITE-GROUP).

Citations that are not adjacent render separately, each with its own parentheses, with the source text between them unchanged.

- **APA.** A group renders as **one parenthetical**: `(Doe, 2021, p. 4; Smith, 2020)`.
  - The members go to CSL as one citation cluster, so the style decides their order and any collapsing. APA 7 orders by author and collapses repeated authors ("Smith, 2020, 2021"). DEC-15's example "(Smith, 2020; Doe, 2021)" therefore renders as "(Doe, 2021; Smith, 2020)". *Amended by DEC-27 (2026-12-17):* with DEC-16's group delimiter ", ", Hayagriva also joins different authors with ", ", so render-core puts "; " back before a member that shows its names: "(Doe, 2021; Smith, 2020, 2021)". When Hayagriva 0.10.1 leaves a member of a group without text, that citation is taken from a run with grouping off, so no link is empty: "(Smith, n.d.; Smith, n.d.; Smith, 2020)". Authors who share a surname, and one author's undated works, aren't yet told apart as APA 7 asks (a Hayagriva limit, pinned in render-core's CSL goldens).
  - The checker's stand-in sorts by family name, year and title, and doesn't collapse.
  - The whitespace between members is absorbed into the group.
- **Chicago.** Unchanged: each member keeps its own b-number marker, with the whitespace between them kept (`[b1] [b2]`).

**Group markup (APA).** The group is one segment (`span.ann-seg`), holding:

```html
<span class="cite-group" data-cite-refs="doe2021 smith2020">(<a class="cite" href="#ref-doe2021" id="cite-ref-2"
  data-cite-ref="doe2021" aria-describedby="reftext-doe2021">Doe, 2021, p. 4</a>; <a class="cite"
  href="#ref-smith2020" id="cite-ref-1" data-cite-ref="smith2020" aria-describedby="reftext-smith2020">Smith, 2020</a>)</span>
```

- The parentheses and the semicolon separators are text outside the links.
- `data-cite-refs` lists the members in rendered order.
- Each member is its own link, keeping its `cite-ref-N` from body order.

**Pop-ups for a group.** Each member link behaves like a single citation marker: hover, click, tap or focus on "Doe, 2021, p. 4" shows Doe's reference. Keyboard users tab through the members one by one. `cite-popup.js` needs no change. The browser check verifies this on v40.

**Fragments.** In the fragment profile (§7.1), an APA group becomes one `<cite>(…; …)</cite>`; in Chicago, one `<cite>` per member. Because no anchor boundary can fall inside a group, a fragment never splits one (v42, v43).

**Markup.**

| Thing | Markup |
|---|---|
| Chicago marker | `<a class="cite" href="#cite-b1" id="cite-ref-1" data-cite="b1" aria-describedby="cite-b1-text">[b1]</a>`, inside its segment span. `cite-ref-N` counts citation atoms in body order, so a repeated b-number still has a unique `id`. |
| APA marker | `<a class="cite" href="#ref-smith2020" id="cite-ref-1" data-cite-ref="smith2020" aria-describedby="reftext-smith2020">(Smith, 2020, p. 45)</a>` |
| Citation list (Chicago only) | `<section class="cite-list" aria-labelledby="cite-list-h"><h2 id="cite-list-h">Citations</h2><ol>`, then per b-number `<li id="cite-b1" data-cite="b1"><span class="cite-label">b1.</span> <span class="cite-text" id="cite-b1-text">NOTE</span> <a class="cite-back" href="#cite-ref-1" aria-label="Back to citation b1 in the text">↩</a></li>`. The list is labelled "Citations", not "Notes" (05 B31). |
| Bibliography (both styles) | `<section class="bibliography" aria-labelledby="bib-h"><h2 id="bib-h">Bibliography</h2><ul>` (APA: "References"), then per item `<li id="ref-KEY"><span id="reftext-KEY">ENTRY</span></li>`. It lists every item in the `references` part, in the style's order; the checker sorts by family name, year and title. |
| Pop-up | one per entry: `<div class="cite-pop" id="cite-pop" role="tooltip" aria-hidden="true" hidden></div>` |

- **DOM order:** header, body, notes aside, citation list, bibliography, pop-up. So the list and the bibliography sit at the bottom of the entry (B5).
- **Copy:** "Citations", "Bibliography", "References" and "↩" are placeholder copy.
- **Screen readers.** The marker's `aria-describedby` gives screen readers the citation text on focus. The visual pop-up is therefore `aria-hidden`, so nothing is read twice.
- *Amended by DEC-23 (2026-12-14):* a bibliography item's text is `reftext-KEY`; it was `ref-KEY-text`, which equals the item id `ref-KEY` of a key ending in `-text` (keys `smith` and `smith-text`), since a RefKey may hold `-` and `_`. `ref-` and `reftext-` differ at their fourth character, so no pair of keys can make two ids equal (v45). Case v40 and `browser_check.mjs` were updated to match, with the user's approval.

**Pop-up behaviour (B5, B6).** `cite-popup.js` (below) copies the text of the element named by the marker's `aria-describedby` (the list entry in Chicago, the bibliography entry in APA) into the shared pop-up.

| Event | Effect |
|---|---|
| Mouse hovers a marker | Open. Moving the pointer into the pop-up keeps it open (WCAG 1.4.13, hoverable); leaving both closes it. |
| Click on a marker (mouse or Enter) | Open, **without navigating**: the page doesn't scroll (B5). |
| Tap on a marker (touch) | Open; a second tap on it, or a tap elsewhere, closes it. |
| Keyboard focus on a marker | Open; blur or Escape closes it. |
| Click or tap anywhere else; window resize | Close |

- **Placement.** The script sets `--cite-x` and `--cite-y` on the pop-up (the marker's bottom-left corner, relative to the entry root). The Figma CSS places the pop-up from them.
- **Annotation focus.** A click on a citation marker counts as a click elsewhere, so it clears any annotation focus (AN18). A citation marker inside a focused span is lit like any other segment.
- **Without JavaScript.** The pop-up is hidden along with the article (AN20). For crawlers, the markers are links to the list or the bibliography.

```js
// cite-popup.js: citation pop-ups (B5, B6). Hover (mouse), tap (touch) and keyboard focus open
// the pop-up; leaving it, a tap or click elsewhere, blur or Escape close it. The page never
// scrolls. The script only fills, shows and hides the shared .cite-pop element and sets two
// custom properties for its placement; its look comes from the Figma CSS.
(() => {
  for (const root of document.querySelectorAll("[data-ann-entry]")) {
    const pop = root.querySelector(".cite-pop");
    if (!pop) continue;
    let owner = null, touch = false;
    const open = (a) => {
      const src = document.getElementById(a.getAttribute("aria-describedby"));
      pop.replaceChildren(...[...src.childNodes].map((n) => n.cloneNode(true)));
      const r = a.getBoundingClientRect(), box = root.getBoundingClientRect();
      pop.style.setProperty("--cite-x", `${r.left - box.left}px`);
      pop.style.setProperty("--cite-y", `${r.bottom - box.top}px`);
      pop.hidden = false;
      owner = a;
    };
    const close = () => { pop.hidden = true; owner = null; };
    const marker = (t) => (t instanceof Element ? t.closest(".cite") : null);

    root.addEventListener("pointerover", (e) => {
      const a = marker(e.target);
      if (a && e.pointerType === "mouse" && root.contains(a)) open(a);
    });
    root.addEventListener("pointerout", (e) => {           // hoverable: moving into the pop-up keeps it
      if (e.pointerType !== "mouse" || !owner || touch) return;
      const to = e.relatedTarget;
      if (to instanceof Node && (owner.contains(to) || pop.contains(to))) return;
      if (marker(e.target) === owner || pop.contains(e.target)) close();
    });
    document.addEventListener("pointerdown", (e) => { touch = e.pointerType === "touch"; }, true);
    document.addEventListener("click", (e) => {
      const a = marker(e.target);
      if (a && root.contains(a)) {
        e.preventDefault();                                // no jump to the list: the page stays put
        if (touch && owner === a) close(); else open(a);
        return;
      }
      if (owner && !pop.contains(e.target)) close();       // a tap or click elsewhere
    });
    root.addEventListener("focusin", (e) => {             // keyboard focus (a tap is handled by click)
      const a = marker(e.target);
      if (a && !touch) open(a);
    });
    root.addEventListener("focusout", (e) => { if (marker(e.target) === owner && !touch) close(); });
    document.addEventListener("keydown", (e) => {
      touch = false;
      if (e.key === "Escape" && owner) close();
    });
    addEventListener("resize", () => { if (owner) close(); });
  }
})();
```

### 7.4 The `references` part (B1, B4)

The part holds the TOML form of CSL-JSON:

- Each top-level table is one CSL item.
- The table key is the item's CSL `id`, which is the citation key. It uses the `RefKey` syntax, so it is also a bare TOML key and safe in HTML ids.
- Fields are CSL-JSON variables with the same names and value shapes: strings, numbers, arrays of name tables, and `issued = {date-parts = [[2020, 5]]}`. `type` (a CSL type) is required (E-REF-SYNTAX).
- render-core maps the tables to CSL-JSON one for one before calling Hayagriva. This is the "CSL-JSON mapping" spike item in 01 §3.1.

```toml
[smith2020]
type = "book"
title = "Margins and Meaning"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2020]]}
```

**Why TOML rather than JSON:**

- The file then has one data syntax, the same as the front matter.
- TOML allows comments, and its line-based layout diffs well in git.
- The mapping to CSL-JSON is mechanical.

TOML has no null; an absent field simply has no value.

**Round trip.** render-core keeps the part's text verbatim (RT2). The editor's reference form appends new items at the end and rewrites a changed item in place, keeping its field order.

**Use.** Every item appears in the bibliography. An item that is neither cited nor an excerpt's source raises W-REF-UNUSED. References are per entry in this spec; a site-wide library (05 B30) is open question 2.

### 7.5 The `excerpts` part (EX1–EX6): iteration 2 for editor support; format stable

**Status (DEC-15).** External excerpts are deferred to iteration 2 for the editor and fetching: fetch, sanitizing, selectors, re-check and editor UI. The storage format and validation below are final, so iteration 1 already reads, validates and renders `excerpts` parts, and files written later stay compatible.

Each top-level table is one **capture**, keyed by its capture ID (annotation ID syntax). The fields follow the W3C Web Annotation model as Hypothesis uses it (EX6), with the stored copy added.

| Field | Type | Meaning | Web Annotation / Hypothesis |
|---|---|---|---|
| (table key) | ID | capture ID, used as `ex:ID` | annotation `id` |
| `ref` | string | key of the source's item in `references` (EX1: "the source website is added as a reference") | — |
| `source` | http(s) URL | the page the passage came from | `target.source` |
| `captured` | TOML date-time or date | when the stored copy was taken; shown as "as of" (EX3) | `created` |
| `archive` | URL, optional | an archived copy, e.g. the Wayback Machine (EX2) | — |
| `html` | string (a TOML multi-line literal) | the **sanitized HTML copy** of the passage. HTML rather than Markdown, because it is what the one sanitizer's excerpt profile produces at ingestion (EX4, 05 S6), and it keeps the passage's structure and media. | none: Hypothesis stores no copy (EX6 note) |
| `selector.quote` | `{exact, prefix, suffix}` | text quote (EX2) | `TextQuoteSelector` |
| `selector.position` | `{start, end}`, optional | text position | `TextPositionSelector` |
| `selector.range` | `{startContainer, startOffset, endContainer, endOffset}`, optional | structural range (element paths + offsets) | `RangeSelector` (Hypothesis's form) |
| `document` | `{title, canonical, doi, …}`, optional | document metadata: title, canonical link, identifiers such as DOI or citation meta tags | Hypothesis `document` |
| `media` | array of `{src, choice, file}` | the **per-item media choice** (EX4): `choice = "copy"` with `file` (the copy stored next to the entry), or `choice = "omit"` | — |

- **Required fields.** `ref`, `source`, `captured`, `html` and `selector.quote.exact` are required (E-EX-SYNTAX). Every `img`, `video`, `audio` or `source` element in `html` needs a `media` item (E-EX-MEDIA), so hotlinking can't happen by default.
- **Sanitized at ingestion.** The `html` must already be sanitized (E-EX-UNSAFE). *Amended by DEC-27 (2026-12-17):* render-core checks it with the excerpt profile's `assert_policy` after media handling. A media item's `file` is a safe relative path with no `#` or `%`, and `source` and `archive` are http(s) URLs (E-EX-SYNTAX).
- **Not stored here.** The last-checked time and the re-check status are editor state (05 B14). The "check sources" action (EX3) compares the stored quote with the re-fetched page and asks the author before replacing the copy.
- **Iteration 1.** S11 (05) proposes manual paste only; the part format is the same either way.

**Placement.** `![](ex:ID)`, alone in a body paragraph (E-EMBED-INLINE, E-EX-MISSING). A stored capture that isn't placed raises W-EX-UNUSED. Readers always see the stored copy; nothing refreshes it live (EX3).

```html
<div class="ann-blk" data-ann-in="">
  <figure class="ann-seg ex" data-ex="q1">
    <blockquote cite="https://example.org/essay">…stored HTML, media rewritten…</blockquote>
    <figcaption class="ex-attr">Source: <a href="https://example.org/essay#:~:text=The%20margin-,is%20where%20readers%20think,-.">Thinking in the Margin</a> (<a href="https://web.archive.org/web/20261210140300/https://example.org/essay">archived copy</a>), as of <time datetime="2026-12-10">2026-12-10</time>.</figcaption>
  </figure>
</div>
```

**Attribution (EX2, EX3, EX4)** is added automatically:

- **Link.** A browser "link to text" URL: `source` without its fragment, then `#:~:text=`, then `[prefix-,]exact[,-suffix]`. Each part is trimmed and percent-encoded, including `-`, `,` and `&`.
- **Title.** The document title, or the URL when there is none.
- **Archive.** A link to the archived copy, if there is one.
- **"As of" date.** The date part of `captured` (UTC), in `<time datetime>`. The visible date format follows the site language; the checker prints ISO. *Amended by DEC-27 (2026-12-17):* render-core shows ISO `YYYY-MM-DD` too, until a phase formats dates in the site language.
- **Copy.** "Source:", "archived copy" and "as of" are placeholder copy.
- **Bibliography.** The capture's `ref` puts the source in the bibliography.

**Media.**

- **copy:** `src` is rewritten to the local `file`, which the asset pipeline copies with the entry (01 §3.4).
- **omit:** the element is replaced by `<span class="ex-omitted">[ALT: not copied]</span>`.
- Media is never loaded from the source site (v36 checks both).

An annotation can cover an excerpt whole. An anchor can include one; in a fragment the excerpt becomes its blockquote copy.

### 7.6 Entry header (A7)

The front matter is a key/value dictionary. Draft 3 fixes the types of the well-known fields. Every field is optional at this layer and **nullable**: TOML has no null, so an absent key means null, and clearing a field removes its key.

| Field | Type | Meaning |
|---|---|---|
| `id` | entry ID, `[a-z0-9][a-z0-9-]{0,63}` | Stable entry ID, the target of `tx:`. Required by the site layer (01 §5.1); the editor adds it at the first save of an older entry, so draft-2 files stay valid here. |
| `module` | string, e.g. `"core.blog@1"` | Required by the site layer; added at the first save, like `id`. *DEC-20 D1: the value is `<id>@<major>`; the site layer checks it, and this layer only checks that it is a string.* |
| `format` | string | `"blog-entry/1"` |
| `date`, `updated` | TOML date or date-time | published and modified; feed `article:*_time` (§3.9) |
| `draft` | boolean | `true`: the entry never leaves the machine and is excluded from publishing (DEC-14 D9, R3 as amended) |
| `tags` | array of strings | |
| `series` | string | One series per entry. Composites that use it are deferred (DEC-14 D4). |
| `part` | integer or float | position in the series |
| `description`, `image`, `image_alt`, `lang` | string | page head (§3.9) |
| `aliases` | array of strings | *DEC-35:* the addresses this entry had while it was live, oldest first (01 §5.1) |
| `moved_post` | entry ID | *DEC-35:* the entry that moved away from this entry's address, when readers get a link to it (01 §3.2) |

- **Types.** A well-known field with the wrong type is E-HEADER-TYPE (e46).
  - *DEC-35 (2026-12-25):* the site layer checks `aliases` and `moved_post`, as it does `module`: a wrong type, or an alias that isn't a valid entry path, is E-HEADER-TYPE. At this layer they are free-form keys, so the reference checker is unchanged.
- **Free-form keys.** Any other top-level non-table key is free-form, of any TOML type. render-core ignores it; it is available to site queries (A2).
- **`slug`.** Derived from the entry's path (01 §5.1). A stored `slug`, as in draft-2 example 1, is just an ignored free-form key.
- **Module keys.** A top-level TOML **table** is a module namespace: for example, `[blog]` holds `theme-note = "…"` (v38) and `[minibook]` holds `chapter = "c1s3"`. Its keys and types are declared in that module's manifest, which isn't designed yet, and the site layer validates them, not this spec.
  - *Amended by DEC-20 D1, D7 and D8 (2026-12-13):* the table is named for the module id's `<name>` (`core.blog` → `[blog]`), which is never a well-known field name, and the manifest declares its keys as `"<name>.<key>"` (01 §2.1). The site layer reports a wrongly typed module key as E-HEADER-TYPE and an undeclared one as a warning. Well-known names are checked before the table rule, so a `[tags]` table is E-HEADER-TYPE, as the reference checker has it.
  - *DEC-34 (2026-12-24):* `core.blog` declares `blog.contents`, a boolean: `[blog]` with `contents = true` puts the contents list under the title (§3.11). Without the key there is no list, and the editor removes the key instead of writing `false`.
- **Requires JavaScript (M7).** The blog module declares requires-JavaScript in its manifest. That declaration, not anything in the entry, triggers the AN20 noscript treatment (§3.9), and render-core adds `data-requires-js` because of it (05 B10). The manifest field itself is left to the manifest design.

### 7.7 Editor mapping (DEC-6)

| Source construct | Tiptap / ProseMirror |
|---|---|
| Range anchor | A mark `anchor{id}`, separate from `annotation`, with `excludes: ""` and `inclusive: false`. The rules I2 (one continuous range per ID; copies get fresh IDs) and I5 (snap outward over code and formulas) apply to it too. Its block atoms carry it as a node mark, as in §4.3. |
| Block anchor | A node attribute `anchor_block` on block nodes (paragraph, heading, list, blockquote, codeBlock, image, blockMath, embed). *Named `anchor` until DEC-17 (2026-12-12), which clashed with the embed's target.* The attribute moves with its block; the serializer writes `[]{anchor-block=…}` at the block's start offset. |
| Citation | An inline atom node `citation{key, locator}`, inserted with a picker over the `references` part |
| Transclusion, excerpt | One block atom node `embed{kind: "tx" \| "ex", entry, anchor_ref, capture}` with one picker (05 S10). *`anchor_ref` was `anchor` until DEC-17 (2026-12-12).* It is added to I1's list of block atoms that can carry `annotation` node marks. |
| `references`, `excerpts` | Not document nodes. The editor keeps them as structured data next to the ProseMirror document (reference form, excerpt panel), and the adapter puts them into the model JSON (§4.6). |

The round-trip guarantees RT1–RT4 (§4.7) cover these constructs. The data parts round-trip verbatim. Spike S03 verified that range anchors, block anchors, citations and embeds coexist with annotation marks in all three engines (DEC-17).

### 7.8 Verification of draft 3

- **Cases.** 34 new cases (§5): v28–v39, e25–e46. At approval (DEC-15), four more: v40–v43, for adjacent-citation groups. Every new rule and every draft-3 requirement ID has at least one case. All 56 draft-2 cases pass unchanged, and draft-2 example 1 renders byte-identically.
- **Mutations.** Each of these one-rule faults was caught by failing cases:
  - no b-number reuse (v32, v33);
  - inline embeds allowed (e33);
  - wrong anchor order at a shared offset (v30);
  - omitted media hotlinked (v36);
  - fragments without block elements (v28, v29);
  - block anchors accepted anywhere (e28, v29);
  - group adjacency ignoring the cover set, ignoring anchors, or letting punctuation through (v40–v42).
- **Browser.** `browser_check.mjs` adds 16 checks of `cite-popup.js` on worked example 3, in both styles, with mouse, keyboard and touch. They check that hover, click, focus and tap open the pop-up with the right text, that the page never scrolls or navigates, and that moving away, a click or tap elsewhere and Escape close it. Two faults were each caught: no `preventDefault` and no open on focus. Three more checks (DEC-15) confirm that each member of a merged APA group opens its own reference and can be reached by keyboard: 74/74 in total.
- **Not covered by the checker** (site level, 01): resolving `tx:` targets, W-TX-MISSING, `fragments.json`, `tx-refresh.js`, real CSL text, fetching and re-checking excerpts.

### 7.9 Links to the author's own entries (DEC-35)

A link whose destination is `entry:ID` or `entry:ID#FRAGMENT` goes to another entry of the same site:

```text
See [a week without maps](entry:01jfz3k2q8m4v7x9b2c5d8e1f9).
```

- `ID` is the entry's stable `id`, so the link follows the entry when its address changes. `FRAGMENT` is an `id` on that page, such as a section's (§3.11).
- To the parser it is an ordinary inline link, allowed wherever links are, notes included. No rule in §2 changes. With no site loaded, the destination is written as it stands.
- With a site loaded, render-core writes the page-relative URL of the entry's page.
- **When the target isn't on the site** (a draft, a deleted or an unknown entry), the words stay and the link goes: the `<a>` keeps its place without an `href`, so segments and annotations don't change. The build reports W-LINK-MISSING, a warning, which reads alike for a draft and a missing entry in the publish profile (04 T4.7).
- **Addresses written by hand.** A link in the Markdown pane to an address on this site stays an address. If no page is there, it is treated the same way. A link to a file, such as `paper.pdf`, isn't covered.
- **In transclusion copies** the link is rebased as pictures are (§7.1); phase 28 settles it with the other links in copies.

## 8. Open questions

### Draft 3 (answered by the user, DEC-15)

| Draft-3 question | Answer | Where |
|---|---|---|
| 1. Citation syntax | Keep the image form `![locator](cite:key)` | §7.3 |
| 2. References per entry or site-wide | Per entry now; a site-wide library later | §7.4 |
| 3. Several sources in one citation | Adjacent APA citations merge into one parenthetical; Chicago keeps one b-number each | §7.3 (adjacent citations), N-CITE-GROUP |

No questions are open.

### Draft 1 (answered, folded into draft 2)

| Draft-1 question | Answer | Where |
|---|---|---|
| 1. Tie-breaking | Shorter span first, then ID order (AN17) | §2 N-TIE |
| 2. Annotating inside code | Code is indivisible, like formulas (AN16) | §1.7, §2 E-CODE, §3.2, §4.1, §4.5 I5 |
| 3. Phones | Without a side margin, tapping a number scrolls to the notes (AN19) | §3.7 |
| 4. What dims | Everything in the entry outside the span, title and subtitle included; never the notes list; cleared by a click or tap elsewhere or by Escape (AN18) | §3.6 |
| 5. Without JavaScript | A noscript notice; content kept in the HTML and hidden only without scripts; page-head metadata (AN20), triggered by the module's requires-JavaScript declaration (M7) | §3.9 |

Remaining work that doesn't need a decision from the user:

- the module-manifest form of the M7 declaration;
- the Tiptap prototype that verifies RT1 (§4.7), now including anchors, embeds and citations;
- runs with real KaTeX and with Hayagriva's CSL output, once packages can be installed.

---

### Sources (editor facts in §4; draft-3 inputs)

- ProseMirror reference manual (NodeSpec.marks, MarkSpec.excludes / inclusive, Transform.addMark / addNodeMark / removeNodeMark): https://prosemirror.net/docs/ref/
- prosemirror-transform changelog (1.7.0, 2022-08-16: AddNodeMarkStep, addNodeMark/removeNodeMark): https://app.unpkg.com/prosemirror-transform@1.10.4/files/CHANGELOG.md
- prosemirror-model changelog (1.4.1: "DOMParser can now parse marks on block nodes"): https://app.unpkg.com/prosemirror-model@1.25.1/files/CHANGELOG.md
- prosemirror-view changelog (1.5.0: mark views told whether content is inline): https://app.unpkg.com/prosemirror-view@1.38.1/files/CHANGELOG.md
- "Danger: marks on block nodes" (2018, invalid HTML around list items): https://discuss.prosemirror.net/t/danger-marks-on-block-nodes/1310
- Tiptap node settings (`marks`): https://tiptap.dev/docs/editor/extensions/custom-extensions/create-new/node.md
- Tiptap sources via jsDelivr: `@tiptap/extension-code` (`excludes: '_'`), `@tiptap/extension-code-block` (`marks: ''`), `@tiptap/extension-image` (`inline` option, default false), `@tiptap/extension-mathematics` 3.31.4 (`inlineMath`, `blockMath`, `latex` attribute, Markdown tokenizer patterns).
- Draft-3 inputs: REQUIREMENTS.md (TR1–TR6, EX1–EX6, B1–B6, A7, M7, R3 as amended); ARCHITECTURE_NOTES.md DEC-14; design/01-system-architecture.md §3.1, §3.3, §3.5, §5.1; design/05-simplifications.md S10, S11, B7–B10, B14, B25, B26, B30–B32.
- W3C Web Annotation Data Model (TextQuoteSelector, TextPositionSelector, RangeSelector): https://www.w3.org/TR/annotation-model/ (background for EX6; not re-fetched for this draft).
- URL text fragments (`#:~:text=`): https://wicg.github.io/scroll-to-text-fragment/ (background for EX2; not re-fetched for this draft).

---

## Revision 2026-12-12 (DEC-17)

After spikes S03 (Tiptap in shadow DOM) and S11 (KaTeX pin), accepted by the user. The source syntax, the reference checker and its cases are unchanged.

- §3.5: math is pre-rendered by the site build with KaTeX 0.18.10; render-core's output (TeX in `.math`) is unchanged; published pages ship no KaTeX script. §3.9 and §3.10 updated to match.
- §4.1: verified in three engines; StarterKit overrides through `addExtensions`; `injectCSS: false` with ProseMirror's CSS adopted in the shadow root; `BlockMath` and `InlineMath` configured separately.
- §4.3: block-mark display through `toDOM(mark, inline)` or `addMarkView`; the `ann: string[]` fallback is dropped.
- §4.6: `anchor_ref` for a transclusion's target, `anchor_block` for a block anchor; other model shapes settled in phase 06.
- §4.7: the adapter half of RT1 is verified; the render-core half remains for phase 19.
- §7.7: the block anchor attribute is `anchor_block` and the embed's target is `anchor_ref` (spec CONFLICT resolved by the user).

## Revision 2026-12-13 (DEC-20)

After the phase 05 doc review and the phase 05 PR's proposals, accepted by the user. The source syntax, the reference checker and its cases are unchanged.

- §1.3: front matter is TOML 1.1; conformance cases stay within TOML 1.0, which the reference checker reads.
- §7.6: the `module` value is `<id>@<major>` (site layer); a module's table is named for its id's `<name>`; module key types and undeclared keys are site-layer diagnostics (DEC-20 D1, D7, D8).

## Revision 2026-12-13 (DEC-21)

After phase 06 (render-core base), accepted by the user. Where the spec, spike S13 and the reference checker disagreed about input the canonical serializer never writes, the spec now says what the checker does. The source syntax, the reference checker and its cases are unchanged.

- §1.3: whitespace-only lines between parts are blank; block syntax in a title or subtitle is literal; a whitespace-only subtitle is absent.
- §1.6: a `[^a]: …` line in title, subtitle or body is literal.
- §1.7: backslash and two-space line ends; reserved schemes are read from the destination as written.
- §1.8: Python's whitespace and digit classes; `$$ $$` is math; where math can't start; delimiters stay visible to emphasis flanking.
- §1.10: the `Blanks` note.
- §2: E-ENV reports a missing title and a missing body together; the formula budget (E-MATH-BUDGET).
- §3.5: a formula over budget never reaches KaTeX.
- §4.6: the remaining model shapes are settled in phase 08, not phase 06.

## Revision 2026-12-14 (DEC-23)

After phase 08 (render-core: annotations and anchors; the conformance port), accepted by the user. The source syntax is unchanged. The reference checker changes two id spellings and gains cases v44 and v45 (96/96 pass). For the second spelling, case v40 and `browser_check.mjs` were updated, with the user's approval; no other case changed.

- §1.7: a `\` and a line end after a delimiter in link text is a hard break.
- §1.8: the math mask keeps backticks; container prefixes are left out of multi-line atoms in quotes and list items.
- §1.9: the canonical Markdown spellings and their exceptions (`docs/dev/entry-model.md`).
- §2: E-BUDGET (entry source, annotation, anchor and nesting caps) and E-MODEL.
- §3.2: a note's body is `ann-note-ID_body` (CONFLICT resolved by the user, case v44); heading levels. §6.1 and §6.3 updated to match.
- §4.6: `render-preview(id)`; the remaining model shapes, marks, hard breaks and empty links.
- §4.7: RT3's render equality holds up to the merges the model makes; what render-core verifies.
- §5.1, §5.3, §5.6: 96 cases; v44 and v45 listed and in the coverage matrix; v40's listing respelled.
- §5.8: the port, its deferrals and the Markdown goldens.
- §7.1: where a block anchor is E-ANCHOR-BLOCK.
- §7.3: a bibliography item's text is `reftext-KEY` (CONFLICT raised by the DEC-23 security review, resolved by the user; case v45). §6.3 updated to match.
- `browser_check.mjs` changed one line (the reference-text lookup). Its 74/74 result (top of this document, §3.6) was measured before that change and hasn't been re-run; the browser checks run again in phase 18.

## Revision 2026-12-14 (DEC-24)

After the phase 08 follow-up on entry budgets, accepted by the user. The source syntax, the reference checker and its cases are unchanged.

- §2: E-BUDGET's source cap is 1 MiB, down from 4 MiB; there is no cap on elements.

## Revision 2026-12-15 (DEC-24 follow-up)

After the follow-up on padded tables, accepted by the user. The source syntax, the reference checker and its cases are unchanged.

- §2: E-BUDGET also refuses a body whose tables could hold more than 262,144 cells, counted before it is parsed.

## Revision 2026-12-17 (DEC-25)

After phase 12 (render-core page assembly), accepted by the user. The source syntax and the cases are unchanged (96/96). As the user chose (option (a)), the reference checker's page output follows the amended image rules; the derived `meta` that the cases compare doesn't change.

- §3.9: an empty `image` or alt text counts as absent. An image that is external, absolute, `data:`, outside the entry's folder or not a safe file name isn't used; the site's default image is, with no alt text. `og:url` and canonical use the page's path, not its slug.
- §3.9 "Verified": `annref.py page` applies these image rules except two refusals it doesn't model: an unsafe file name, and the entry's folder itself. It also doesn't add the site's default image. No case checks them.

## Revision 2026-12-17 (DEC-26 to DEC-28)

After the phase 10 and 11 decisions (DEC-27, DEC-28), accepted by the user; phase 09's sanitizer (DEC-26) changes nothing here. The source syntax, the reference checker and its cases are unchanged.

- §2: E-BUDGET also refuses more than 250 references, 500 citations in a body or 100 in a group.
- §7.1: citations in copies follow the checker's forms with CSL's text; a nested transclusion stays `p.tx-ref` until a design gives its link text; raw HTML in a copy is sanitized.
- §7.2: the hash's form, what counts as missing, and the placeholder without a loaded site.
- §7.3: Chicago before a site configuration is loaded, the tags render-core writes, E-CITE-ENGINE, and the APA delimiter and empty-member repairs.
- §7.5: E-EX-UNSAFE's check, the media `file` and URL rules, and the ISO "as of" date for now.

## Revision 2026-12-19 (DEC-30)

After phase 13 (assets and the full site build), accepted by the user. The source syntax, the reference checker and its cases are unchanged.

- §7.1: in a copy on another page, a relative picture `src` points at the source page's file; `fragments.json` keeps the picture as the source page has it.

## Revision 2026-12-24 (DEC-33)

After the Design 1 check, decided by the user. The source syntax, the reference checker and its cases are unchanged.

- §3.8: dimmed text keeps at least 3:1 instead of 1.4.3's 4.5:1, and at least 4.5:1 under `prefers-contrast: more`.

## Revision 2026-12-24 (DEC-34)

After Design 8, decided by the user. The source syntax, the reference checker and its cases are unchanged.

- A5: writers can edit the source in the Markdown pane.
- §3.8: the 3:1 floor for dimmed text is the published site's; the editor dims to about 2:1.
- §3.11 (new): section ids, the contents list and the side contents.
- §4.7 RT4: the raw source is the Markdown pane.
- §7.6: `[blog]` `contents`.

## Revision 2026-12-25 (DEC-35)

After Design 11, decided by the user. The validation rules, the reference checker and its cases are unchanged.

- §7.6: `aliases` and `moved_post`, checked by the site layer.
- §7.9 (new): links to the author's own entries, `entry:ID`.
