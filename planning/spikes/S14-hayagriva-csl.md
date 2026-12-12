# S14 · Hayagriva: CSL-JSON mapping, APA clusters, Chicago notes, zero-import wasm

Phase: 01 · Date: 2026-12-12 · Verdict: confirmed with changes

## Question

01 §3.1, Citations row: "CSL via **Hayagriva** (official CSL styles; ~100 bundled, incl. APA and Chicago). References are CSL-JSON items in the entry's `references` part (§5.2; the CSL-JSON mapping is a spike item). render-core assigns b-numbers (B5: same source + locator reuses, a new locator gets a new number in short form); APA in-text "(Smith, 2020)" (B6)."

Spec §7.3, adjacent citations: "The members go to CSL as one citation cluster, so the style decides their order and any collapsing. APA 7 orders by author and collapses repeated authors ("Smith, 2020, 2021"). DEC-15's example "(Smith, 2020; Doe, 2021)" therefore renders as "(Doe, 2021; Smith, 2020)"."

01 §1.2: "CI asserts that the component imports nothing at all (no WASI, no host functions)."

Sub-claims tested (phase 01 prompt, task 4):

1. The spec §7.4 `references` TOML maps one for one to Hayagriva input.
2. APA 7 and Chicago notes-bibliography render from the bundled official CSL styles. The spike also checks how those styles are bundled and licensed.
3. Adjacent APA groups render as one cluster in the style's order, matching cases v40–v43.
4. Chicago gives a full note first and a short note for a later b-number of the same source (N-CITE, v32).
5. The library builds into a `wasm32-unknown-unknown` component with zero imports. The spike records its size.

## Why it matters

- Phase 10 (citations) depends on this. The phase 01 prompt says: "If S14 shows Hayagriva can't build without imports, phase 10 needs a decision."
- The group markup in spec §7.3 needs each member of an APA cluster as its own link, in rendered order. CSL renders a cluster as one string, so render-core must be able to split it back into members.
- 01 §1.2 and §3.6: render-core must be byte-deterministic and must not panic on author input (`.claude/rules/rust.md`).

## Setup

| Item | Version |
|---|---|
| OS | macOS 26.7.3, arm64 |
| Rust | 1.100.1 (root `rust-toolchain.toml`), target `wasm32-unknown-unknown` |
| hayagriva | 0.10.1, `default-features = false`, features `archive` and `csl-json`. Turned off: `biblatex` (render-core reads CSL-JSON from TOML, not BibTeX). Not enabled: `cli`. |
| citationberg | 0.7.0 (via hayagriva; feature `json` via `csl-json`) |
| toml | 1.2.3, `default-features = false`, features `parse`, `serde` |
| serde | 1.0.230 |
| wit-bindgen | 0.64.1, features `macros`, `realloc`, `std` |
| wasm-tools | 1.264.0 |
| cargo-deny | 0.22.3, local RustSec snapshot `advisory-db-3157b0e258782691` (2026-12-11) |

Code: `spikes/01-wasm/csl/`, its own Cargo workspace and `Cargo.lock`.

| Path | Contents |
|---|---|
| `comp/src/core.rs` | TOML → CSL-JSON mapping, locator labels, rendering, and the cluster split. Shared by the bench and the component. |
| `bench/src/main.rs` | all scenarios: cases v32, v34, v40–v43, collapsing, disambiguation, a date range; plus `timing` |
| `comp/src/lib.rs`, `wit/csl.wit`, `build-wasm.sh` | the component |

`toml` is a direct dependency here. `serde_path_to_error`, `ciborium`, `quick-xml`, `serde_yaml`, `icu_*` and `url` come in through hayagriva and citationberg. `cargo fetch --locked` also downloaded `crunchy 0.2.4`, a target-specific dependency of `half` (via `ciborium`) that is already in the lockfile, so that `cargo deny` could read the metadata offline.

## Method

All commands run from `spikes/01-wasm/csl` with `PATH="$HOME/.cargo/bin:$PATH"`.

