# Annotations and margin notes

Status: in progress · Since: Unreleased (iteration 1, phase 08) · Designs: none yet (editor and reader UI: later phases)

## What it does

An annotation attaches a note to a span of an entry's title, subtitle or body. The span can cover text, pictures and formulas, and spans may nest or cross. The notes become the entry's numbered margin notes (AN7). render-core, the one library that reads and writes entries, now parses, checks and numbers annotations. It renders an entry's markup and writes the entry back in one canonical form. The author can't use any of this yet: see "How to use it".

## How to use it

Not yet available to the site's author. There is no editor screen for annotations yet: no way to select text and add a note, and no reader view with focus and dimming. The editor UI comes in a later phase, and citations and excerpts come in phase 10 and fragments in phase 11. What follows describes what render-core does today, for the people who will build on it. The syntax is written by the editor, not by hand (AN5).

An entry is a text file with parts. Annotation tokens go in the title, subtitle and body. The notes go in the `notes` part. In this example, `ab12` is the annotation's ID:

````markdown
+++
format = "blog-entry/1"
+++

::: title
Example title
:::

::: body
First paragraph with []{ann-start=ab12}an annotated span[]{ann-end=ab12} in it.
:::

::: notes
[^ab12]: A note with *emphasis* and a [link](https://example.org).
:::
````

### Tokens

| Token | Meaning |
|---|---|
| `[]{ann-start=ID}` | Opens the span of annotation `ID`. |
| `[]{ann-end=ID}` | Closes it. |
| `[]{ann-esc}` | A literal `[]{` in the text. |

- An ID is `[a-z][a-z0-9-]{0,31}`: lowercase, at most 32 characters.
- A token takes no space. Markdown and `$` rules see the text with the tokens removed, so a token never changes how the text is read.
- Any other `[]{` is `E-LEX`.
- A span may cross Markdown formatting and block boundaries (AN2, AN13). It stays inside one of title, subtitle and body (AN15 and spec A1).
- A span covers a picture, a formula or code whole or not at all (AN1, AN8, AN16).

### Notes part

One definition per line: `[^ID]: content`. The content may use emphasis, strong, inline code, inline links, inline math, escapes and entities (AN4). Blank lines are ignored. Order has no meaning; the canonical form writes notes in number order. An empty note is allowed with a warning.

### Anchors

Anchors name a place that other entries can point to (TR6). They use the same token form, with their own ID namespace:

| Token | Meaning |
|---|---|
| `[]{anchor-start=ID}` | Starts a range anchor. |
| `[]{anchor-end=ID}` | Ends it. |
| `[]{anchor-block=ID}` | Names the block that starts at this position. It must sit exactly at the block's start, and it names the outermost block that starts there. |

Anchors follow the pairing and atom rules of annotations. They get no number and no note. In the article, a range anchor becomes an empty `<span class="anchor" id="anchor-ID"></span>` where the range starts, and a block anchor gives its block the `id` `anchor-ID`.

### Checks and error codes

render-core reports every error it finds. The exception is `E-ENV`, which stops at the first. `editor.parse-entry` refuses an entry with any error, so the editor will show its raw source instead (RT4).

| Code | Meaning |
|---|---|
| `E-ENV` | A part is missing, out of order, unclosed or unknown, a title or subtitle isn't one paragraph, or the front matter isn't valid TOML. |
| `E-LEX` | A `[]{` that isn't a valid token, or an ID that doesn't fit the ID syntax. |
| `E-UNMATCHED-START`, `E-UNMATCHED-END` | A start without an end, or an end without a start. |
| `E-END-BEFORE-START` | An end comes before its start. |
| `E-DUP-ID` | An ID has more than one start or end (one span per note, AN15). |
| `E-CROSS-PART` | A span's two ends are in different parts. |
| `E-MATH` | A marker falls inside a formula (AN8). |
| `E-CODE` | A marker falls inside inline code or a code block (AN16). |
| `E-ATOM` | A marker falls inside another atom, such as an image, an escape, an entity, an HTML tag or an autolink. |
| `E-EMPTY` | A span covers nothing. |
| `E-NOTE-MISSING`, `E-NOTE-ORPHAN` | A span without a note, or a note without a span (AN7). |
| `E-NOTE-DUP` | A note ID is defined twice. |
| `E-NOTE-SYNTAX` | The notes part holds something other than definitions and blank lines. |
| `E-NOTE-MARKER` | A marker inside the notes part. |
| `E-NOTE-CONTENT` | Note content outside the allowed set (AN4), such as an image, raw HTML or display math. |
| `E-ANCHOR-BLOCK` | A block anchor that isn't at the start of a block, or that would name a list item or a part of a table. |
| `E-EMBED-INLINE`, `E-EMBED-SYNTAX`, `E-EMBED-PART` | Misuse of the reserved image destinations `tx:`, `ex:` and `cite:`. Citations (`cite:`) and excerpts (`ex:`) render now (see [citations](citations.md) and [excerpts](excerpts.md)). Fragments (`tx:`) don't render until phase 11. |
| `E-DISCONTIGUOUS` | Serializer input only: a model where one annotation covers separate runs (AN15). |
| `E-MODEL` | Model JSON that doesn't fit, or that can't be written back to the same model. |
| `E-BUDGET` | The entry is over a budget (below). |
| `W-NONCANON` | The entry is valid but not in canonical form. It renders the same and is rewritten at the next save. |
| `W-NOTE-EMPTY` | A note has no content. |

### Numbering

There is one sequence per entry (AN3). Annotations are numbered 1, 2, 3 … by where their spans start: title first, then subtitle, then body. When two spans start at the same place, the shorter one gets the lower number, then the ID decides (AN17). Numbers appear at the end of their span (AN14), so with crossing or nested spans they can appear out of order in the text.

### How the article renders

`content.annotated` and `editor.render-preview` return the entry as an `<article>` (spec §3.2 to §3.4, §7.1).

- The text is cut into segments. A segment is a run of text with the same block, the same inline formatting and the same set of annotations. Annotated segments carry `data-ann` with the IDs that cover them. Each block carries `data-ann-in` with the IDs inside it. Pictures, display formulas, code blocks and other block atoms are one segment each.
- Each note reference is a superscript number that links to its note (`role="doc-noteref"`, label "Note 3").
- The notes list is an `<aside class="ann-notes">`. Each note has a button, the note's text, a screen-reader line "Annotates: …" and a link back to the number in the text.
- An entry with no annotations renders as plain HTML, with no segment wrappers and no notes list.
- The article carries `data-requires-js`, which the page assembly later uses for the no-JavaScript notice.
- render-core doesn't typeset formulas. A formula is `math` markup holding its TeX. Typesetting with the pinned KaTeX (DEC-17, S11) comes in a later phase.
- `editor.render-preview(id)` renders the entry with that ID from the loaded site data. It also returns the page's head values: title, description, image, image alt text, and the `date` and `updated` front matter.

### Canonical form

`editor.parse-entry` returns an entry's model as JSON, and `editor.serialize-entry` writes a model back as source. The writer always produces one form: LF line endings, no BOM, a start marker right before its span's first atom and an end marker right after the last, a fixed order for markers at the same place, block anchors at block starts, notes in number order, and the two escapes where needed. A valid entry in another form gets `W-NONCANON`. The model, the Markdown spellings and the rules are in `docs/dev/entry-model.md`.

### Entry budgets

An entry over one of these budgets is refused with `E-BUDGET` (E-BUDGET, 04 M9):

| Budget | Limit |
|---|---|
| Source size | 1 MiB |
| Annotations | 1,000 |
| Anchors | 1,000 |
| Block nesting (lists and quotes) | 32 levels |
| Inline nesting | 32 levels |
| Table cells in the body | 262,144 |

At 1 MiB, every dense pattern of Markdown measured fits render-core's memory budget, in every editor call and in Save, so an entry over the cap is refused as data and the rest of the site still loads (DEC-24). A published entry over the cap, or over another of these budgets, makes the publish view fail with `E-BUDGET`, naming the file, as an envelope or header error does; a draft over the cap stays local. An entry whose canonical form would be over 1 MiB, or whose model would be over 16 MiB, can't be saved, so `parse-entry` refuses it with `E-MODEL`.

An entry's rendered HTML may be at most 16 MiB, the cap on a page's `main` (01 §4.3). Every segment of annotated text names each annotation over it, so many annotations overlapping very dense Markdown multiply the HTML: at the source cap, one annotation over half a million items already writes about 26 MB. render-core stops writing at the cap, and the preview (`render-preview`) and `content.annotated` fail with `E-BUDGET`; the rest of the site is unaffected. Opening such an entry fails with `E-MODEL` once its model would be over 16 MiB. Without annotations, none of the dense patterns measured at the source cap comes near 16 MiB of HTML (04 M9, DEC-24 follow-up).

A table's cells are its columns times its rows, however few bytes it takes: every row is padded with empty cells to the header's columns, and each line after the delimiter row is a row, even a line without pipes, until a blank line or another block (a heading, list, quote, code fence, thematic break, or an HTML block such as `<div>` or a comment) ends the table. So the cells are counted before the body is parsed, and a body whose tables could hold more than 262,144 cells is refused with `E-BUDGET` (04 M9, DEC-24 follow-up); the rest of the site still loads. The count is generous: for each group of lines between blank lines it takes the widest delimiter row's columns times all the group's lines. A table of 10 columns and 20,000 rows fits. Put a blank line after a table, so that the text after it isn't taken as rows.

Formulas have their own budget: more than 8,192 bytes of TeX or more than 64 levels of nesting is `E-MATH-BUDGET`.

## Configuration

None.

## Limitations

- There is no editor UI for annotations, and no reader view. Selecting text to add a note, the focus and dimming of a span (AN10 to AN12, AN18), the narrow-screen behaviour (AN19) and the no-JavaScript notice (AN20) are not built. AN18 to AN20 are not covered: render-core emits the markup they need (segments, `data-ann`, `data-requires-js`) but no script, style or notice. They come with the editor and page work in later phases.
- Citations and excerpts: `![](cite:…)`, `![](ex:…)` and the `references` and `excerpts` parts come in phase 10. An entry that uses them gets `E-UNIMPLEMENTED` when rendered. External excerpts: iteration 2 (DEC-15).
- Fragments (`tx:` transclusion) come in phase 11. A transclusion block renders as a placeholder that the build fills in.
- Raw HTML in an entry is written through unchanged by render-core. The sanitizer and its policy check come in phase 09 and run on whole pages from phase 12. The preview's sandboxed frame comes in phase 15.
- Entries that go over the budgets above are refused, not trimmed.

## Requirement IDs

AN1 to AN17 (render-core side), AN5 (canonical form), AN6 (conformance suite), AN7, TR6 (anchors), B1 (notes part); AN18 to AN20 not covered yet. DEC-8, DEC-15, DEC-21 (amendments of 2026-12-13), DEC-22; spec draft 3 §1 to §3 and §7.1; 04 M9 (budgets), 04 T4.6 (self-check and fuzz target).

## Security notes

- Once saving is built, a Save publishes an entry, notes included, to your public repository at once (04 RR2, DEC-14 D11). Don't put private text in a note.
- 04 M9: the entry budgets above keep a large or hostile entry from using unbounded time or memory.
- Raw HTML in an entry isn't sanitized by this feature. The sanitizer (phase 09) and the page policy check (phase 12) cover it.

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-14 | Unreleased | In progress: render-core parses, checks, numbers, renders and writes annotations (AN1 to AN17, spec draft 3). No editor UI yet. | — |
