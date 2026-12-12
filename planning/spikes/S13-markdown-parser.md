# S13 · Markdown parser: pulldown-cmark vs comrak for content atoms

Phase: 01 · Date: 2026-12-12 · Verdict: confirmed with changes

## Question

01 §3.1, Markdown row: "CommonMark + GFM + the §1.8 math tokenizer; profiles inline, block, note, fragment; atoms with byte ranges (spec §1.7). Parser (pulldown-cmark offsets vs comrak sourcepos) chosen by a spike against the cases."

Sub-claims tested (phase 01 prompt, task 3):

1. The parser gives byte ranges in the clean text for every spec §1.7 atom (character, escape, entity, line break, formula, code span, code block, image, raw HTML, thematic break), after the L2 markers are removed.
2. GFM tables, task lists and strikethrough work, and footnotes can be switched off per part (spec A2).
3. The custom `$`/`$$` tokenizer of spec §1.8 can be plugged into the parser.
4. The parser builds as a `wasm32-unknown-unknown` component with zero imports, at an acceptable size.
5. Output is deterministic.
6. Advisory history is acceptable (04 T4.6).
7. The quadratic-input corpus finishes within the 2 s epoch deadline (04 T4.6, M9).

## Why it matters

- Phase 06–08 (render-core Markdown and annotations): the atom ranges drive gaps, E-MATH, E-CODE and E-ATOM (spec §1.7), segments and the canonical serializer.
- S05 (jco determinism) compiles the chosen parser into its string-heavy test component.
- 04 T4.6 and M9: render-core runs under the epoch deadline, so a super-linear parser path is a denial of service on the author's own machine and in the preview worker.
- 01 §1.2: render-core must build for `wasm32-unknown-unknown` and import nothing.

## Setup

| Item | Version |
|---|---|
| OS | macOS 26.7.3, arm64 |
| Rust | 1.100.1 (root `rust-toolchain.toml`), target `wasm32-unknown-unknown` |
| pulldown-cmark | 0.13.6, `default-features = false` (off: `getopts`, `html`; `html` turned back on only for the HTML-renderer size variant and the bench) |
| comrak | 1.4.0, `default-features = false` (off: `cli`, `syntect-onig` (syntect), `bon`; `shortcodes`, `attributes`, `grid_table`, `phoenix_heex` stay off) |
| wit-bindgen | 0.64.1, features `macros`, `realloc`, `std` (off: `async`, `bitflags`, `macro-string`, `inter-task-wakeup`) |
| wasm-tools | 1.264.0 |
| cargo-deny | 0.22.3, local RustSec database snapshot `advisory-db-3157b0e258782691`, last commit 2026-12-11 |
| Oracle | `planning/design/annotation_ref/annref.py` (spec draft 3), Python 3.11.4, run with `-I` |

Code: `spikes/01-wasm/parsers/`, its own Cargo workspace and `Cargo.lock`.

| Path | Contents |
|---|---|
| `bench/src/pd.rs`, `bench/src/cm.rs` | adapters from each parser to spec §1.7 atoms |
| `bench/src/math.rs` | the §1.8 tokenizer (linear time) and the two-pass "mask" plug-in |
| `bench/src/corpus.rs` | the §1.8 edge cases and the quadratic-input corpus |
| `bench/src/main.rs` | commands `conformance`, `consistency`, `features`, `math`, `quadratic`, `determinism` |
| `tools/oracle_atoms.py`, `tools/oracle_body_atoms.py` | dump the oracle's atoms as byte ranges |
| `corpus/gfm/*.md` | hand-written GFM corpus: lists, block quotes, tables, task lists, escapes, entities, hard breaks, indented code, HTML blocks, reference links, Unicode, tabs |
| `comp-pulldown/`, `comp-comrak/`, `wit/md.wit`, `build-wasm.sh` | minimal components, one per parser |

## Method

All commands run from `spikes/01-wasm/parsers` with `PATH="$HOME/.cargo/bin:$PATH"`.

1. Generate the oracle atoms. For every `.case` source and every `examples/*.md`, `annref.load_parts()` gives each span part's clean text (L2 markers removed) and its atoms. The script writes both, with character offsets converted to UTF-8 byte offsets:

   ```sh
   python3 -I tools/oracle_atoms.py ../../../planning/design/annotation_ref corpus/oracle
   cargo build --release --locked -p s13-bench
   ./target/release/s13-bench write-math-cases
   python3 -I tools/oracle_body_atoms.py ../../../planning/design/annotation_ref corpus/math
   ```

