# Phase 12 · render-core: page assembly, slots, head, noscript, CSP

**Iteration:** 1 · **Depends on:** 09, 10, 11 · **Branch:** `phase/12-rc-assembly` · **Plan mode:** recommended
**Checkpoints:** 🔒 at the end

## Goal

Assemble complete pages (01 §3.2 steps 1–8):

- sanitize module output;
- fill the slots from manifest contributions;
- write the head metadata;
- apply the noscript treatment from the manifest;
- use page-relative URLs and resolve libraries;
- add the meta CSP;
- assert the policy;
- emit each page's check-plan entry.

## Read first

- 01 §2.1 (`[[contributions]]`, `[slots]`, `[checks]`, libraries), §3.2 (page assembly steps 1–8, waivers on combined pages), §3.5 (`build` exports), §8 (check plan interface).
- A5 (slots: rules and scope), M7, AN20, P5; spec §3.9 (noscript markup and head metadata).
- 02 §3.4 (`build.json`, generator meta PROPOSAL), §4.3 (criterion ids), §4.4 (plan contents).
- 04 M7 (meta CSP string), T8.2, M16 (KaTeX inclusion).
- 05 B9, B10, B13, B24, B25.

## Preconditions and checkpoints

- The `test-modules` set from phase 07 is extended here with contribution fixtures.

## Tasks

1. **Step 1:** sanitize the module's `page.main` with the `module` profile. Inner slots are `<site-slot name="…">` placeholders that the module declares in `slots.provides`.
2. **Step 2, slots** (A5):
   - the standard slots `head-links`, `header`, `after-entry` and `footer`, plus module inner slots;
   - expand each contributing instance's manifest `[[contributions]]`, filtered by `target`;
   - order: the author's override in `config.toml [slots]` (hide, move between slots, reorder), then the declared `order`, then the module id;
   - v1 items are structured only (`head-link`, `link`), rendered by render-core templates, with no raw HTML;
   - a `requires-js` contribution on a page whose module doesn't require JS is **dropped with a warning** (A5, M7).
3. **Step 3, head** (AN20, spec §3.9): title, description, Open Graph (title, description, image, image alt), canonical URL (configured origin + path), `lang`, alternate links from `head-links`, and the generator meta `site-editor <major.minor>` (02 §3.4 PROPOSAL; keep it, since it's in the design).
4. **Step 4, noscript** (requirement M7; spec §3.9): **driven by the manifest's `requires-js`**, not by scanning output (05 B10). Add `data-requires-js` on the root of the module's page part, the head `<noscript><style>` and the body notice, exactly as the spec's markup.
5. **Step 5, URLs and libraries:**
   - every internal URL is page-relative; only the canonical and OG URLs use the origin (05 B9);
   - library names resolve to content-hashed `shared/lib/<module>/…` files, deduplicated across the inheritance chain;
   - runtime scripts (`shared/rt/…`) and pinned KaTeX (`shared/katex/<ver>/…`) are included only when a page uses them.
6. **Meta CSP** (04 M7): add the policy string from `page-runtime.md` to every page. Compute the `style-src-elem` hashes for any inline style render-core emits (the noscript style).
7. **Step 7, policy:** `assert_policy` over the whole body gives E-POLICY on any difference. Duplicate DOM IDs are rejected.
8. **Step 8, check plan:** per page, the effective checks by id (02 §4.3), page-wide waivers `{check, module, reason}`, scoped exemptions `{check, selector, module, reason}` (only in the plan, 05 B13), and `requires-js`. Contributions can't waive page-wide; they may carry element-scoped exemptions inside their own slot (01 §3.2 PROPOSAL).
9. **`build` exports** (01 §3.5): `publish-view`, `assemble-page` and `site-outputs`. Remove them from `PENDING_FUNCTIONS`.
10. **Fixtures:**
    - a test module `t.contrib` contributing to `header` and `head-links`;
    - a JS-requiring contribution aimed at a non-JS page (dropped, with a warning);
    - an author override that hides and moves an item;
    - a module with a waiver and a scoped exemption;
    - a page with math (KaTeX included) and one without (not included).

## Security actions

- **M7 (part):** meta CSP on every page; page-relative URLs (adopted).
- **M6:** step 1 and step 7 (module-profile sanitizing, final assertion).
- A5 containment: contributions stay in their slot and go through the same clean-up.

## Acceptance criteria

- `cargo test -p render-core --locked` passes, including the new assembly golden tests (`crates/render-core/tests/golden/assembly/`), whose HTML output is reviewed in the PR diff.
- A test proves `assert_policy` catches an injected `onclick` in a template (a test-only template mutation).
- A test proves the CSP meta is present and identical on every page, and that the style hashes match.
- Conformance still passes in full. `cargo xtask check-imports` = 0.

## Documentation

- `docs/FEATURES.md`: "Slots and contributions" → `in progress`; "Pages without JavaScript" → `in progress`.
- `docs/features/noscript.md`: create it (status in progress). Cover what readers see with JS off, per module type (M7, AN20, D7).
- `docs/features/slots.md`: create it (status in progress). Cover the standard slots, ordering, and the override keys in `config.toml`.
- CHANGELOG: "Added: page assembly with standard slots, head metadata, noscript treatment and a content security policy (A5, AN20, requirement M7, 04 M7)."

## Subagents

Use two subagents: slots and contributions (step 2, plus the fixtures), and head plus noscript plus CSP (steps 3, 4, 6). You build steps 1, 5, 7 and 8 and the exports.

## Wrap-up

PROGRESS.md `blocked` (🔒). Run `security-reviewer`. Open the PR. **Stop for 🔒 sign-off.**
