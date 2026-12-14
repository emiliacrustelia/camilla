# The entry model (`editor.parse-entry`, `editor.serialize-entry`)

The JSON that render-core and the editor exchange (spec §4.6, §7.7; DEC-8, DEC-17, DEC-21; phase 08 decision B). render-core owns every piece of syntax. The editor's adapter maps this model to and from Tiptap JSON and knows no syntax.

## The calls

- `parse-entry(source)`:
  - On success it returns `Ok(json)` with `{"model": Model, "diagnostics": [Diagnostic]}`. The diagnostics are warnings and info only.
  - If the entry has any error, it returns `Err(diagnostics)`, and the editor shows the raw source (RT4).
- `serialize-entry(model)`:
  - On success it returns `Ok(source)` in canonical form (spec §1.9 plus the Markdown spellings below).
  - Otherwise it returns `Err(diagnostics)`: `E-DISCONTIGUOUS`, `E-EMPTY`, `E-CROSS-PART`, `E-DUP-ID`, `E-NOTE-…`, `E-ANCHOR-BLOCK`, or `E-MODEL`. `E-MODEL` covers JSON that doesn't fit the shapes below, and a model that can't be written so that it parses back to itself.
  - `serialize-entry` ignores `numbers` and `anchors`, which are derived.

A diagnostic is the `model::Diagnostic` JSON: `code`, `severity`, `message`, and optionally `part`, `range` and `origin`.

## Model

```json
{
  "front_matter": "format = \"blog-entry/1\"" ,
  "title": [Inline],
  "subtitle": [Inline],
  "body": [Block],
  "notes": {"ID": [Inline]},
  "numbers": {"ID": 1},
  "anchors": {"ID": {"kind": "range"}},
  "references": null,
  "excerpts": null
}
```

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

- `marks` lists the inline elements around the item, **outermost first**: `"bold"` (`strong`), `"italic"` (`em`) and `"strike"` (`del`). The serializer nests them in that order.
- `link` is the enclosing inline link. Atoms inside a link carry it too.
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
- **Code blocks.** Code blocks are fenced with ```` ``` ```` plus the info string. The fence is one longer than the longest backtick run at a line start in the text.
- **Headings.** ATX headings: `#`–`######`, one space, no closing `#`s.
- **Lists.** Lists use `-`, or `N.` counting up from the list's start, then one space. Continuation lines are indented by the marker's width. A loose list has a blank line between items.
- **Block quotes and rules.** Block quotes use `> `, and thematic breaks `---`.
- **Tables.** GFM tables: `| a | b |`, then an alignment row (`---`, `:--`, `:-:`, `--:`).
- **Links and images.** Inline links `[text](dest "title")` and images `![alt](src "title")`. The destination is written in `<…>` when it contains spaces or parentheses.
- **Raw HTML and autolinks** are written verbatim.
- **Block separation.** Exactly one blank line between blocks.
- **Escaping.** A backslash escape is used only where the character would otherwise be syntax. An entity is used where no escape works (for example a leading space).

Then the annotation layer's rules apply (§1.9): marker placement and order, block anchors at block starts, notes in number order, the `[]{ann-esc}` and `\:::` escapes, and data parts verbatim.

## Rendering

`content.annotated` and `editor.render-preview` emit the markup of spec §3.2–§3.4 and §7.1. Their structure is that of the reference checker's `render()`, extended to lists, block quotes and tables, whose block elements carry `data-ann-in` like paragraphs.