2. Conformance. Atomize each clean text with both parsers and both math modes, then compare the atom list byte for byte with the oracle's. The math modes are **Builtin** (the parser's own dollar-math extension) and **Mask** (the §1.8 tokenizer through the plug-in in step 4).

   ```sh
   ./target/release/s13-bench conformance corpus/oracle
   ./target/release/s13-bench conformance corpus/math
   ```

3. Self-consistency on Markdown the oracle doesn't cover (lists, block quotes, tables, HTML blocks, hard breaks). Every atom must be ordered, non-overlapping and on char boundaries, and its source slice must match its kind (one char, `\p`, `&…;`, `` `…` ``, `$…$`, `![…](…)`). The command also diffs pulldown-cmark against comrak.

   ```sh
   ./target/release/s13-bench consistency corpus/gfm ../../../planning/design/annotation_ref/examples
   ```

4. Math plug-in (`bench/src/math.rs`). Pass 1 parses with math off and collects the inline leaves (paragraphs, headings, table cells and tight-list item text), plus code spans, raw HTML, autolinks, images and link-text ranges. The §1.8 tokenizer scans each leaf left to right with annref's precedence: the construct that starts first wins, and link text is its own container. Pass 2 parses a copy in which every byte of each formula, except newlines and container prefixes, is replaced by `x`. The copy has the same length, so offsets don't change. Pass-2 atoms inside a formula are dropped, and the formula atom is added.

   ```sh
   ./target/release/s13-bench math
   ```

5. Features: GFM tables, task lists, strikethrough, footnotes on and off, `[^x]` with footnotes off, autolink literals, and block syntax in an inline-only part.

   ```sh
   ./target/release/s13-bench features
   ```

6. Quadratic corpus: 29 generated inputs of 5 KB to 4 MB at scale 1 (64 MB at scale 4). The command times "atoms + mask" (both passes, the tokenizer and the merge) and the parser's own HTML renderer, natively, in release mode.

   ```sh
   ./target/release/s13-bench quadratic 1
   ./target/release/s13-bench quadratic 4
   ```

7. Determinism. Each run renders 262 inputs twice in the process and compares. Two separate processes (different hash seeds) write their outputs to files, which are compared with `shasum`:

   ```sh
   ./target/release/s13-bench determinism /tmp/run1
   ./target/release/s13-bench determinism /tmp/run2
   shasum -a 256 /tmp/run1.* /tmp/run2.*
   ```

8. wasm32 components, sizes and imports:

   ```sh
   sh build-wasm.sh
   ```

9. Advisories: `cargo deny --offline check advisories`, and a reading of `~/.cargo/advisory-dbs/advisory-db-3157b0e258782691/crates/{comrak,pulldown-cmark}/`.

## Results

### Atom conformance with the oracle

