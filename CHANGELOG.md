# Changelog

All notable changes to Camilla are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Requirement and decision IDs (e.g. AN17, DEC-15) refer to `planning/REQUIREMENTS.md` and `planning/ARCHITECTURE_NOTES.md`. Built-in modules keep their own versions (e.g. `core.blog@1.0.0`); changes to them are listed here under the editor release that ships them.

## [Unreleased]

### Added

- Claude Code project setup: `CLAUDE.md`, rules, skills, agents, phase prompts, Figma handover folder and feature documentation index.
- Module host with per-call limits, capability-checked imports and one-way inheritance (requirements M2, M5, M6; SEC5).
- Annotation parsing, validation, numbering and canonical serialization in render-core (AN1–AN17, spec draft 3).
- Citations and bibliographies in APA and Chicago notes-bibliography, with merged adjacent APA citations (B4–B6, DEC-15).
- Render stored external excerpts; acquiring excerpts is planned for 0.2 (EX storage, DEC-15).
- Same-site transclusion with build-time fallback copies (TR1, TR2, TR4–TR6).
- Page assembly with standard slots, head metadata, noscript treatment and a content security policy (A5, AN20, requirement M7, 04 M7).
- `config.toml [slots]` hides, moves and orders the items modules contribute to slots (A5, DEC-20 D8).
- On a page whose module needs JavaScript, a slot item that needs JavaScript is hidden when the reader has JavaScript off (requirement M7).
- `camilla build <workspace> --out <dir>` builds a whole site from the command line with the modules installed in the data folder: pages, aux files, shared libraries, module files, `.site/build.json` and `.site/check-plan.json`. Two builds of the same sources give the same bytes (02 §2.2, §3.4, 01 §3.6).
- A build copies the pictures, video, sound and PDFs each entry uses into its page folder, gives pictures their width and height, and loads every picture after the first lazily (R6, R7, DEC-15).
- A build warns about pictures over 1 MiB and files over 50 MiB, and fails on a file of 100 MiB or more or a `site/` of 1 GB or more (`W-MEDIA-LARGE`, `W-MEDIA-VERY-LARGE`, `E-MEDIA-SIZE`, `E-SITE-SIZE`; 02 §2.6).
- A build warns about saved pictures that carry location, owner, author credit or camera details (`W-MEDIA-METADATA`; DEC-14 D10, DEC-19).
- `default-image` in `config.toml` is published once under `site/shared/media/`, with a content hash in its name, as the link-preview image of pages without their own (DEC-14 D9).
- `camilla open` starts the local editor service on `127.0.0.1` and opens it in your browser; `--no-browser` prints a one-time sign-in file instead. A second `camilla open` reuses the running service. `camilla serve` runs it without a browser, and Ctrl-C or `SIGTERM` stops it. The editor UI is a placeholder until a later version (E1, E5, DEC-2, DEC-29).
- `camilla doctor` checks the data folder, the running service, listening on `127.0.0.1` and process hardening, and warns when the data folder is on a network or shared file system (E1; phase 14 decision N).
- The editor service's interface for the coming editor: entries (list, create, open, save with a version check, give an older entry an ID, move, delete with a warning about entries that embed it), media uploads with size, SVG and photo-detail checks and stripping, site configuration, module install and removal, the live preview's data and a change feed of edits made inside or outside the editor (01 §6.1–§6.3; R6, R7, TR6, requirement M2, DEC-14 D10, DEC-19).
- Drafts have a folder of their own, `_source/_drafts/<id>/`, with their pictures and without an address, and nothing in it ever leaves your computer (R4, DEC-35).
- Links to your own entries by ID, `entry:<id>` and `entry:<id>#<heading or anchor>`. They follow the entry when it moves. While it isn't on your site, readers see the words without a link and the build warns (`W-LINK-MISSING`; R4, DEC-35, spec §7.9).
- The editor service offers an address made from a post's title, and says whether an address is free, in use, forwards to a post or is remembered by a draft (R4, DEC-35).
- The editor service can take a post back to the drafts, and it keeps deleted entries with their pictures for 30 days, so they can be restored as drafts (D13, DEC-35).
- Header fields `aliases`, the addresses an entry had, and `moved_post`. A wrong value is `E-HEADER-TYPE` (A7, DEC-35, spec §7.6).

- In-browser preview using the same render-core.wasm as the site build (E5, DEC-10, DEC-14 D1).
- Installing a module checks that its renderer can run in the browser preview (`E-MODULE-TRANSPILE`; 01 §2.2).
### Changed

