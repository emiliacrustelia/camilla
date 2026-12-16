# The sanitizer

One HTML sanitizer with three profiles, in `render-core` (`crates/render-core/src/sanitize/`). It implements 04 M6 and the budgets of 04 M9 (01 §3.1 "Sanitizer", §3.2 steps 1 and 7, §3.4; 05 S6; phase 09 decisions A to H, approved 2026-12-15).

## API

| Function | Does | Errors |
|---|---|---|
| `sanitize(html, &Profile) -> Result<String, Box<Diagnostic>>` | Keeps what the profile allows and writes it back out: HTML for `module` and `excerpt`, XML for `svg`. | `E-BUDGET` over a cap; `E-SVG` for an SVG file it can't read; `E-POLICY` if the cleaned markup doesn't read back as itself. |
| `assert_policy(html, &Profile) -> Result<(), Box<Diagnostic>>` | The final pass over render-core's own output (01 §3.2 step 7): it changes nothing. | `E-POLICY` naming the first thing sanitizing would remove, with its line; a duplicate `id`; or markup whose tree changes when written out and read back (an element the parser closes, moves or copies). `E-BUDGET` and `E-SVG` as above. |
| `outline(html, &Profile)` (hidden) | The parsed tree, one line per node, before any policy. Only the reparse differential uses it. | As `sanitize`. |

**Where output goes.** Output is checked as a `<body>` fragment, so it is safe inserted as flow content: in a `<body>`, `<main>`, `<div>` or the like. Inserted inside a table, `<select>`, SVG, MathML or a raw-text element, a browser would parse it differently. `assert_policy` checks a fragment the same way, so run it on the body's contents (01 §3.2 step 7), not on a whole page with its `<head>`, and on any other fragment where it is inserted.

Since phase 10, render-core checks each stored excerpt (spec §7.5) with `excerpt`: `assert_policy` on its HTML with the media handled (`E-EX-UNSAFE` otherwise), then `sanitize` for the canonical form it renders, and `assert_policy` on the attribution around it. Phase 12 applies `module` to module output and `assert_policy` to the assembled page, phase 13 applies `svg` to uploaded SVG files at render, phase 14 at upload, and phase 41 applies `excerpt` at capture.

## Parsing

- **HTML** (`module`, `excerpt`) is parsed with html5ever 0.40.1 as a fragment in a `<body>` context with scripting on, the way a page load parses it. html5ever builds render-core's own small tree (`tree.rs`). Declarative shadow roots are off, so `<template shadowrootmode>` stays a plain template, which every profile drops.
- **A known difference from browsers** (accepted at the phase 09 sign-off; T4.4). Inside `<math><annotation-xml encoding="text/html">`, a breakout tag in nested SVG makes browsers stop at the `annotation-xml`, which is an HTML integration point. html5ever 0.40.1's breakout loop checks only SVG integration points, so it pops past it and the content leaves the `<math>`. The output is still sanitized and reparses the same in all three engines; only some content that browsers would drop with the `<math>` is kept. `t4_4_annotation_xml_breakout_stops_at_the_integration_point` is ignored until html5ever fixes it; it is reported as [servo/html5ever#820](https://github.com/servo/html5ever/issues/820).
- **SVG files** (`svg`) are parsed as strict XML with roxmltree 0.21.3. A DOCTYPE with an internal subset is refused (`E-SVG`), so no entity is ever expanded. The root must be `<svg>` in the SVG namespace. SVG elements carry no line numbers, so `assert_policy` messages for them have no line.

## Profiles

One walk (`policy.rs`) judges every element by where it lands in the output, by namespace and name, so an element is kept only where a browser reparsing the output would put it in the same namespace. An element is kept, unwrapped (it goes and its children are judged in its place) or dropped with everything in it.

| | `module` | `excerpt` | `svg` |
|---|---|---|---|
| Used for | Module output at the host boundary (01 §3.2 step 1) | Captured and pasted HTML (EX4, iteration 2) | Uploaded SVG files (01 §3.4) |
| HTML elements | Text, sections, lists, tables, media, `details`, ruby and the like, plus `button`, `fieldset`, `input`, `label`, `legend`, `meter`, `output`, `progress` | The same, without the form controls | None: HTML elements are unwrapped |
| Custom elements | The manifest's `custom-elements`, and `<site-slot name>` | None (unwrapped) | None |
| Inline SVG | The SVG subset below | None (dropped) | The file itself |
| `id` | Kept once; a repeat loses its `id` | Removed | Kept once |
| `data-*`, `tabindex` | Kept | Removed | Removed |
| Reserved vocabulary | Kept in iteration 1 (SEC5) | Removed | Removed |
| Links (`a href`, `cite`) | `http`, `https`, `mailto` and page-relative URLs (not `/…` or `\…`) | `http`, `https` and `mailto` only | None (`a` is unwrapped) |
| Media (`src`, `poster`, `srcset`) | As links; `img src` may also be a raster `data:` URL (PNG, JPEG, GIF, WebP, AVIF) | Page-relative only (local copies) | `image href` may be `#fragment` or a raster `data:` URL |

**In every profile:**

