# The entry model (`editor.parse-entry`, `editor.serialize-entry`)

The JSON that render-core and the editor exchange (spec §4.6, §7.7; DEC-8, DEC-17, DEC-21; phase 08 decision B). render-core owns every piece of syntax. The editor's adapter maps this model to and from Tiptap JSON and knows no syntax.

## The calls

- `parse-entry(source)`:
  - On success it returns `Ok(json)` with `{"model": Model, "diagnostics": [Diagnostic]}`. The diagnostics are warnings and info only. `W-NONCANON` is among them when the canonical form differs from the source (after dropping a leading BOM and turning CRLF into LF).
  - If the entry has any error, it returns `Err(diagnostics)`, and the editor shows the raw source (RT4).
  - A valid entry that the canonical writer can't write back to the same model gives `Err([E-MODEL])`, so the editor never opens what it couldn't save. So does one whose model JSON would be over 16 MiB, which `serialize-entry` would refuse; the message names `E-BUDGET` (DEC-24).
- `serialize-entry(model)`:
  - On success it returns `Ok(source)` in canonical form (spec §1.9 plus the Markdown spellings below).
  - Otherwise it returns `Err(diagnostics)`: `E-DISCONTIGUOUS`, `E-EMPTY`, `E-CROSS-PART`, `E-DUP-ID`, `E-NOTE-…`, `E-ANCHOR-BLOCK`, `E-BUDGET` or `E-MODEL`. `E-MODEL` covers JSON that doesn't fit the shapes below, and a model that can't be written so that it parses back to itself. `E-BUDGET` covers model JSON over 16 MiB, a model whose items' own text is over 1 MiB (checked before writing), a part whose written pieces are over 1 MiB (checked before it is parsed back), and a model that writes out over 1 MiB (04 M9, DEC-24).
  - `serialize-entry` ignores `numbers`, `anchors` and `citations`, which are derived.

A diagnostic is the `model::Diagnostic` JSON: `code`, `severity`, `message`, and optionally `part`, `range` and `origin`.

## Model

Reading the JSON (`render-core/src/entry_de.rs`, 04 M9, DEC-24):

- Keys may come in any order, and unknown keys are ignored. A repeated key is an error.
- An inline object whose `type` isn't an atom's, or that lacks the atom's fields, is a text item if it has a `text`.
- An object whose `type` names a block is an error where an inline item belongs, and an inline item is an error where a block belongs.
- A key that the item doesn't use must still have its JSON type (for example `level` a number).

```json
{
  "front_matter": "format = \"blog-entry/1\"" ,
  "title": [Inline],
  "subtitle": [Inline],
  "body": [Block],
  "notes": {"ID": [Inline]},
  "numbers": {"ID": 1},
  "anchors": {"ID": {"kind": "range"}},
  "citations": Citations,
  "references": null,
  "excerpts": null
}
```

`citations` is derived, and absent when the body has no citation (spec §7.3; N-CITE, N-CITE-GROUP, DEC-15). It is the same in every citation style:

```json
{
  "cites": ["b1", "b2", "b1"],
  "list": [
    {"b": "b1", "key": "smith2020", "locator": "p. 45", "form": "full"},
    {"b": "b2", "key": "doe2021", "locator": "", "form": "full"}
  ],
  "groups": [[0, 1]]
}
```

- `cites`: each citation's b-number, in body order. The same key and the same locator reuse a b-number.
- `list`: the b-numbers in order, with the key, the locator (the image description with escapes resolved and whitespace collapsed) and the note form: `full` for a source's first b-number, `short` after.
- `groups`: each run of adjacent citations, as the indices in `cites` of its first and last citation.

- `front_matter`: the TOML between the `+++` lines, without them and without the final line feed, or `null` when there is none. It is kept verbatim.
- `subtitle`: `[]` when absent. An empty subtitle is written as no subtitle.
- `notes`: note ID to the note's inline content (the AN4 profile). It is written in number order.
- `numbers` and `anchors`: derived and read-only. `anchors` gives each anchor's kind, `"range"` or `"block"`.
- `references` and `excerpts`: the data parts' raw text, or `null`. They are written back verbatim (spec §1.9 rule 7).

### Inline items

Every item may carry `"ann": [IDs]` (annotation IDs in number order) and `"anchors": [IDs]` (range anchors, by ID). A text item omits empty lists; an atom always carries `ann`.