- The command-line tool is now called `camilla`, not `site-editor`: the data folder is `…/camilla`, set with `CAMILLA_DATA_DIR`, and published pages name `camilla` in their generator tag (DEC-29).
- Internal: repository scaffolding, CI and security policy.
- Internal: data model and storage layer with path confinement (M8).
- Internal: render-core base (envelope, Markdown, site index) and the WIT host API v0.1.
- Internal: a determinism check of render-core's output on Linux, macOS and Windows (01 §3.6).
- Internal: render-core budgets for large entries (04 M9).
- Internal: a cap on the changes kept between snapshot loads, 256 deltas or 32 MiB, after which a change is refused with E-SNAPSHOT (DEC-22).
- Internal: every top-level module call runs on the host's call pool, and a full pool refuses at once; at install the refusal is `E-HOST-BUSY` (DEC-22, 04 M9).
- Internal: a render-core property test and fuzz target (04 T4.6).
- Moving an entry takes its pictures along, and entries that embed it no longer stop the move. A picture another entry shows is copied, and no file is written over (R6, DEC-35).
- The editor service creates every new entry as a draft without an address, and lists entries as drafts, posts and the home page (R4, DEC-35).
- An address written by hand that leads to no page on your site shows as words without a link, with a warning. A full web address keeps its link (DEC-35, spec §7.9).
- A draft with errors in the drafts' folder no longer stops a build (04 M12(a), DEC-35).
- Internal: `editor.inbound` also lists the entries that link to an entry, and says which are links and which are embeds; render-core exports `editor.suggest-address` and `editor.check-address` (TR6, R4, DEC-35).
- `camilla build --out` on a mount point now says to give a folder inside it (phase 14 decision N).
- Internal: xtask, the build script and the tests all read `CARGO_TARGET_DIR` the same way, from one shared rule in `xtask/src/target_dir.rs`, and the wasm path scan covers a target folder outside the workspace (phase 14 decision N).
- Internal: render-core exports `editor.inbound`, the entries that embed an entry (TR6, DEC-10).
- Internal: Markdown golden tests beyond the reference checker's subset (spec §5.7).
- Internal: the annotation oracle runs on a pinned Python 3.11 whose Unicode version must match render-core's tables (04 M15).
- An entry's source may be at most 1 MiB, down from 4 MiB; a larger entry is refused with `E-BUDGET`. At 4 MiB, one entry of dense Markdown could exhaust render-core's memory and stop the editor loading the site (04 M9, DEC-24).
- Saving an entry of dense Markdown at the 1 MiB cap no longer runs out of memory: the entry model is read without buffering, in the same JSON format. Model JSON with a block where an inline item belongs is now refused with `E-MODEL` (04 M9, DEC-24).
- An entry whose model would be over 16 MiB is refused when opened (`E-MODEL`), since it couldn't be saved (RT4, DEC-24).
- The publish view fails with `E-BUDGET` on a published entry over a budget, naming the file; a draft over the cap stays local (04 M12(a), DEC-24).
- Internal: the site index no longer reads the notes of an entry over the source cap, which could stop the site loading (04 M9, DEC-24).
- Many annotations overlapping very dense Markdown no longer exhaust memory when the entry is previewed or opened. An entry's rendered HTML may be at most 16 MiB, the cap on a page's `main`: past it, the preview and `content.annotated` fail with `E-BUDGET`, and opening the entry fails with `E-MODEL` once its model would be over 16 MiB (04 M9, DEC-24 follow-up).
- A body whose tables could hold more than 262,144 cells is refused with `E-BUDGET`, counted before it is parsed. Short table rows are padded to the header's columns, so a few padded tables of under 50 KiB could exhaust memory and stop the site loading (04 M9, DEC-24 follow-up).
- Internal: a note's body id is `ann-note-ID_body`, so it never equals the id of a note whose ID ends in `-body` (spec §3.2, DEC-23).
- Internal: render-core needs less memory to load an entry of dense Markdown near the 1 MiB cap, for example 79 MiB instead of 112 MiB for a body of quotes, so a site with such an entry has more room in the 256 MiB budget (04 M9, DEC-24 follow-up).
- Internal: the site index reads each entry's envelope once instead of twice, so loading a site is 2–13% faster (04 M9, DEC-24 follow-up).
- A query result's `url` is now relative to the page being rendered, and the root page's own URL is `./` instead of empty (DEC-21).
- A `config.toml [slots]` table that isn't `hide`, `move` and `order` of `<module-id>/<name>` items now makes the config invalid (A5).
- Transclusion copies drop the `id` and `name` attributes of raw HTML, which could repeat the embedding page's IDs, and the attributes and classes the page scripts act on, such as `data-tx-src` and `tx` (04 T4.5, T8.7).
- Internal: the site index parses an entry's notes once instead of twice, so an entry with many notes loads faster and in less memory: at the 1 MiB cap, in half the time and 22 MiB instead of 52 MiB (04 M9, DEC-24 follow-up).
- Internal: render-core collects a Markdown part's nodes in fixed-size chunks instead of one growing vector, so an entry of paragraphs near the 1 MiB cap needs 94 MiB instead of 110 MiB, and an entry's peak memory no longer depends on where that vector finds room (04 M9, DEC-24 follow-up).
- Internal: render-core keeps only the points where a part's text shifts against the stored file instead of an entry per line, so most entries near the 1 MiB cap need less memory (75 MiB instead of 98 MiB for a body of paragraphs), and a site of 1,024 ordinary entries and a dense one 157 MiB instead of 183 MiB (04 M9, DEC-24 follow-up).
- Internal: render-core parses an entry's title, subtitle and body once instead of twice, so a site loads about 11% faster, and up to a third faster with dense entries near the 1 MiB cap (04 M9, DEC-24 follow-up).
- Internal: a deterministic `.sitemod` writer and `cargo xtask test-modules --install <dir>`, which installs the test modules into a data folder (phase 13 H).
- Internal: the site fixtures in `tests/sites/` are built on Linux, macOS and Windows, and their site tree ids must match (01 §3.6).
- Internal: `engine::strip_metadata` rewrites one workspace image without its location, owner and camera details, losslessly, when called; the editor offers it from phase 14 (DEC-14 D10, DEC-19, 04 M12(b)).