1. Mapping (spec §7.4). `toml::from_str` reads the part into a table. For each top-level table, the code checks that `type` is present (else E-REF-SYNTAX), inserts `id` = the table key, and converts the table with serde straight into `citationberg::json::Item` (`BTreeMap<String, Value>`). No field-by-field code is involved.
2. Rendering. Styles come from the archive by name: `apa` and `chicago-notes` (CMOS 18th edition, notes and bibliography); `chicago-shortened-notes` is shown for comparison. Each spec cluster becomes one `CitationRequest`. In note styles, cluster k gets note number k + 1, so the note number is the b-number. Uncited items are added as one hidden citation so that every item reaches the bibliography (spec §7.4). Plain-text locators are mapped to a CSL locator type through a label table (`p.`, `pp.`, `chap.`, `sec.`, `§`, `para.`, `fig.`, `vol.`, `l.`, `ll.`; anything else is a page).
3. Cluster split. The rendered cluster is walked as Hayagriva's `ElemChildren` tree. Each `Elem` with `meta = ElemMeta::Entry(i)` is member i of the request, and every other node (parentheses, delimiters) is glue.
4. Run all scenarios, and repeat runs to check determinism:

   ```sh
   cargo build --release --locked -p s14-bench
   ./target/release/s14-bench out.txt   # all scenarios; the last one aborts (see Results)
   for i in 1 2 3 4 5 6 7 8 9 10; do ./target/release/s14-bench d$i; done; shasum -a 256 d*
   ./target/release/s14-bench timing
   ```

5. Component, imports and size:

   ```sh
   sh build-wasm.sh
   ```

   The script builds `s14-comp` twice. The default looks up any archived style by name; `--features fixed-styles` names only APA and Chicago notes as constants. For each build it runs `wasm-tools component new` and `wasm-tools strip --all`, counts `(import` lines in `wasm-tools print` of the core module, and runs `wasm-tools component wit`.

6. Advisories: `cargo deny --offline check advisories`. To see which crates are actually linked, grep the function names in `wasm-tools print`.

## Results

### Mapping (spec §7.4)

The case data maps one for one:

```text
smith2020 = Item({"author": Names([Item(NameItem { family: "Smith", given: Some("Jane"), .. })]),
  "id": String("smith2020"), "issued": Date(DateParts { date_parts: [[2020]], .. }),
  "title": String("Margins and Meaning"), "type": String("book")})
```

Invalid input is rejected with an error, not a panic:

| Input | Result |
|---|---|
| `[x]` without `type` | `E-REF-SYNTAX: [x] has no type` |
| `issued = 2.5` | `E-REF-SYNTAX: [x]: data did not match any variant of untagged enum Value in 'issued'` |
| `x = 1` (top-level value) | `E-REF-SYNTAX: [x] is not a table` |
| `[x` | `E-REF-SYNTAX: TOML parse error at line 1, column 3 … unclosed table` |

One valid CSL-JSON input is not handled safely. A date range, `issued = {date-parts = [[2020], [2021]]}`, reaches `hayagriva-0.10.1/src/csl/taxonomy.rs:759`, `panic!("ranges are not supported")`, in `EntryLike for citationberg::json::Item`. The bench process aborted with exit code 134. In wasm with `panic = "abort"`, this is a trap.

### APA 7 clusters vs the cases

| Case | Clusters sent (body order) | Hayagriva output | Members, rendered order | Expected by the case | Match |
|---|---|---|---|---|---|
| v34 | [smith2020 p. 45] | `(Smith, 2020, p. 45)` | smith2020 | `>(Smith, 2020, p. 45)</a>` | yes |
| v40 | [smith2020, doe2021 p. 4]; [essay2025] | `(Doe, 2021, p. 4; Smith, 2020)`; `(Rivera, 2025)` | doe2021, smith2020 | `data-cite-refs="doe2021 smith2020"`, links "Doe, 2021, p. 4" and "Smith, 2020"; `>(Rivera, 2025)</a>` | yes |
| v42 | [smith2020]; [doe2021, essay2025] | `(Smith, 2020)`; `(Doe, 2021; Rivera, 2025)` | doe2021, essay2025 | `<cite>(Doe, 2021; Rivera, 2025)</cite>`, `data-cite-refs="doe2021 essay2025"` | yes |
| v43 | [smith2020, doe2021, essay2025] | `(Doe, 2021; Rivera, 2025; Smith, 2020)` | doe2021, essay2025, smith2020 | `<cite>(Doe, 2021; Rivera, 2025; Smith, 2020)</cite>`, `data-cite-refs="doe2021 essay2025 smith2020"` | yes |

The split gives exactly what the spec's group markup needs:

```text
cluster [("smith2020", ""), ("doe2021", "p. 4")]
  html:    (Doe, 2021, p. 4; Smith, 2020)
  members: [(1, "Doe, 2021, p. 4"), (0, "Smith, 2020")]
  glue:    ["(", "; ", ")"]
```

