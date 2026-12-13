# Phase 13 · Assets, metadata scan, search index, full site build

**Iteration:** 1 · **Depends on:** 12, 04 (S12) · **Branch:** `phase/13-assets-build` · **Plan mode:** recommended
**Checkpoints:** none beyond PR review

## Goal

Complete the build:

- the asset pipeline (R6, R7 as confirmed by DEC-15);
- the location and camera metadata scan and lossless strip (D10);
- the search index (A3);
- `engine::build`, a full rebuild of the publish view into an exact `site/` tree with `.site/build.json` and `.site/check-plan.json`, tested by site fixtures and by determinism on three OSes.

## Read first

- R6, R7 (DEC-15: always width and height, lazy loading further down the page, a large-file warning); DEC-14 D5, D9, D10; DEC-15.
- 01 §3.1 (Search index row), §3.4 (asset pipeline; location and camera metadata), §3.6 items 3–4 (site fixtures, determinism), §5.1 (Asset entity), §8 (`engine::build` interface).
- 02 §2.2 (full rebuild), §2.3 (what the commit carries), §2.6 (pre-flight checks: file sizes and paths), §3.1 (repo tree), §3.4 (`build.json`).
- `planning/spikes/S12-metadata-strip.md`.
- 04 M8, M12(b), T6.5.

## Preconditions and checkpoints

- 🧪 S12 accepted 2026-12-13 (DEC-19): HEIC strips losslessly, so there is no warn-only fallback; the strip is field-level.

## Tasks

1. **Entry media** (R6):
   - references resolve relative to the entry's source directory; a missing file is an error;
   - render-core emits a **copy plan** into `site/<entry>/` for each published entry that uses the media; the host executes it within `SafePath` rules (M8);
   - output-name collisions are errors.
2. **Module assets:** `module:<path>` is looked up in the child, then its ancestors (M5), and goes to `site/shared/m/<id>/<version>/…`. Libraries, the runtime and KaTeX go to content-hashed `site/shared/…`.
3. **Image attributes** (R7, DEC-15):
   - **always** emit `width`/`height`, read from image headers (`imagesize`, pure Rust; dimensions travel in the snapshot for the browser);
   - `loading="lazy"` on every image **except the first image in `main`**;
   - videos need an author-supplied aspect ratio (a diagnostic if it's missing).
4. **Large files** (R7, DEC-15; 02 J3.4, §2.6): warn above 1 MB at upload (endpoint in phase 14) and at pre-flight; warn at 50 MB; refuse above 100 MB; `site/` must stay under 1 GB.
5. **Location and camera metadata** (D10; service-side, not render-core):
   - a scanner for EXIF GPS, XMP/IPTC location, owner names and camera or lens serials, using the S12 method (a custom scanner per container: no crate reads XMP or IPTC location);
   - a lossless strip that removes only those fields, at the same length (pixels, coded image data and orientation untouched; HEIC's Exif and XMP item payloads overwritten in place), applied to the source file in the workspace, and only on the author's choice (DEC-19, 01 §3.4);
   - author credit (`Artist`, `Copyright`, `dc:creator`, `dc:rights`, IPTC By-line) is a separate finding kind, kept unless the author ticks it; the EXIF MakerNote and any data after a JPEG's end marker are stripped (DEC-19);
   - new crates: an XML parser for XMP and an inflate crate for compressed PNG text chunks. Ask before adding them (04 M21);
   - findings go into the Asset entity (01 §5.1).

   The API and UI come in phases 14, 17 and 25.
6. **Uploaded SVG:** apply the `svg` profile at render (the upload-time pass is phase 14).
7. **Search index** (A3): `index.json` with `{id, url, title, subtitle, date, tags}` for a page whose module returns `page.search-index` (01 §3.1). It's a reserved name, and drafts are absent (D9).
8. **`crates/engine`:**
   - `engine::build(&Store, Profile::Publish) -> BuildOutput { tree, report, check_plan }` (01 §8, 02 §2.2): serialize the publish snapshot (drafts and draft-only media absent, DEC-15), load it into a fresh render-core instance, render **every** instance, assemble, write the host outputs (`index.json`, `fragments.json`), and execute the copy plan;
   - `site/` is always the exact output map, with no orphans;
   - any `E-` diagnostic fails the build;
   - write `.site/build.json` (deterministic, no timestamps: 02 §3.4) and `.site/check-plan.json` (01 §8);
   - also report the `_source/` file list the commit may carry (02 §2.3 first row).
9. **`site-editor build`** CLI subcommand: an offline build from a workspace directory. The binary crate `crates/site-editor` starts here; `serve` and `open` come in phase 14.
10. **Site fixtures** `tests/sites/<name>/_source/…` → expected `site/` byte for byte (01 §3.6 item 3), built with test modules until the built-ins land. Start with:
    - `basic` (two entries, media, a draft entry, a draft-only image);
    - `shared-libs`;
    - `contrib`.
11. **Determinism** (01 §3.6 item 4a–b): build each fixture twice in fresh instances and compare git tree ids (use git2 for tree ids, or a content hash that matches git's tree hashing); the CI matrix runs on three OSes. Empty `PENDING_FUNCTIONS` (every WIT function has a fixture).

## Security actions

- **M8:** the copy plan runs only within the entry directory and the module chain; symlinked media are refused.
- **M12(a, b):** a draft fixture is absent from the tree, `index.json` and the `_source/` list; a GPS image in each format (JPEG, PNG, WebP, HEIC) is detected and stripped losslessly: pixel hash and coded data equal, orientation kept, no residual field (DEC-19; start from `spikes/04-metadata/fixtures/`).
- T6.5.

## Acceptance criteria

- `cargo test -p engine --locked` passes, including the site fixtures (byte-for-byte) and the M12 fixtures.
- The determinism job passes on three OSes (or names the pending CI job). The host-fixture meta-test passes with `PENDING_FUNCTIONS` empty.
- `cargo run -p site-editor -- build tests/sites/basic --out target/site-basic` succeeds, and a second run gives an identical tree id.
- Metadata strip tests for each format pass, per S12's results.

## Documentation

- `docs/FEATURES.md`: "Pictures and media" → `in progress`; "Blog feed list" stays planned (the index alone isn't the feature).
- `docs/features/media.md`: create it (status in progress). Cover where media live (next to the entry), what's published, width and height, lazy loading, size warnings and limits, and location and camera data detection and stripping (R6, R7, D10, DEC-15).
- CHANGELOG: "Added: full site build with image sizing, lazy loading, large-file warnings and location/camera metadata stripping (R6, R7, DEC-15, DEC-14 D10)."

## Subagents

1. The metadata scanner and stripper (S12) in its own module.
2. The site fixtures and the determinism CI.
3. You build the asset pipeline and `engine::build`.

## Wrap-up

PROGRESS.md `in review`. Open the PR. Run `security-reviewer` (engine path). Stop.
