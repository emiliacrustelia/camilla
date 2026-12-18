# Citations and references (APA, Chicago)

Status: in progress · Since: Unreleased (0.1 target) · Designs: none yet (reader pop-ups: phase 18; authoring UI: phase 20)

## What it does

You cite a source from the body of an entry, and Camilla formats the citation and the bibliography in the style your site uses: APA 7 or Chicago notes-bibliography. Every reference you list appears in the entry's bibliography, cited or not. Today you write citations and references as text in the entry source. Reader pop-ups and the authoring UI come in later phases (see Limitations).

## How to use it

1. Add a `references` part to the entry. It holds one TOML table per source, in the TOML form of CSL-JSON. The table's key is the reference key.
2. Cite a source in the body with an image whose destination is `cite:KEY`. The image description is the optional locator.
3. Choose the style once for the whole site (see Configuration).

```text
::: body
Margin notes help readers ![p. 45](cite:smith2020), though some disagree ![](cite:doe2021).
:::

::: references
[smith2020]
type = "book"
title = "Margins and Meaning"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2020]]}

[doe2021]
type = "article-journal"
title = "Notes on Notes"
author = [{family = "Doe", given = "John"}]
issued = {date-parts = [[2021]]}
:::
```

### Reference keys and fields

- A key is letters, digits, `-` and `_`, starts with a letter or digit, and has at most 64 bytes (for example `smith2020`).
- Each item needs a `type` that is a CSL type (`book`, `article-journal`, `webpage` and so on). Other fields are the CSL-JSON fields: `title`, `author`, `issued`, `publisher`, `DOI`, `URL` and so on.
- Citations go in the body only. A citation in the title, subtitle or a note is an error (E-EMBED-PART, E-NOTE-CONTENT).
- One citation cites one source. An annotation covers a citation whole or not at all.

### Locators

The image description is the locator. Backslash escapes are resolved and runs of whitespace collapse to one space. A label at the start sets the kind of locator, with or without a space after it:

| You write | Meaning |
|---|---|
| `p.`, `pp.` | page |
| `chap.` | chapter |
| `sec.`, `§` | section |
| `para.` | paragraph |
| `fig.` | figure |
| `vol.` | volume |
| `l.`, `ll.` | line |
| anything else (`45`, `preface`) | a page |

So `![45](cite:smith2020)` and `![p. 45](cite:smith2020)` give the same result, and `![preface](cite:smith2020)` is read as the page "preface" (APA: "p. preface"). A label with nothing after it, such as `p.`, is also read as a page. A hyphen in a page range prints as an en dash (`33-35` becomes `33–35`).

### Chicago notes-bibliography

- Each citation is a marker `[bN]` in the text. The entry ends with a "Citations" list of the notes, then a "Bibliography".
- Citations get b-numbers in body order: b1, b2, and so on. They are separate from the annotation numbers.
- A citation with the same key and the same locator reuses its b-number. A different locator gets a new b-number.
- A source's first note is the full note. Its later notes are the short note. There is no "Ibid.".
- Each note links back to the first citation in the text that uses it.

### APA 7

- A citation is the parenthetical, for example "(Smith, 2020, p. 45)". It links to the bibliography entry. The bibliography is headed "References".
- The b-numbers exist in the entry model but are never shown.
- Adjacent citations merge into one parenthetical (N-CITE-GROUP, DEC-15): `![](cite:smith2020) ![p. 4](cite:doe2021)` reads "(Doe, 2021, p. 4; Smith, 2020)". The style decides the order of the members and collapses repeated authors ("Smith, 2020, 2021"). Each member stays a separate link.
- Two citations merge only when all of these hold:
  1. They are in the same block (a paragraph break always separates them).
  2. Only whitespace lies between them: spaces, tabs or a line break. A comma, a word or any other text keeps them apart.
  3. They sit in the same emphasis or link, and under the same annotations. An annotation boundary or emphasis around only one of them keeps them apart.
  4. No range anchor starts or ends between them.
- Chicago never merges: each citation keeps its own marker.
- Where a merged APA citation would lose a member's text (see "Same-surname authors" below), render-core writes that citation ungrouped instead: "(Smith, n.d.; Smith, n.d.; Smith, 2020)".

### Bibliography

- The bibliography lists every valid reference of the entry, in the style's order. That includes references nothing cites (the checker warns, see Diagnostics) and references that only an excerpt uses (see [excerpts](excerpts.md)).
- An entry with references but no citations still gets its bibliography. Without references there is no bibliography.
- References belong to one entry. A site-wide library is an open question in the spec (05 B30).

### Diagnostics

