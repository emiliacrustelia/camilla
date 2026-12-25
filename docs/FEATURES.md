# Features

One row per feature. Status moves from **planned** to **in progress** (partly built; doc may be incomplete) to **available** (built, tested, documented). Version is the target release until the feature is available, then the release that shipped it (or "Unreleased" until a release is cut). Each phase prompt in `planning/prompts/` says which rows it updates.

## Iteration 1 (target 0.1)

| Feature | Status | Version | Docs | Requirement IDs |
|---|---|---|---|---|
| Local editor service: install, open, session security | in progress | 0.1 (target) | [editor-service](features/editor-service.md) | E1, E5, E6, DEC-2, research A, 04 M1–M4 |
| Entries, paths, headers and drafts | in progress | 0.1 (target) | [entries-and-drafts](features/entries-and-drafts.md) | R4, R6, A6, A7, M3, D13, DEC-14 D9, DEC-15, DEC-35 |
| Live preview in the browser | in progress | 0.1 (target) | [live-preview](features/live-preview.md) | E5, DEC-1, DEC-10, DEC-14 D1, D6, DEC-25, 04 M3, M4, M9 |
| Module system: install, inheritance, capabilities, limits | in progress | 0.1 (target) | [modules](features/modules.md) | S2, M1–M7, SEC5, DEC-4, DEC-9, DEC-14 D8 |
| Writing your own module (SDK and CLI) | planned | 0.1 (target) | — | M4, M5, M6, DEC-4 |
| Default single-page site (hero, layout, footer) | planned | 0.1 (target) | — | S1, D1–D3, W1, M7, DEC-14 D7 |
| Blog editor (Markdown, LaTeX, pictures, code) | planned | 0.1 (target) | — | B1, B2, DEC-6, DEC-7, DEC-8 |
| Annotations and margin notes | in progress | 0.1 (target) | [annotations](features/annotations.md) | AN1–AN20, B1, B3 |
| Math (KaTeX) | planned | 0.1 (target) | — | B2, AN8, DEC-7 |
| Citations and references (APA, Chicago) | in progress | 0.1 (target) | [citations](features/citations.md) | B1, B4, B5, B6, DEC-15 |
| Same-site transclusion and anchors | in progress | 0.1 (target) | [transclusion](features/transclusion.md) | M1c, TR1–TR6 |
| Pictures and media (sizes, lazy loading, large-file and location warnings) | in progress | 0.1 (target) | [media](features/media.md) | R6, R7, DEC-14 D9, D10, DEC-15, DEC-19 |
| Pages without JavaScript | in progress | 0.1 (target) | [noscript](features/noscript.md) | M7, AN20, DEC-14 D7 |
| Blog feed list with search and filters | planned | 0.1 (target) | — | A1, A2, A3 |
| RSS/Atom feed module | planned | 0.1 (target) | — | A4, A5 |
| Slots and contributions | in progress | 0.1 (target) | [slots](features/slots.md) | A5, DEC-20 D8 |
| GitHub setup and permissions | planned | 0.1 (target) | — | R1, R2, R5, DEC-2, DEC-3, DEC-11, DEC-14 D14, D15 |
| Save and publish (pre-flight, PR, auto-merge, deploy, Discard, recovery) | planned | 0.1 (target) | — | P2, P3, R3, DEC-11, DEC-13, DEC-14 D9, D11–D13, DEC-15 |
| Responsive checks (local and CI) | planned | 0.1 (target) | — | P3–P8, DEC-12, DEC-14 D16 |
| Site settings and custom domain | planned | 0.1 (target) | — | G2, B4, DEC-11 |
| Installers and update check | planned | 0.1 (target) | — | E6, DEC-14 (security-release check) |

## Iteration 2 (target 0.2)

| Feature | Status | Version | Docs | Requirement IDs |
|---|---|---|---|---|
| Multi-part blog and minibook (composite modules) | planned | 0.2 (target) | — | M3, A6, A7, DEC-14 D4 |
| External excerpts | in progress | 0.2 (target) | [excerpts](features/excerpts.md) | EX1–EX4, EX6, DEC-15 |
| Browser capture extension | planned | 0.2 (target) | — | EX5, EX6 |
| Incremental builds (only if measured as slow) | planned | 0.2 (target) | — | DEC-14 D5 |
| Site-wide references library | planned | 0.2 (target) | — | B1, B4, DEC-15 |

## Later (not scheduled)

| Feature | Status | Version | Docs | Requirement IDs |
|---|---|---|---|---|
| Hosted editor and author hierarchy | planned | later | — | E2, E3, E4, SEC4 |
| Third-party modules (malicious-module defences) | planned | later | — | SEC1, SEC2, SEC3 |
| Opera and Edge support for published sites | planned | later | — | P8 |
| Author notifications for missing fragments | planned | later | — | TR2 |

## Feature doc slugs

| Feature | Doc |
|---|---|
| Local editor service | `features/editor-service.md` |
| Entries, paths, headers and drafts | `features/entries-and-drafts.md` |
| Live preview | `features/live-preview.md` |
| Module system | `features/modules.md` |
| Writing your own module | `features/module-authoring.md` |
| Default single-page site | `features/default-spa.md` |
| Blog editor | `features/blog-editor.md` |
| Annotations and margin notes | `features/annotations.md` |
| Math | `features/math.md` |
| Citations and references | `features/citations.md` |
| Same-site transclusion | `features/transclusion.md` |
| Pictures and media | `features/media.md` |
| Pages without JavaScript | `features/noscript.md` |
| Blog feed list | `features/feed-list.md` |
| RSS/Atom feed module | `features/rss-feed.md` |
| Slots and contributions | `features/slots.md` |
| GitHub setup and permissions | `features/github-setup.md` |
| Save and publish | `features/save-and-publish.md` |
| Responsive checks | `features/responsive-checks.md` |
| Site settings and custom domain | `features/site-settings.md` |
| Installers and update check | `features/installers.md` |
| Composite modules | `features/composites.md` |
| External excerpts | `features/excerpts.md` |
| Browser capture extension | `features/capture-extension.md` |
| Incremental builds | `features/incremental-builds.md` |
| Site-wide references library | `features/references-library.md` |