The member index (`ElemMeta::Entry(i)`) is the position in the request, so render-core can attach each link's `cite-ref-N` and `data-cite-ref` from body order. The glue strings are the style's prefix, delimiter and suffix.

Collapsing repeated authors (extra item `smith2021`; not in any case):

```text
cluster [smith2021, doe2021, smith2020]
  html:    (Doe, 2021; Smith, 2020; 2021)
  members: [(1, "Doe, 2021"), (2, "Smith, 2020"), (0, "2021")]
```

The style orders and collapses as designed, but the delimiter between the collapsed years is `; `, not the `, ` in the spec example "Smith, 2020, 2021". Hayagriva (`csl/mod.rs` line 298) falls back to the layout delimiter when the style sets no `cite-group-delimiter`. CSL 1.0.2 specifies `, ` as the default.

Two more APA quality issues showed up. Neither affects the cases' `html_has` strings.

| Issue | Observed output |
|---|---|
| A `webpage` with only a year renders a stray comma in the bibliography | `Rivera, A. (2025,). Thinking in the Margin.` |
| Year suffixes follow citation order rather than title order | Two 2020 Jane Smith books, Beta cited first: Beta = 2020a, Alpha = 2020b. A cluster `[s1, s3, s2]` renders `(Smith, 2020b; 2020a; Smith, 2020c)`. |

### Chicago notes (v32, v41)

v32 sends one citation per b-number, with note number = b-number. The b1 reuse sends nothing: render-core reuses the note (B5).

| b-number | Citation | `chicago-notes` output | Form | v32 expects |
|---|---|---|---|---|
| b1 | smith2020, p. 45 | `Jane Smith, <i>Margins and Meaning</i> (2020), 45.` | full | full |
| b2 | doe2021 | `John Doe, <i>Notes on Notes</i>, 2021.` | full | full |
| b3 | smith2020, p. 50 | `Smith, <i>Margins and Meaning</i>, 50.` | short | short |