| Corpus | pulldown / Builtin | pulldown / Mask | comrak / Builtin | comrak / Mask |
|---|---|---|---|---|
| 192 span parts from 94 cases and 3 examples (3,043 atoms: 2,955 text, 40 cite, 14 embed, 11 math, 7 image, 6 code, 5 codeblock, 4 display math, 1 soft break) | 192/192 | 192/192 | 192/192 | 192/192 |
| 36 §1.8 edge cases (33 inside the oracle's Markdown subset) | 29/36 | **33/36** | 32/36 | **33/36** |

With Mask, the only differences are cases m28 (table), m32 (block quote) and m33 (list item). These sit outside the oracle's documented Markdown subset: the oracle reads `|`, `>` and `-` as text, and both parsers correctly find the formula inside the container.

### Self-consistency and cross-parser agreement

```text
Pulldown/Builtin: 8 files, 3028 atoms, 0 inconsistent
Pulldown/Mask:    8 files, 3028 atoms, 0 inconsistent
Comrak/Builtin:   8 files, 3028 atoms, 0 inconsistent
Comrak/Mask:      8 files, 3028 atoms, 0 inconsistent
diff (Mask): 0 only-pulldown, 0 only-comrak in all 8 files
```

The first run found adapter work that each parser needs. All of it is fixed in the adapters, and these are the numbers after the fixes:

| Parser | Raw output | Adapter fix |
|---|---|---|
| pulldown-cmark | An escape `\*` arrives as `Text("*")` whose range leaves out the backslash. | Extend the atom one byte to the left when the byte before it is a `\` that no event covers. |
| pulldown-cmark | Tight list items emit no `Paragraph` event. | Treat item text up to the first nested block as an inline leaf (needed for the math plug-in). |
| pulldown-cmark | An HTML block arrives as one `Html` event per line. | Use the `Start(HtmlBlock)` range as one atom. |
| comrak | Entities are decoded and merged into the surrounding `Text` node (`"b & "` for source `b &amp; `). | Realign the decoded text with the source: one atom per entity. |
| comrak | Escapes are merged into text by default. | Set `parse.escaped_char_spans = true` to get `Escaped` nodes. |
| comrak | Positions are 1-based (line, byte column), end inclusive. | Convert through a line-start table. |
| both | GFM autolink literals: comrak makes `https://example.org/essay` in ex3 one link; pulldown-cmark has no such extension, and the oracle reads it as text. | Turn comrak's `autolink` off, so atoms match the oracle (see Design impact). |

### §1.8 math: built-in extensions vs the spec

Only the rows where a result differs from the §1.8 reference (Mask) are listed. The full 36-row table comes from `s13-bench math`.

| Input | §1.8 / oracle | pulldown built-in | comrak built-in |
|---|---|---|---|
| `$$$$` | no math (empty display) | `$$$$` display | no math |
| `$x$1` | no math (digit after the closing `$`) | `$x$` | no math |
| `[a $x](u) b$` | link; no math | `$x](u) b$` (the formula crosses the link) | `$x](u) b$` |
| `$$a$b$$` | `$$a$b$$` | `$a$` | `$$a$b$$` |
| `price $5 and $x$` | `$5 and $x$` | `$x$` | `$x$` |

In the 33 cases inside the subset, pulldown's built-in math agrees on 28 and comrak's on 31; the Mask plug-in agrees on 33. Neither built-in extension implements §1.8 exactly, so render-core needs its own tokenizer with either parser.

### GFM features and footnotes per part

```text
Pulldown footnotes=false: tables=1 tasks=2 strike=2 footnote_refs=0
Pulldown footnotes=true:  tables=1 tasks=2 strike=2 footnote_refs=1
Comrak   footnotes=false: tables=1 tasks=2 strike=2 footnote_refs=0
Comrak   footnotes=true:  tables=1 tasks=2 strike=2 footnote_refs=1
```

Both parsers take their options per parse call, so footnotes can be on in one part and off in another. Each part is parsed separately (spec §1.2 step 4).

Two observations bear on the spec:

- **`[^x]` with footnotes off.** Input `See [^a] here.\n\n[^a]: https://example.org/\n` renders in both parsers as `<p>See <a href="https://example.org/">^a</a> here.</p>`. CommonMark reads the `[^a]: …` line as a link reference definition, so `[^a]` becomes a link rather than literal text.
- **Inline-only parts.** Neither parser has an inline-only entry point. A title of `# Not a heading`, `1. Not a list`, `> Not a quote`, `---` or 4-space-indented text parses as a heading, list, quote, rule or code block. The oracle reads all of them as inline text.

### wasm32 components (no WASI, `wasm-tools component new`)

Each component exports `parse(src, footnotes) -> list<u32>` (event offsets) and `html(src) -> string`. In the "parse" variant, `html` returns an empty string, so the parser's HTML renderer isn't linked. Built with `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`.

| Parser | Variant | Core module (bytes) | Component | `strip --all` | gzip -9 of stripped | Core imports |
|---|---|---|---|---|---|---|
| pulldown-cmark | parse only | 243,723 | 243,917 | **221,258** | **87,652** | 0 |
| comrak | parse only | 436,927 | 437,121 | **402,807** | **133,597** | 0 |
| pulldown-cmark | with HTML renderer | 274,405 | 274,599 | 248,271 | 96,114 | 0 |
| comrak | with HTML renderer | 513,712 | 513,906 | 469,346 | 154,611 | 0 |

`wasm-tools component wit` on every component shows exports only:

```text
package root:component;

world root {
  export parse: func(src: string, footnotes: bool) -> list<u32>;
  export html: func(src: string) -> string;
}
```

Runtime dependencies are `bitflags`, `memchr` and `unicase` for pulldown-cmark (plus `pulldown-cmark-escape` with `html`). For comrak they are `caseless`, `unicode-normalization`, `tinyvec`, `finl_unicode`, `memchr-n`, `fearless_simd`, `phf`, `rustc-hash`, `smallvec` and `typed-arena`.

### Quadratic corpus (native, release, ms; budget 2,000 ms)

Scale 1, selected rows; the full 29-row table comes from `s13-bench quadratic 1`:

| Input | Bytes | pulldown atoms+mask | pulldown HTML | comrak atoms+mask | comrak HTML |
|---|---|---|---|---|---|
| nested brackets `[[[a]]]` | 40,002 | 2.9 | 1.1 | 3.3 | 1.1 |
| link openers `[](` | 60,001 | 8.9 | 4.1 | 11.1 | 4.9 |
| emphasis run `*a*a*a` | 40,001 | 2.6 | 1.1 | 6.4 | 3.1 |
| mixed delimiters `*a **b` | 140,001 | 9.9 | 3.9 | 13.5 | 4.7 |
| backtick openers `` `a`a `` | 40,001 | 2.1 | 0.6 | 4.4 | 1.7 |
| dollar openers `$a $a` | 60,001 | 1.0 | 1.7 | 1.0 | 1.9 |
| display openers `$$a` | 80,001 | 1.5 | 1.2 | 1.5 | 2.7 |
| deep lists (2,000 levels) | 4,006,000 | 69.9 | 23.6 | 32.7 | 6.2 |
| link-ref chain (5,000 defs + uses) | 131,671 | 4.3 | 1.6 | 9.7 | 4.1 |
| entities `&amp;` | 100,001 | 3.7 | 1.5 | 2.8 | 0.9 |
| many table rows | 120,012 | 7.1 | 3.1 | 27.0 | 13.8 |
| many short lines | 200,000 | 16.8 | 6.4 | 35.4 | 16.1 |

At scale 4 (four times the input), every row grows about four times. The largest is "deep lists" at 64 MB: pulldown 1,407 ms and comrak 509 ms for atoms+mask, and 426 ms and 84 ms for HTML. Its input is itself quadratic in the nesting depth. Every other row stays under 150 ms. The parsers showed no super-linear path on this corpus.

The only quadratic behaviour came from spike code that implements the spec's rules naively, and each case was fixed by a linear rewrite:

| First version | Time | Cause | After the fix |
|---|---|---|---|
| §1.8 scan per `$`, like annref's `scan_inline_math` | 1,714 ms (pulldown) and 1,284 ms (comrak) on `$a $a …`, 60 KB | each failed opener rescans to the end of the paragraph | 1.0 ms (next-valid-close and next-`$$` arrays, backslash-run counts) |
| formula / atom merge | 242 ms on `$$a $$a …` | O(atoms × formulas) | 1.5 ms (one sweep) |
| skip lookup, entity realignment | 96 ms and 339 ms | linear searches | 2.1 ms and 2.8 ms |

These are native timings. The wasm32 timing under wasmtime with an epoch deadline was not measured here: the parsers workspace has no wasmtime host, and wasmtime isn't an approved dependency for it. S04 has the host.

### Determinism

```text
Pulldown: 262 inputs, 27659827 output bytes, identical = true
Comrak:   262 inputs, 27552989 output bytes, identical = true
run1.Pulldown = run2.Pulldown = 1e51d3fa981a5d72131adb120002fbae90e29db2b1ff5829fdbd2dcfe10a9fa7
run1.Comrak   = run2.Comrak   = 6eb24e128c1d844d0fe42dc4750d584a887cc814da449cbe45275fd6bc98c0b6
```

Each output is the atoms plus the HTML for every input. Output matches byte for byte within one process and across two processes. Byte equality between wasmtime and the browser is S05's job.

### Advisory history (04 T4.6)

`cargo deny --offline check advisories` on the parsers workspace reports `advisories ok`.

| Crate | Advisory | Date | Kind | Affects us? |
|---|---|---|---|---|
| comrak | RUSTSEC-2021-0026 (CVE-2021-27671) | 2021-02-21 | XSS: unsafe URL prefixes matched case-sensitively; patched ≥ 0.9.1 | No: 1.4.0, and render-core doesn't use comrak's HTML renderer |
| comrak | RUSTSEC-2021-0063 (CVE-2021-38186) | 2021-05-04 | XSS: ampersands in link targets; patched ≥ 0.10.1 | No (same reasons) |
| pulldown-cmark | RUSTSEC-2026-0414 | 2026-10-18 | DoS: exponential event growth with `ENABLE_WIKILINKS`; patched ≥ 0.13.5 | No: 0.13.6, and wikilinks stay off |
| pulldown-cmark | RUSTSEC-2026-0433 | 2026-10-28 | DoS: quadratic nested image wikilinks with `ENABLE_WIKILINKS`; patched ≥ 0.13.6 | No (same reasons) |

The 04 T4.6 reference "comrak CVE-2023-28626 (quadratic)" has no entry in this RustSec snapshot; no file in the database mentions it. I couldn't verify it offline, and it stays "unverified". Both pulldown-cmark advisories are recent and sit behind an option we don't enable. They show that pulldown-cmark's extension surface has had DoS bugs. Pin the version and keep every unused extension off.

### Recommendation: pulldown-cmark 0.13.6, with render-core's own §1.8 tokenizer through the mask plug-in

| Criterion | pulldown-cmark | comrak |
|---|---|---|
| Atoms vs oracle (192 parts) | 192/192 | 192/192 |
| Atoms on the wider corpus | 0 inconsistencies; identical to comrak | 0 inconsistencies; identical to pulldown |
| Positions | byte ranges directly | line and byte-column, converted; entities merged into text, realigned |
| Built-in math vs §1.8 (33 in-subset cases) | 28/33 | 31/33 |
| Mask plug-in vs §1.8 | 33/33 | 33/33 |
| GFM tables, task lists, strikethrough, footnotes per part | yes | yes |
| GFM autolink literals | **not supported** | supported |
| wasm32, stripped, parse only | **221 KB** (88 KB gzip) | 403 KB (134 KB gzip) |
| Imports | 0 | 0 |
| Runtime dependencies | 3 | 10 |
| Quadratic corpus, scale 1, worst case except deep lists | 9.9 ms | 35.4 ms |
| Advisories | 2 (2026, wikilinks only, fixed) | 2 (2021, HTML renderer, fixed) + 1 unverified |

pulldown-cmark is half the size, has a third of the dependencies, gives byte ranges directly, and was faster on most inputs. Its weaker built-in math doesn't matter, because §1.8 needs the plug-in with either parser. comrak's advantages (autolink literals, closer built-in math, a cancellation callback) are things render-core doesn't need, given the Design impact items below. The epoch deadline replaces cancellation (04 M9).

## Verdict

Confirmed with changes. Both parsers give byte ranges for every spec §1.7 atom. After small adapter fixes, they reproduce the oracle's atoms exactly on all 192 case and example parts, and they agree with each other on a wider GFM corpus. Both build into zero-import `wasm32-unknown-unknown` components, are deterministic, and showed no super-linear path on the quadratic corpus. Neither parser's own dollar math implements spec §1.8, so render-core needs its own tokenizer. The two-pass mask plug-in prototyped here matches the oracle on every in-subset case with either parser, and it must be written in linear time: a direct port of annref's scan took 1.7 s on 60 KB. The recommended parser is pulldown-cmark 0.13.6. The changes are the parser choice and the Design impact items below, one of which is a CONFLICT.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 01 §3.1 Markdown row ("Parser (pulldown-cmark offsets vs comrak sourcepos) chosen by a spike against the cases") | Use pulldown-cmark 0.13.6 (`default-features = false`; tables, task lists and strikethrough on; footnotes only for the notes profile; math, wikilinks, smart punctuation, heading attributes and metadata blocks off). Implement spec §1.8 in render-core with the two-pass mask plug-in, not the parser's `ENABLE_MATH`. | PROPOSAL | 06, 07, 08, S05 |
| Spec §1.8 ("render-core implements them and the checker mirrors them") | Implement the §1.8 scans in linear time: precompute the next valid closing `$` and the next `$$` per position, and count backslash runs. A naive scan, the shape of annref's `scan_inline_math`, is O(n²) on `$a $a …`: 1.7 s natively on 60 KB. Add `$a $a …` and `$$a $$a …` to the quadratic corpus (M9). | PROPOSAL | 06, 30 (fuzz) |
| Spec §1.6: "GFM's `[^x]` is switched off in title, subtitle and body (it is literal text there)" | With footnotes off, both parsers read a body line `[^a]: https://example.org/` as a CommonMark link reference definition, and `[^a]` becomes a link to it, not literal text. Options: (a) the serializer escapes a `[` that is followed by `^` in title, subtitle and body (`\[^a]`), and render-core treats an unescaped definition as literal (pre-pass); (b) amend the spec to say `[^x]` follows ordinary CommonMark link rules there; (c) report a diagnostic for a link reference definition whose label starts with `^`. | CONFLICT | 06, 08 |
| Spec A2 ("CommonMark + GFM + dollar math") with §1.7 ("Each raw HTML tag or autolink: one atom") | Leave GFM autolink literals out of the profile. The oracle reads bare URLs as text (ex3), and pulldown-cmark doesn't support them. The editor writes every link as an inline link (spec §1.5). The Markdown spec (DEC-6) should say so. | PROPOSAL | 06, 08 (Markdown spec) |
| Spec §1.3 ("Title and subtitle are each one paragraph of Markdown inline content") and §1.5 (notes) | Neither parser has an inline-only mode: `# x`, `1. x`, `> x`, `---` and indented text parse as blocks. The inline and note profiles need a rule: the serializer escapes leading block syntax (`\#`, `1\.`, `\>`), and render-core reports E-ENV when an inline part doesn't parse to exactly one paragraph. | PROPOSAL | 06, 08 |
| Spec §1.7 (atom list) | It doesn't cover an HTML block or a task-list marker. Proposed: an HTML block is one block atom (comrak's view; the pulldown adapter merges its per-line events), and `[ ]`/`[x]` are syntax. | PROPOSAL | 06 |
| 04 T4.6 ("quadratic Markdown (cf. comrak CVE-2023-28626; unverified)") | Still unverified: the identifier isn't in the 2026-12-11 RustSec snapshot. With pulldown-cmark chosen, it no longer applies. Record RUSTSEC-2026-0414 and -0433 (pulldown-cmark, wikilinks only) and keep that extension off. | PROPOSAL | 30 |

