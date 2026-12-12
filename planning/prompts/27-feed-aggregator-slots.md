# Phase 27 · Aggregator, RSS/Atom module and slots UI

**Iteration:** 1 · **Depends on:** 26, 18 · **Branch:** `phase/27-feed-slots` · **Plan mode:** recommended
**Checkpoints:** 🎨 Designs 20, 22 (start)

## Goal

Ship three pieces:

- `core.aggregator`: the blog feed list with in-browser search and filters, and "No entries found." (A1–A3);
- `core.feed`: the installable RSS/Atom module, which adds its feed link and discovery tags to blog pages automatically through slots (A4, A5);
- the slot manager, where the author hides, moves and reorders contributions (A5).

## Read first

- 03 Designs **20** and **22**.
- A1–A5, A6 (stable IDs and tags, for filtering); requirement M7; DEC-14 D9.
- 01 §2.1 (`core.feed` contributions example), §2.6 (aux files), §2.7 (`core.aggregator`, `core.feed` rows), §3.1 (Search index row), §3.2 step 2 (slots and ordering), §4.1 (`query`, `page.search-index`).
- 04 M7 (`list-search.js`), T8.1, T4.7, M12.
- `.claude/rules/page-runtime.md`.

## Preconditions and checkpoints

- 🎨 Run `/figma-checkpoint 20 22`. Design 22 is "I1 minimal": build only the frames it provides.

## Tasks

1. **`modules/core.aggregator`** (built-in; `requires-js = false`):
   - a query-based list in time order (`site.find` with module and tag filters) showing title, subtitle, date and tags; the **full list is in the HTML**, so it works without JS (Design 20 no-JS frame);
   - `page.search-index` → host-written `index.json` (A3);
   - drafts never appear (D9);
   - pagination or scrolling, whichever Design 20 shows.
2. **`list-search.js`** (`ui/page-runtime`):
   - search and filter (tag, year) against `index.json` in the browser;
   - live result count in a live region;
   - the exact empty-result text **"No entries found."** (A3);
   - **text-only DOM writes** (M7);
   - a hostile-`index.json` test.
3. **`modules/core.feed`** (built-in; no page):
   - an Atom feed `feed.xml` (and RSS 2.0, if the design or the user wants both; Atom alone satisfies A4, so ask if unsure) as an aux file of its instance (01 §2.6);
   - entries from the publish view only;
   - its manifest contributions exactly as 01 §2.1: a `head-links` alternate link and a `header` link with an icon and the **text label** "Subscribe", targeting `core.blog` and `core.aggregator`, with `requires-js = false` (A5);
   - the install flow offers to create the singleton instance (02 J4.2).
4. **Slot manager** (Design 22; A5):
   - a list of slots (`head-links` shown as invisible, `header`, `after-entry`, `footer`, plus module inner slots);
   - contributions per slot, with their source module;
   - **hide**, **move between slots** and **reorder** (keyboard and drag), written to `config.toml [slots]`;
   - states: hidden, moved, conflict, and **dropped** (needs JavaScript on a page that works without it, with a warning).
5. **Published header** (Designs 2 and 22): the feed link renders in the `header` slot of blog and aggregator pages, with a text label (not icon-only).
6. **Fixtures:** `tests/sites/feeds/` (blog entries, one draft, an aggregator page, a feed instance). Expect `feed.xml` and `index.json` without the draft (**M12 / T4.7**), discovery `<link rel="alternate">` in the heads, and the header link in place. An author override moves the link to the footer.
7. **Probes:** none are new. The harness covers the new pages (criteria 1–12).

## Security actions

**M7** (`list-search.js` text-only; hostile index test), **M12** (no drafts in the feed or index), A5 containment.

## Acceptance criteria

- `cargo test -p engine --locked` passes, with the feed fixtures byte-for-byte; the Atom XML is well formed (parsed in the test).
- `pnpm --filter page-runtime test` passes, including the search/filter, "No entries found." and hostile-index tests in three engines, and the no-JS list.
- `design-reviewer` on Design 20 (V7) and Design 22 (published V7, editor laptop): no major differences.

## Documentation

- `docs/features/feed-list.md` → **available**: listing, search, filters, the no-JS fallback.
- `docs/features/rss-feed.md` → **available**: installing, the feed URL, auto-discovery, where the link appears.
- `docs/features/slots.md` → **available**: the standard slots, the manager, overrides, dropped contributions.
- `docs/FEATURES.md` rows. CHANGELOG: "Added: blog feed list with search and filters, RSS/Atom feed module with automatic feed links, and slot manager (A1–A5)."

## Subagents

1. The aggregator and `list-search.js`.
2. The feed module.
3. The slot manager UI.

## Wrap-up

PROGRESS.md `in review`. Run `security-reviewer` (page-runtime path). Open the PR. Stop.
