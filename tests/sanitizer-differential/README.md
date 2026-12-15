# Sanitizer reparse differential

This checks that every browser engine reads the sanitizer's output as the same tree render-core read it as (04 M6, T4.4; phase 09 task 7, decision F). A difference is a parser differential, the root of mutation XSS: markup the sanitizer judged in one shape that a browser builds in another.

## What it checks

1. `cargo test` writes `target/sanitizer-differential/cases.json`. Each case is one sanitized output, with its profile (`module`, `excerpt` or `svg`) and its `outline`: the tree render-core's own parser builds from that output, one line per node.
2. `run.mjs` launches Chromium, Firefox and WebKit headless. In a blank page it parses each output with `DOMParser` and builds the same outline:
   - `module` and `excerpt`: `'<!DOCTYPE html><body>' + output` as `text/html` (no-quirks, as published pages are), walking the children of `<body>`;
   - `svg`: the output as `image/svg+xml`, walking from the root `<svg>`. A `parsererror` is a failure.
3. It compares the two outlines line by line and prints, per engine, how many cases agree and the first differences. It exits 1 on any difference or launch failure.

The cases are:

| Source | Profiles | Count |
|---|---|---|
| The gadget corpus (`crates/render-core/tests/sanitizer/corpus.rs`) | all three | about 350 outputs |
| Generated tag soup (fixed seed) | `module`, `excerpt` | 1,600 inputs |
| Generated SVG files (fixed seed) | `svg`, `module` | 600 inputs |
| Nesting at 127 and 128 levels (`div`, `b`, tables, inline SVG, SVG files) | as fits | 16 outputs |

Inputs that sanitize to an error (E-BUDGET, E-SVG) have no output and are skipped.

### How the outlines are compared

- Adjacent text nodes are merged on both sides, as `Node.normalize()` would. XML parsers may split text at character references, and Blink and WebKit split text longer than 65,536 characters.
- In SVG files, namespace declarations (`xmlns`, `xmlns:*`) are skipped: render-core's XML tree holds them as namespaces, not attributes.
- The page reads nodes through the DOM prototypes' getters, so markup that clobbers `form.attributes` can't fool the walk.

### What it does not check

`DOMParser` parses with scripting off, and a page load parses with scripting on, so `<noscript>` reads differently here than on a published page. The sanitizer never writes `<noscript>`, so outputs are unaffected. Don't use this harness to compare how *inputs* parse.

## How to run

From the repository root:

```sh
cargo test -p render-core --test sanitizer --locked -- differential::
pnpm --dir tests/sanitizer-differential install --offline
pnpm --dir tests/sanitizer-differential test
```

Options, passed after `node run.mjs` (or `pnpm --dir tests/sanitizer-differential test -- …`):

- `--engine=chromium|firefox|webkit`: one engine only.
- `--show=N`: print the first N differences per engine (default 10).
- `--cases=path`: read another cases file.

The project pins `playwright` 1.66.0, the version spikes 02 and 04 use. It runs the browsers already in the local Playwright cache (Chromium 1259, Firefox 1586, WebKit 2405). Don't run `playwright install`: downloading browsers is a network install that needs the user's OK (04 M21).

## CI

None yet. This runs locally in phase 09; its CI job is recorded for phase 30.