## Fallback (if refuted)

Not needed. The design names comrak as the alternative, and it passed every test here as well. If pulldown-cmark turns out unsuitable later (for example, if GFM autolink literals become a requirement), the comrak adapter in `bench/src/cm.rs` and the same mask plug-in give identical atoms on every corpus tested. The cost is about 180 KB of extra wasm (stripped).

## Follow-ups

- Run the quadratic corpus under wasmtime with the real epoch deadline and `StoreLimits` once the S04 host exists (phase 07). The numbers here are native.
- S05: compile the pulldown-cmark plus mask pipeline into the string-heavy component and compare wasmtime and browser bytes.
- The user decides the CONFLICT on `[^x]` (spec §1.6). The Markdown spec (DEC-6) owner decides autolink literals, inline-part block syntax, HTML-block atoms and task markers.
- Port the corpus `corpus/gfm/*.md` and the §1.8 edge cases into render-core's tests, with the oracle extended first (spec §5.8, D3) for lists, block quotes and tables.
- Fuzz the adapter and the tokenizer against the oracle (phase 30).
- Mark the 🧪 S13 checkpoint pending in `planning/prompts/PROGRESS.md` and add the row to `planning/spikes/README.md`. This agent didn't touch those files (outside its scope); the phase lead does.

## Sources

- `planning/design/annotation-syntax.md` §1.2, §1.3, §1.5, §1.6, §1.7, §1.8, A2; `planning/design/annotation_ref/annref.py` and its cases and examples.
- `planning/design/01-system-architecture.md` §1.2, §3.1.
- `planning/design/04-stride-threat-model.md` T4.6, M9.
- pulldown-cmark 0.13.6 and comrak 1.4.0 sources in `~/.cargo/registry/src/` (`Options`, `into_offset_iter`, `Sourcepos`, `parse.escaped_char_spans`, `handle_dollars`).
- RustSec advisory database snapshot `~/.cargo/advisory-dbs/advisory-db-3157b0e258782691` (commit 9af89d8, 2026-12-11).