| Code | Meaning |
|---|---|
| `E-REF-SYNTAX` | The `references` part isn't valid TOML, a key isn't a valid reference key, an item isn't a table, `type` is missing or isn't a CSL type, an `id` field differs from the key, or a field can't be read. Date ranges and malformed dates are refused here too (see Limitations). |
| `E-REF-MISSING` | A citation (or an excerpt's `ref`) names a key that isn't in the `references` part. A key whose item is invalid counts as present, so it isn't reported twice. |
| `W-REF-UNUSED` | A valid reference that no citation and no excerpt uses. It still appears in the bibliography. |
| `E-BUDGET` | The entry has more than 250 references, more than 500 citations, or more than 100 citations in one group. A module's `refs` value over 1 MiB is refused too. |
| `E-CITE-ENGINE` | The citation style couldn't be loaded from the styles built into render-core. Nothing you wrote causes it: the styles ship with render-core and a test loads both, so it means a bug. |

Citation syntax errors use the embed codes, described in [annotations](annotations.md): `E-EMBED-SYNTAX` (a `cite:` destination that isn't `cite:KEY`) and `E-EMBED-PART` (a citation outside the body).

## Configuration

| Setting | Where | Default | Meaning |
|---|---|---|---|
| `citation-style` | `_source/_site/config.toml` | None: the key is required in the site config. Before a site config is loaded (for example a bare entry preview), render-core uses `"chicago"`. | `"apa"` or `"chicago"`. One style for the whole site, never per entry (B4). |

## Limitations

- **Later phases.** Reader pop-ups on citations: phase 18. The authoring UI (inserting citations, editing references): phase 20. Until then you edit the source text.
- **Limits.** At most 250 references, 500 citations, and 100 citations in one group of adjacent citations per entry (E-BUDGET). The same limits apply to each `content.markdown` call.
- **Date ranges are refused.** A date with more than one `date-parts` entry, a `raw` date with `/`, a date with no part or more than three, a month outside 1–12 or a day outside 1–31 is E-REF-SYNTAX (DEC-16).
- **Locators.** The labels above are the only ones. Other text is a page.
- **Known limitations from Hayagriva 0.10.1.** Camilla formats with Hayagriva and the official APA 7 and CMOS 18 styles. This version differs from the style guides in the ways below. They are pinned by the `QUIRK` notes in `crates/render-core/tests/golden/csl/`. Hayagriva's main branch fixes some of them, so output may change when it is upgraded.

  Names and years in APA:
  - *Same-surname authors* aren't told apart by initials: two authors named Smith both read "Smith", and the style adds year letters instead ("2020a") where APA 7 wants "J. Smith, 2020".
  - *Year suffixes follow citation order,* not the bibliography order APA 7 wants. The work cited first gets "a". The same holds for "n.d.-a" and "n.d.-b".
  - *Several works by one author in one group* may read oddly ("Smith, n.d.-b, a, 2020b, 2020a, 2021") because the style collapses years, not suffixes.
  - *Same-surname co-authors* lose their initials in the bibliography ("Smith. (2020)."), and undated works by them show "(n.d.)" without a suffix.
  - *A long author list* prints its last author after an ellipsis character ("Shaw, S., … Vance, V.") where APA 7 prints three spaced periods.

  Dates and types:
  - *An APA webpage with only a year* reads "(2025,)".
  - *An undated APA webpage* prints "Retrieved" before the URL.
  - *Report numbers with a hyphen* (`ERI-22-7`) read as a range ("Report Nos. ERI-22–7") in both styles.
  - *A publisher that is also the author* is printed twice in APA. Leave `publisher` out for APA.

  Text in titles:
  - *Rich-text tags in titles aren't read.* `<i>`, `<sub>`, `<sup>` and `nocase` spans show as text. Chicago headline case also changes the words inside them ("Hamlet" becomes "hamlet"; "iPhone" becomes "iphone").
  - *Straight double quotes* inside a Chicago quoted title stay double; CMOS 18 wants single.
  - *Chicago headline case* doesn't lowercase every preposition ("Margins Without a Date").
  - *Chicago notes* put the final period outside the closing quotation mark.
  - *Links* (URLs, DOIs) in citations and the bibliography are text, not links.

  If a merged APA citation would lose a member's text (the same-surname case), the ungrouped form above is used.

## Requirement IDs

B1, B4, B5, B6, DEC-15 (adjacent APA citations), DEC-16 (Hayagriva, locators, date refusals), DEC-23, DEC-27 (styles, E-CITE-ENGINE, caps); spec §7.3 (citations), §7.4 (references), N-CITE, N-CITE-GROUP. Resource limit: 04 M9.

## Security notes

- Everything you write in a reference is escaped when printed. Text in titles doesn't become markup.
- The reference and citation caps protect the editor from long builds: formatting time grows with references and citations, and an APA group costs more the longer it is (04 M9).

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-15 | Unreleased | First in progress: syntax, `references` part, APA and Chicago formatting, bibliography, diagnostics. No reader pop-up and no authoring UI yet. | [#35](https://github.com/emiliacrustelia/camilla/pull/35) |