| Item | Shape | Atoms (§1.7) |
|---|---|---|
| Text | `{"text": "…", "marks"?: [...], "link"?: {"href": "…", "title"?: "…"}}` | one per character, decoded: an escape or entity counts once; `"\n"` is a soft break |
| Inline formula | `{"type": "math", "tex": "…", "display"?: true}` | one |
| Code span | `{"type": "code", "text": "…"}` | one |
| Image (not alone in its paragraph) | `{"type": "image", "src": "…", "alt": "…", "title"?: "…"}` | one |
| Citation | `{"type": "citation", "key": "…", "locator": "…"}` | one |
| Hard break (`\` then a line feed) | `{"type": "hard_break"}` | two |
| Raw HTML tag | `{"type": "html", "raw": "<b>"}` | one |
| Autolink | `{"type": "autolink", "raw": "https://example.org"}` (the text between `<` and `>`) | one |

- Every text item and every inline atom may carry `marks` and `link`.
- `marks` lists the inline elements around the item, **outermost first**: `"bold"` (`strong`), `"italic"` (`em`), `"strike"` (`del`) and `"link"` (`a`). The serializer nests them in that order. Adjacent items with the same marks and link are one element.
- `link` is the enclosing inline link, present when `marks` has `"link"`. Atoms inside a link carry it too.
- `tex` is the formula's TeX exactly as written between the dollar signs.
- In a heading, a line break inside the text reads as one space.
- An inline formula whose closing `$` starts a line inside a block quote is written with `>` and no space before that `$`, the only way it closes there.
- An empty link (`[](…)`) has no atoms, so the model has no item for it. A paragraph left with no content is not in the model, and `serialize-entry` leaves out a paragraph with no content and no block anchor (the editor's empty line).
- `alt` is the alt text as written. `locator` is normalized: escapes resolved, spaces collapsed (§7.3).

### Blocks

Every block may carry `"anchor_block": "ID"`. A block anchor names the outermost block that starts at its offset (§7.1).

| Block | Shape |
|---|---|
| Paragraph | `{"type": "paragraph", "content": [Inline]}` |
| Heading | `{"type": "heading", "level": 1, "content": [Inline]}` (levels 1–6) |
| Bullet list | `{"type": "bullet_list", "tight": true, "items": [[Block]], "checked"?: [true, false, null]}` |
| Ordered list | `{"type": "ordered_list", "start": 1, "tight": true, "items": [[Block]], "checked"?: [...]}` |
| Block quote | `{"type": "blockquote", "content": [Block]}` |
| Table | `{"type": "table", "align": ["left", "center", "right", null], "rows": [[[Inline]]]}` (row 0 is the header) |
| Code block | `{"type": "code_block", "info": "sh", "text": "cargo build\n", "ann": [], "anchors"?: []}` |
| Display formula (alone in its paragraph) | `{"type": "display_math", "tex": "…", "ann": []}` |
| Picture (an image alone in its paragraph) | `{"type": "picture", "src": "…", "alt": "…", "title"?: "…", "ann": []}` |
| Thematic break | `{"type": "rule", "ann": []}` |
| HTML block | `{"type": "html_block", "raw": "…", "ann": []}` |
| Transclusion | `{"type": "transclusion", "entry": "…", "anchor_ref": "…", "ann": []}` |
| Excerpt | `{"type": "excerpt", "capture": "…", "ann": []}` |

`checked` gives each list item's task state: `true` or `false` for `[x]` or `[ ]`, and `null` for an item without one. The key is omitted when no item has one.

## Canonical Markdown (phase 08 decision B)

`serialize-entry` writes one spelling per construct. A valid source with any other spelling gets `W-NONCANON`. It renders the same and is rewritten at the next save (RT3).

- **Inline formatting.** `*em*`, `**strong**` and `~~strike~~`.
- **Code spans.** Code spans use the shortest backtick run that the text doesn't contain. A space is added on each side when the text starts or ends with a backtick, or starts and ends with a space.
- **Code blocks.** Code blocks are fenced with ```` ``` ```` plus the info string. The fence is one longer than the longest backtick run in the text. An info string that holds a backtick takes a `~~~` fence instead, one longer than the longest tilde run in the text.
- **Headings.** ATX headings: `#`–`######`, one space, no closing `#`s.
- **Lists.** Lists use `-`, or `N.` counting up from the list's start, then one space. Continuation lines are indented by the marker's width. A loose list has a blank line between items. In a tight item, a blank line still follows a block quote before another block quote, a table before another table, and an HTML block that only a blank line ends, or they would read as one. Lists of one kind in a row alternate `-` and `*`, or `.` and `)`, or they would read as one list. A run of bullet lists that starts a `-` item's content starts with `*`, as `- - -` would be a thematic break.
- **Block quotes and rules.** Block quotes use `> `, and thematic breaks `---`. A thematic break is `___` as the first block of a bullet list item, where `- ---` would read as one thematic break, and right after a paragraph in a tight list item, where `---` would make the paragraph a setext heading.
- **Tables.** GFM tables: `| a | b |`, then an alignment row (`---`, `:--`, `:-:`, `--:`).
- **Links and images.** Inline links `[text](dest "title")` and images `![alt](src "title")`. The destination is written in `<…>` when it contains spaces or parentheses.
- **Raw HTML and autolinks** are written verbatim.
- **Block separation.** Exactly one blank line between blocks.
- **Escaping.** A backslash escape is used only where the character would otherwise be syntax. A `|` in a table cell is always escaped. An entity is used where no escape works: a leading space, for example, or a backtick, which a backslash doesn't stop from closing a code span opened before it. When escapes can't help, code spans get longer fences, and a formula over several lines in a container may be written with lazy lines.

Then the annotation layer's rules apply (§1.9): marker placement and order, block anchors at block starts, notes in number order, the `[]{ann-esc}` and `\:::` escapes, and data parts verbatim.

## Rendering

`content.annotated` and `editor.render-preview` emit the markup of spec §3.2–§3.4 and §7.1. Their structure is that of the reference checker's `render()`, extended to lists, block quotes and tables, whose block elements carry `data-ann-in` like paragraphs.

- An entry without annotations renders plain HTML: no segment wrappers, no `data-ann-in`, no notes list (spec §3.1). The reference checker wraps segments in every entry; its HTML is outside the conformance checks' exact scope (§5.7), so the runner accepts both.
- A hard break is `<br>` with no line feed after it.
- Raw HTML in an entry is written through unchanged. render-core's output is not re-sanitized; the page's final policy check (01 §3.2 step 7, `E-POLICY`, phase 12) rejects HTML outside the policy, and the editor preview runs in a sandboxed frame with an opaque origin (D3). This is a PROPOSAL in the phase 08 PR.
- Citations render in the site's `citation-style` (B4–B6; Chicago before a site config is loaded): a Chicago marker is `[bN]` and links to the citation list, an APA marker is the parenthetical and links to the bibliography, and an APA group of adjacent citations is one `span.cite-group`. After the notes come the citation list (Chicago, with citations), the bibliography (with references) and the citation pop-up (with citations), as spec §7.3 shows. `content.annotated` returns the list as `citations` and the bibliography, then the pop-up, as `bibliography`.
- The CSL output is Hayagriva's (APA 7 and CMOS 18 notes-bibliography), walked to HTML by render-core: `<i>`, `<b>`, `<sup>` and `<sub>` only, URLs and DOIs as text, no inline style (DEC-16).
- A link to the site's own pages (spec §7.9, DEC-35) is worked out here, not in the model, where `href` stays as written. `entry:ID#FRAGMENT` becomes the page-relative URL of the entry's page. When the target isn't on the site, the `<a>` stays without `href`, so segments and annotations don't change, and the page gets `W-LINK-MISSING`, once per destination and at most 100 times. A page-relative address without a page is treated the same way. Without a loaded site, and for the relative addresses of a draft in `_source/_drafts/`, the destination is unchanged.
- A stored excerpt (spec §7.5) is a `figure.ex` with `data-ex`: annotated, `class="ann-seg ex"` in a `div.ann-blk`; plain, `class="ex"` with the block anchor's `id`. It holds `blockquote cite` with the capture's HTML, its media rewritten (`copy` to the local file, `omit` to `span.ex-omitted`), then `figcaption.ex-attr` with the text-fragment link, the title or URL, the archive link and the UTC "as of" date. render-core builds the contents when it reads the `excerpts` part and checks them with `assert_policy` and the `excerpt` profile, so no media is loaded from the source site (T8.6). `content.markdown` has no `excerpts` part: an `ex:` atom there is `E-EX-MISSING`.

`editor.render-preview(id)` renders the entry with that ID in the loaded snapshot as an `<article>`, with the N-META values in `page.head` (phase 08 decision C). It calls no module and returns no libraries. An unknown ID gives `E-SNAPSHOT`.
