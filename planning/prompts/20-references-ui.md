# Phase 20 · Citations UI, references manager, safe fetcher

**Iteration:** 1 · **Depends on:** 19 · **Branch:** `phase/20-references-ui` · **Plan mode:** recommended
**Checkpoints:** 🎨 Design 18 (start) · 🔒 at the end (M18 safe fetcher)

## Goal

Let the author:

- cite references in blog entries;
- manage references through a site-wide view over the per-entry `references` parts (DEC-15: per entry for now);
- import references by DOI, URL, BibTeX or CSL-JSON;
- choose the site's citation style.

Server-side imports go through the SSRF-safe fetcher.

## Read first

- 03 Design **18** (and Design 12's citation toolbar button).
- B1, B4, B5, B6; DEC-15; EX6 (metadata mapping only, for later reuse).
- Spec §7.3 (citation atom `![LOCATOR](cite:KEY)`, locator rules, groups), §7.4 (`references` part), §7.7 (`citation{key, locator}` node).
- 01 §5.2 (references: per-entry parts, site-wide manager view, edit scope, import route), §6.1 (`POST /references/import`), §1.2 (`excerpts` crate: in iteration 1 it holds only the safe fetcher).
- 04 M18, T9.1, T9.2, T14.2.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 18`.
- Ask before adding crates: an HTTP client that supports a custom resolver and connector (to pin the IP), BibTeX/BibLaTeX parsing (Hayagriva can parse BibLaTeX; prefer it).

## Tasks

1. **Safe fetcher** (M18), in `crates/excerpts`. In iteration 1 that crate holds **only** the fetcher and DOI/URL import; excerpt fetching is phase 41.
   - http(s) only;
   - resolve once and connect to the pinned IP;
   - refuse private, loopback, link-local, CGNAT and cloud-metadata ranges, including IPv4-mapped IPv6, `0x7f000001` forms and IPv6 unique-local, **on every redirect** (at most 5);
   - no cookies; an HTTPS upgrade where possible (T14.2);
   - caps on size (body and decompressed), time (10 s) and redirects; gzip-bomb protection.
2. **`POST /api/v1/references/import`**:
   - a DOI goes to CSL-JSON (content negotiation with the DOI resolver);
   - a URL goes to citation meta tags (`citation_*`, Dublin Core, OpenGraph) mapped to CSL-JSON;
   - BibTeX/BibLaTeX and CSL-JSON are pasted, parsed locally, and validated;
   - the response is CSL-JSON for the author to review. Nothing is saved without confirmation.
3. **References manager** (Design 18):
   - a site-wide list built from every entry's `references` part via the SiteIndex: search, filter, use counts, and duplicates grouped (DOI, else URL, else title + year: 01 §5.2);
   - reference detail with its usage list, and a style preview in both APA and Chicago (render-core in the worker);
   - an add form with typed CSL fields;
   - import (DOI, URL, BibTeX, CSL-JSON, paste);
   - **editing a reference several entries use** asks "all entries" or "this entry only";
   - unused (W-REF-UNUSED) and duplicate warnings; in-use delete warning; empty state "No references yet".
4. **Insert citation** (Design 18 dialog, Design 12 toolbar):
   - search references across the site, with an optional locator;
   - inserting a reference from another entry **copies** the item into this entry's `references` part;
   - inserts the `citation{key, locator}` atom (spec §7.7); an in-editor citation chip; click the chip to edit.
5. **Site settings:** the citation style radio (APA / Chicago notes-bibliography) with a live preview, and a confirmation when switching (B4). Writes `citation-style` in `_source/_site/config.toml`. The rest of site settings (title, `lang`, domain) appear here if Design 18 or 8 includes them; otherwise they come in phase 23.
6. **Tests:**
   - the **SSRF suite**: DNS rebinding (a resolver returning public then private addresses), `http://0x7f000001/`, `[::ffff:127.0.0.1]`, `169.254.169.254`, a redirect to localhost, the editor's own port, oversized and gzip-bomb bodies, a slow body;
   - import mappings from fixture responses, stored offline (no network in tests);
   - manager behaviours in Playwright; the edit scope; style switching.

## Security actions

**M18** (safe fetcher) with its verification suite; T9.1, T9.2, T14.2.

## Acceptance criteria

- `cargo test -p excerpts -p api --locked` passes, including the full SSRF suite.
- `pnpm -r test` passes, and the end-to-end test for Design 18 flows passes in three engines.
- `design-reviewer` on Design 18: no major differences.
- A published fixture in each style renders citations correctly, with the reader pop-ups from phase 18.

## Documentation

- `docs/features/citations.md`: authoring, the manager, imports, the style setting. Set **available** if reading and authoring are complete.
- `docs/features/site-settings.md`: create it (status in progress) with the citation style.
- `docs/FEATURES.md` rows. CHANGELOG: "Added: references manager, citation insertion and DOI/URL/BibTeX/CSL-JSON import (B1, B4–B6)." Under Security: "Added: SSRF-safe fetcher for reference imports (04 M18)."

## Subagents

1. The safe fetcher and SSRF suite (backend, independent).
2. The import mapping.
3. The manager UI and the insert dialog.

## Wrap-up

PROGRESS.md `blocked` (🔒). Run `security-reviewer`. Open the PR. **Stop for 🔒 sign-off.**