- comments are dropped;
- MathML is dropped: render-core's `.math` holds TeX, and KaTeX's output is added in the browser after the policy check (DEC-17's open question for phase 18 decides whether `module` needs a MathML subset);
- `script`, `style`, `template`, `textarea`, `title`, `xmp`, `noscript`, `iframe`, `object`, `embed`, `frame`, `frameset`, `base`, `link` and `meta` go with their contents;
- `form`, `select` and `option` are unwrapped;
- the `style` attribute, event handlers and any attribute not on a list are removed;
- an `opener` token is removed from `rel`, so a link can't give the page it opens `window.opener` (A7).

Attribute names must be plain (lowercase letters, digits and `-_.`; SVG's camel-case names also allow capitals), so they serialize and reparse unchanged. URL values are read as a browser reads them: the parser has already decoded entities, leading and trailing controls and spaces are ignored, and tabs and line breaks anywhere are removed, before the scheme is checked.

**The SVG subset.**

- Kept: shapes, `g`, `defs`, `symbol`, `use`, `marker`, `mask`, `pattern`, gradients, `clipPath`, text, `title` and `desc` (text only), and the filter primitives.
- Unwrapped: `a` and `switch`.
- Dropped: everything else, including `script`, `style`, `foreignObject`, `animate` and `set`.
- References: `href` and `xlink:href` must be `#fragment`.
- Presentation attributes may call only colour, transform, basic-shape, filter and arithmetic functions, and `url(…)` must be `url(#…)`. So CSS image functions that take a URL as a string (`image-set`, `cross-fade`, `image`, `src`) are refused, and so is any backslash.

## Reserved vocabulary

The runtime vocabulary that render-core's page scripts act on (04 M6, T4.5; 01 §3.1). `excerpt` and `svg` strip it. `module` keeps it in iteration 1, because module output embeds render-core's own annotation markup (SEC5, 05 B10). Before third-party modules, host markup moves to placeholders and `module` strips it too (RR6). A test (`t4_5_reserved_vocabulary_matches_the_dev_doc`) keeps this table and `RESERVED_VOCABULARY` in step.

| Kind | Items |
|---|---|
| Attribute prefixes | `data-tx-*`, `data-ann*` |
| Attributes | `data-requires-js`, `data-field` |
| Classes | `tx`, `math` |
| Class prefixes | `ann-*` |

## Idempotence

The output is written canonically and cleaned once more (phase 09 decision E). If that pass changes it, one more runs. If the result is still unstable, the call fails closed with `E-POLICY`. So `sanitize(sanitize(x)) == sanitize(x)` holds by construction, and a property test checks it on 10,000 generated inputs per profile.

**Canonical form.**

- Attributes are double-quoted.
- `&`, `<`, `>` are escaped everywhere, and `"` in attributes.
- In HTML, a no-break space is written as `&nbsp;`.
- A carriage return is written as `&#13;`, because raw it would read back as a line feed. In XML, tab and line feed in attributes are written as character references too.
- A leading newline in `<pre>` is written twice, because the parser drops one.

## Budgets

Over any cap the call returns `E-BUDGET` and no output (04 M9, phase 09 decision D).

| Cap | Value | Why |
|---|---|---|
| Bytes in and out | 16 MiB (`MAX_INPUT_BYTES`) | The `main` cap (DEC-24). Escaping can make output up to six times longer than its input, so each pass's output must fit too, and `assert_policy` can always read what `sanitize` returns. |
| Depth | 128 elements (`MAX_DEPTH`) | Chromium flattens trees deeper than 512, so a deeper tree would parse differently there. |
| Nodes | 500,000 (`MAX_NODES`), each attribute counting as one | Measured below. |
| Attributes per tag | 1,000 (`MAX_ATTRS_PER_TAG`) | html5ever checks each new attribute against the tag's earlier ones, which costs quadratic time. |
| Attribute name length | 256 bytes (`MAX_ATTR_NAME_BYTES`) | The parsers' duplicate checks compare names, so long names make them slower. |
| `xmlns` in an SVG file | 256 (`MAX_SVG_NAMESPACES`), counted wherever the text `xmlns` appears | roxmltree copies the namespaces in scope into each element that declares one. |

A pre-scan (`scan.rs`) counts start tags and attributes before a parser runs, so the attribute caps are enforced before html5ever or roxmltree allocates them. Whether a `<` opens a tag depends on state the scan can't know (a comment, raw text, an attribute value, foreign content). So it follows every `<` that could open one at once, with the tokenizer's rules for the inside of a tag, and merges paths that reach the same state. It stays linear, and it can only count more than a tokenizer reads, never less. During the parse the tree stops growing at the node cap (roxmltree's own node limit is the same cap), and the input is fed in 4 KiB chunks, so a parse that passes a cap stops soon after.

**Measurement.** `spikes/09-sanitizer-memory/` runs the sanitizer as a wasm32 module in wasmtime 48.0.11 with the 256 MiB memory limit render-core runs under. Over 29 worst cases at the caps, the highest peak is 114 MiB (an SVG file at the node cap). On an Apple M2 Max the slowest is html5ever's duplicate-formatting check, at 4.1 s with attribute names that share a long prefix; 16 MiB of `&amp;` takes 1.3 s with `sanitize` and 2.5 s with `assert_policy`. All are under render-core's own deadline, which bounds a slower machine (`E-BUDGET-DEADLINE`). Before the attribute, name-length, output and namespace caps, six of the cases took quadratic time or trapped. The folder's README has the full table.

A pass whose output equals its input isn't repeated: a pass is deterministic, so that output is already its own fixed point.

## Tests

```bash
cargo test -p render-core --locked --lib sanitize
```

```bash
cargo test -p render-core --test sanitizer --locked
```

- Unit tests sit next to the code (`sanitize/tests.rs`, `url.rs`, `scan.rs`, `svg.rs`).
- `tests/sanitizer/` holds the idempotence property tests, the budget tests, the gadget corpus and the reparse differential.
- The fuzz targets `sanitize_module`, `sanitize_excerpt` and `sanitize_svg` sit in `fuzz/`. They run nightly from phase 30.