- Internal: the `ui/` pnpm workspace, with pnpm run only in a container pinned by digest through `cargo xtask ui` (04 M21).
- Internal: `cargo xtask transpile` writes a component's browser glue, and `cargo xtask ui e2e` runs the preview's browser tests in Playwright's pinned image (01 §1.3, 04 M21).
### Security

- wasmtime 48.0.12 (from 48.0.11), the fix for RUSTSEC-2026-0691, -0692 and -0693. They concern GC roots across threads, a nested call's stack limit on async fibers, and Winch's table instructions. camilla enables none of those, but a RustSec advisory against wasmtime means a release within 7 days (04 M14). Precompiled modules are rebuilt once, as the version is part of their cache key.
- Page assembly refuses an `.xml` aux file a browser could run script from: a declaration of the XHTML, SVG or MathML namespace, a prefix bound to an empty namespace, an `xml-stylesheet` or other `xml…` instruction, a DOCTYPE, an encoding other than UTF-8 or malformed XML (`E-AUX-CONTENT`; 04 M7, T4.3).
- One HTML sanitizer with `module`, `excerpt` and `svg` profiles, each output its own fixed point, and budgets on input, output, depth, nodes and attributes (`E-BUDGET`). Later phases apply it to module output, uploaded SVG files and excerpts (04 M6, M9, EX4).
- A build copies only media from the entry's own folder and files of the entry's modules, of the media types listed in the docs, after its own re-check of render-core's copy plan. Linked files, paths outside the folder and other file types fail the build (04 M8).
- Uploaded SVG files pass the `svg` sanitizer profile before they're published, and again when the editor stores an upload (04 M6, T8.3).
- Draft entries, the media only drafts use and files no entry uses stay out of `site/` and the saved `_source/` (04 M12(a), D9).
- The finished list of files to publish is checked once more for files of the drafts' folder; if there were one, nothing would be published (`E-DRAFT-CARRY`; 04 M12(a), T6.9, DEC-35).
- Moving an entry never follows links and never writes over a file, also when names differ only in case (04 M8, DEC-35).
- The editor service accepts only your own browser session: every request must name `127.0.0.1:<port>` exactly, come from the editor's own pages, and carry the session cookie and a header token; changes also need the editor's exact origin and a JSON body. Other websites, other ports on your machine and other users of your computer are refused (04 M1, T1.1–T1.4, T13.1).
- The editor's pages forbid scripts from elsewhere and framing by other sites; the live preview runs in a sandbox under a per-session secret path (04 M3, M4).
- Logs and crash reports mask tokens, cookies, sign-in codes and secret paths, and never hold entry text; core dumps are off on Linux and macOS (04 M2).
- `camilla open` and `camilla serve` refuse to start when you ran them through `sudo` or "Run as administrator", and warn when the account has no ordinary way to run; `camilla doctor` reports both, and names items in the data folder that another user owns (04 M2, least privilege).
- The data folder and its `run` and `logs` folders are private to you and can't be links. On Windows camilla gives the data folder permissions for you alone after checking everything inside it, and each later start refuses an item directly inside it that is a link, belongs to another account or gives one access (04 M1, M2, T5.5).
- Uploads can't overwrite entries or the site's own files (04 M8).