(`<i>…</i>` stands for Hayagriva's `<span style="font-style: italic;">…</span>`.) Chicago prints page locators without "p.", which is the style's choice; the checker's "p. 45" is a stand-in (spec §7.3). The bibliography order is Doe, Rivera, Smith, which matches v32's `["doe2021", "smith2020"]`. v41 (Chicago, adjacent) gives three separate full notes, one per b-number, as the spec requires. `chicago-shortened-notes` gives short notes from the first citation on, so it is not the style for N-CITE's full-then-short rule.

### Bundled styles and licence

- The `archive` feature embeds 92 styles as CBOR (`archive/styles/*.cbor`, 1,997,228 bytes in total) and 63 CSL locales (`archive/locales/*.cbor`, 1,120,599 bytes), through `include_bytes!` in `src/csl/archive.rs`. APA is 64,578 bytes and Chicago notes-bibliography 181,216 bytes.
- `archive::locales()` deserializes all 63 locales on every call. `ArchivedStyle::get()` deserializes one style.
- Licence: hayagriva's code is MIT/Apache-2.0. Its README says: "Hayagriva includes CSL styles that are licensed as CC-BY-SA 3.0 Deed if the `archive` feature is enabled." The NOTICE covers "The CSL styles and locales found in `archive/`". The archive credits Brenton M. Wiernik and Andrew Dunning for APA 7 and Andrew Dunning for CMOS 18th edition.
- `ArchivedStyle::TurabianFullnote8` points to the CMOS 17th edition notes style. Name lookups by `chicago-notes` and `chicago-fullnotes` both give `ChicagoNotes` (18th edition).

### Component: imports and size

```text
all-styles   core= 5356024 component= 5356145 stripped= 5140375 gzip-9= 1071291 core-imports=0
fixed-styles core= 3881343 component= 3881464 stripped= 3665532 gzip-9=  935851 core-imports=0
--- wasm-tools print out/core-all-styles.wasm | grep '(import'
(no import lines)
--- wasm-tools component wit out/csl-all-styles.stripped.wasm
package root:component;

world root {
  record cite {
    key: string,
    locator: string,
  }

  export render: func(style: string, references: string, clusters: list<list<cite>>, notes: bool) -> result<list<string>, string>;
}
```

| Build | Core module (bytes) | `strip --all` | gzip -9 | Code section | Data section |
|---|---|---|---|---|---|
| any archived style by name | 5,356,024 | 5,140,375 | 1,071,291 | 1,124,585 | 4,013,361 |
| APA and Chicago notes only (`fixed-styles`) | 3,881,343 | 3,665,532 | 935,851 | 1,119,605 | 2,543,497 |

Zero imports in both builds, with no feature flags needed beyond turning off `biblatex`. LTO drops the unreferenced styles once the two styles are named as constants (about 1.47 MB). What remains in the data section is mainly all 63 locales (1.12 MB, kept by `locales()`), the two styles (0.25 MB) and ICU collation and normalization data. The S13 parser for comparison is 221 KB stripped.

### Runtime cost (native, release)

```text
locales() [63 locales]: 48.9 ms; style(apa): 1.15 ms; style(chicago-notes): 3.17 ms; render(v40, apa) total: 51.7 ms
```

About 95% of a render is `locales()`. The wasm cost wasn't measured: there is no wasmtime host in this workspace, and wasmtime isn't an approved dependency for it. **The component was built and its imports checked, but it wasn't executed in wasm here.** The rendering results above are from the native build of the same `core.rs`.

### Determinism

Ten separate processes produced byte-identical output, including the disambiguation scenario (SHA-256 `df10094d…c564a`, 10/10). Hayagriva keeps `std` `HashMap`s keyed by pointers (`csl/mod.rs` lines 140, 240, 294, 385, 892, 1101); in the code read they serve as lookups. On `wasm32-unknown-unknown`, `RandomState` has no entropy source, which suits the zero-import requirement. A browser-vs-wasmtime byte comparison belongs in S05.

### Advisories

`cargo deny --offline check advisories` on the csl workspace:

| Advisory | Crate (path) | Kind | Linked into the component? |
|---|---|---|---|
| RUSTSEC-2026-0194 | quick-xml 0.38.4 (citationberg 0.7.0 requires `^0.38.1`; fixed in ≥ 0.41.0) | DoS: quadratic duplicate-attribute check | No XML parser code: the only `quick_xml` symbols are 4 generic `alloc` and `fmt` instantiations. Styles come from CBOR, not XML. |
| RUSTSEC-2026-0195 | quick-xml 0.38.4 (same path) | DoS: unbounded namespace allocation in `NsReader` | Same |
| RUSTSEC-2024-0449 | unsafe-libyaml (via serde_yaml, a non-optional hayagriva dependency) | unmaintained | Only generic instantiations (1 `unsafe_libyaml`, 10 `serde_yaml` symbols). The YAML reader isn't called. |
| RUSTSEC-2024-0436 | paste (proc-macro) | unmaintained | No: build time only |

The root `deny.toml` check would fail on these four. Each needs a documented `ignore` with the reason above, or an upstream release.

## Verdict

Confirmed with changes. Hayagriva 0.10.1 builds into a `wasm32-unknown-unknown` component with **zero imports**. Only `biblatex` needs to be off; `archive` and `csl-json` stay on, and phase 10 needs no decision on imports. The size is 3.67 MB stripped (0.94 MB gzip) when the two site styles are named as constants, and 5.14 MB when any style can be looked up. The spec §7.4 TOML maps one for one into `citationberg::json::Item` through serde. APA clusters reproduce cases v34 and v40–v43 exactly: order, parentheses and delimiters. The cluster can be split per member through `ElemMeta::Entry(i)`, which the §7.3 group markup needs. Chicago notes give full, full, short for v32's b1, b2, b3, and separate notes for v41.

The changes:

- A valid CSL-JSON date range panics inside Hayagriva, so render-core must reject it in the mapping.
- Plain-text locators need a label-to-CSL mapping.
- Hayagriva joins collapsed same-author years with "; ", not the spec example's ", ".
- `locales()` dominates the run time.
- Four advisories need recorded exceptions.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| Spec §7.3: "APA 7 orders by author and collapses repeated authors ("Smith, 2020, 2021")" | Hayagriva 0.10.1 with the bundled APA style renders `(Doe, 2021; Smith, 2020; 2021)`. It collapses, but uses the layout delimiter `; ` because the style sets no `cite-group-delimiter`, and Hayagriva doesn't apply CSL's `, ` default. Options: (a) accept the engine output and amend the spec example; (b) set `cite_group_delimiter = Some(", ")` on the loaded APA style in render-core before rendering (a one-line patch, deterministic); (c) report it upstream and wait. No case covers it, so the cases still pass. | CONFLICT | 10 |
| Spec §7.4 ("`issued = {date-parts = [[2020, 5]]}`"; invalid items are E-REF-SYNTAX) | Valid CSL-JSON date ranges (`date-parts` with two dates) panic in Hayagriva (`taxonomy.rs:759`), which is a trap in wasm. render-core must report E-REF-SYNTAX for any date variable with more than one `date-parts` entry, before calling Hayagriva. Add an invalid case for it after the checker is updated (spec §5.8). | PROPOSAL | 10 |
| Spec §7.3 ("The locator is plain text (`p. 45`, `pp. 33–35`, `chap. 2`)") | CSL needs a locator type plus a value. render-core maps a leading label to a CSL locator (`p.`/`pp.` page, `chap.` chapter, `sec.`/`§` section, `para.`, `fig.`, `vol.`, `l.`/`ll.`); unlabelled text is a page. The spec or the editor's citation form should list the labels. | PROPOSAL | 10 |
| 01 §3.1 Citations row ("official CSL styles; ~100 bundled") | Use the `archive` feature but name only APA (`AmericanPsychologicalAssociation`) and CMOS 18th edition notes-bibliography (`ChicagoNotes`) as constants, which saves 1.47 MB of wasm. Load the styles and the en-US locale once per render-core instance, not per call (`locales()` takes 49 ms of a 52 ms render natively). Loading only en-US would need `ciborium` as a direct dependency or the XML route (quick-xml advisories); decide in phase 10. | PROPOSAL | 07, 10 |
| 01 §3.1 Citations row; licensing | The bundled CSL styles and locales are CC-BY-SA 3.0 (hayagriva NOTICE). `render-core.wasm` will contain them, so the repository needs a third-party notice with attribution (APA: Brenton M. Wiernik, Andrew Dunning; CMOS 18th edition: Andrew Dunning; plus the CSL locale credits) and the licence link. The rendered citation text on the site is output, not the style. | PROPOSAL | 10, 30 |
| Spec §7.3 markup table; 01 §3.2 | Hayagriva's `BufWriteFormat::Html` writes inline `style="font-style: italic;"`. render-core should walk `ElemChildren` itself, emit semantic elements (`<i>`, `<b>`, `<sup>`) and escape text itself, so that the Figma CSS controls the look (G6) and markup stays render-core's. The same walk gives the per-member split. | PROPOSAL | 10 |
| 04 M21 (dependencies), root `deny.toml` | Record the RUSTSEC-2026-0194 and -0195 (quick-xml via citationberg), RUSTSEC-2024-0449 (unsafe-libyaml via serde_yaml) and RUSTSEC-2024-0436 (paste) exceptions, each with the reason "not linked / not reachable from author input", once hayagriva enters the root workspace. Watch for a citationberg release with quick-xml ≥ 0.41. | PROPOSAL | 10, 30 |

## Fallback (if refuted)

Not needed. The design names no fallback for Hayagriva. The open risk is the CONFLICT above, which option (b) settles without changing the library.

## Follow-ups

- Execute the component in wasmtime (S04 host) and through jco (S05) on these scenarios, and compare the bytes with the native output recorded here. Not done in this spike.
- The user decides the CONFLICT on collapsed-year delimiters (spec §7.3).
- Phase 10: report or patch the APA `webpage` "(2025,)" output and the year-suffix ordering (Beta = 2020a before Alpha) upstream, or note them as known.
- Extend the checker (spec §5.8) with a date-range E-REF-SYNTAX case and a same-author collapse case before porting.
- Mark the 🧪 S14 checkpoint pending in `planning/prompts/PROGRESS.md` and add the row to `planning/spikes/README.md`. This agent didn't touch those files (outside its scope); the phase lead does.

## Sources

- `planning/design/annotation-syntax.md` §7.3, §7.4; cases v32, v34, v40, v41, v42, v43 in `planning/design/annotation_ref/cases/`.
- `planning/design/01-system-architecture.md` §1.2, §3.1.
- `planning/design/04-stride-threat-model.md` T4.6, M21.
- hayagriva 0.10.1 sources: `README.md` (licence), `NOTICE`, `src/csl/archive.rs`, `src/csl/mod.rs` (`BibliographyDriver`, cite grouping at line 290ff), `src/csl/elem.rs` (`ElemMeta::Entry`), `src/csl/taxonomy.rs` (CSL-JSON `EntryLike`, line 759).
- citationberg 0.7.0 `src/json.rs`.
- RustSec advisory database snapshot `~/.cargo/advisory-dbs/advisory-db-3157b0e258782691` (2026-12-11).
