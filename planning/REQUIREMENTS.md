# Personal Website Framework: Requirements Register

Status: **Registered. Design not started.** Design work begins only when the user asks ("what do you think?").
Source: the user's initial brief, 2026-12-08. IDs are for tracing in later design documents.

---

## 1. Goals and constraints

| ID | Requirement |
|----|-------------|
| G1 | A personal website that does more than a plain static GitHub Pages site. |
| G2 | The user owns a registered domain. The site is ultimately hosted on **GitHub Pages** to keep costs down. |
| G3 | **No Jekyll.** |
| G4 | A framework that can handle complex, multimedia, interactive web pages. |
| G5 | The framework is written in **Rust**, so a human engineer can review it more easily. |
| G6 | Look and feel is designed in **Figma**. The design phase produces no visual design. |

## 2. Publishing pipeline

| ID | Requirement |
|----|-------------|
| P1 | The site can be edited both **locally** and **online**. |
| P2 | When editing is done, the user presses a **"Save"** button, and the site is deployed to GitHub Pages as static HTML. *Amended 2026-12-24 (DEC-34): the interface calls this **Publish** and has no Save button, because writing is saved on its own.* |
| P3 | Exact save flow: **(1)** the generated HTML is committed to GitHub on a **branch**; **(2)** **GitHub Actions** check that the site meets certain **responsive requirements**; **(3)** once those checks pass, the branch is **merged into `main`** (the default branch), which GitHub Pages deploys from. |
| P4 | **"Responsive requirements"** (checked in P3 step 2) broadly means: **(a)** the page **scales properly across different screen sizes**, and **(b)** its **repaint behavior is "not awkward"** for a human user. |
| P5 | What counts as responsive **can differ by module type**. Each module **declares which checks apply to its pages** (in its module manifest, alongside M7): **(a)** the **site-wide baseline runs by default**, so an unconfigured module is still fully checked; **(b)** modules **add checks of their own**; **(c)** modules may **switch off or loosen specific baseline checks only with a stated reason**, which appears in the check report; **(d)** **narrow exceptions are preferred**: marking a specific element as exempt (e.g. an intended sideways-scroll container) instead of turning a check off page-wide; **(e)** a few checks are **non-waivable**: **blank screen** and **broken resources**. *(Confirmed by the user, 2026-12-11.)* |
| P6 | **Test screen sizes:** all seven viewports (CSS px @ device pixel ratio): **laptop 1920×1080@1**, **tablet portrait 768×1024@2**, **tablet landscape 1280×800@2**, **small phone 360×640@3**, **common phone 390×844@3**, **large phone 430×932@3**, **phone 414×896@3**. *(Confirmed by the user, 2026-12-11; sizes from StatCounter, see research/failed-saves-and-viewports.md.)* |
| P7 | **What "awkward" means.** The user's starting set (layout shift; visible repaint or blank screen; unintended overlap) plus Claude's additions, **confirmed by the user 2026-12-11**. The full list is in ARCHITECTURE_NOTES DEC-12. Sideways scrolling is **waivable** per P5, since some content types use it to navigate. |
| P8 | **Published-site browser support.** First iteration: **Firefox, Chrome and Safari**, each pegged to its **latest stable version**. Once the latest stable version is supported for **all planned browsers** (including Opera and Edge), support extends to the **latest two versions** where it isn't already covered. Later iterations: **Opera** and **Microsoft Edge** (both Chromium-based). Responsive checks (P3) should run in each supported browser's engine. *(User, 2026-12-11.)* |

### 2.1 Setup and repository

| ID | Requirement |
|----|-------------|
| R1 | The editor authenticates to GitHub with **OAuth** (preferred), **during setup**. |
| R2 | During setup, the user can **confirm the GitHub connection works**, then either **choose an existing repo** or **create a new one** to hold the site. |
| R3 | The repo is set up so the **source content (before HTML generation) is committed and versioned together with the generated HTML pages**. The commit in P3 step 1 therefore carries both source and output. **Amended 2026-12-11 (DEC-14 D9):** entries marked `draft` are never committed; R3 applies to published content only. Media used only by draft entries stay local; marking a live entry as draft takes it offline at the next save (DEC-15). **Amended 2026-12-25 (DEC-35):** *Unpublish* takes a live entry offline as a publish of its own, which sends no other changes. |
| R4 | **Repo layout.** Source content lives under **`_source/`**, organized by a path the author sets in the editor: content placed at `path/to/some/entry` is stored under `_source/path/to/some/entry`. Generated pages go into **`site/`**, which is what GitHub Pages serves. *(User, 2026-12-09.)* *Entry files carry a `.md` suffix: `_source/path/to/entry.md` (DEC-15).* **Amended 2026-12-25 (DEC-35):** a **draft has no path**. It is kept in `_source/_drafts/<id>/entry.md` on the author's computer and is never committed. The author sets the path when the entry is first published. |
| R5 | **The editor sets up the repo's automation.** It **writes the check and deploy workflow files** into the repo and **turns on auto-merge and the "checks must pass" rule**. The permissions this needs (e.g. writing workflow files, repo administration) are **requested during repo/credential setup**. If they later need to change (new features, changes to GitHub's permission model), the editor **directs the user through the update, or provides a script**. *(User, 2026-12-11.)* |
| R6 | **Media and output layout.** Pictures and other media live **alongside entries at the same path** in `_source/`. Each entry generates **`site/path/to/entry/index.html`**, with its images and video placed in that same output folder (`site/path/to/entry/`). **Shared JavaScript modules and similar shared assets live in `shared/`** (in the generated site: `site/shared/`). Entries are single files (not folders), so an entry's media sit in the **same source directory as the entry file**, and the build **copies each entry's referenced media into its output folder**. *(Confirmed by the user, 2026-12-11.)* **Amended 2026-12-25 (DEC-35):** a draft's media sit in its own folder, `_source/_drafts/<id>/`. An entry's media move with it when it gets a path or changes it. |
| R7 | **No generated image sizes for now.** Images are published as provided, and **CSS and the browser scale them** to each screen. Whether resizing/compressing gives **concrete performance gains** is revisited **once the core features are in place**. *(User, 2026-12-11.)* *Confirmed by the user (DEC-15):* always emit image **width/height (or aspect-ratio)** so the browser reserves space (prevents layout shift; ties to DEC-12 check 8); use the native **`loading="lazy"`** attribute for images further down the page; have the editor **warn about very large image files** when they are added. **Amended 2026-12-11 (DEC-14 D10):** the editor warns about photo location/camera metadata and offers to strip it before publishing. |

## 3. Editing system

| ID | Requirement |
|----|-------------|
| E1 | The editor has (at least) two touchpoints, and the user reaches **both through a browser**: **local mode** (the user runs the editor on their own machine) and **hosted application** (the editor runs remotely). |
| E2 | The hosted editor adds **hierarchical organization of authors and blogs**. This is **deferred to a later iteration**. |
| E3 | *(Future)* The local editor can open and edit content that a hosted editor manages. |
| E4 | *(Future, deferred)* The hosted editor ideally runs in an **AWS Lambda-like serverless environment**, with an **S3-like object store** standing in for the local file system (including where modules are installed, M2). *Design note (Claude's inference, not yet confirmed):* the local-mode engine shouldn't make assumptions that would stop storage from being swapped later. |
| E5 | **Live preview never waits on the editor server.** The server must be running to open the editor and to save/publish, but once the editor has loaded, **every preview renders locally in the browser** with no server round trips. *(Clarified by the user, 2026-12-09: option A.)* Full offline editing (editor cached as an offline app, edits stored in the browser and synced later) is **not required**; the design shouldn't rule it out. |
| E6 | **The local editor targets desktop machines** (macOS, Windows, desktop Linux) with an OS keychain and a local browser. **Headless machines are out of scope for now**: remote or always-on use belongs to the hosted editor (E2, E4). A later stopgap could be an advanced mode (SSH port forwarding, fixed port, passphrase-encrypted token file) without changing the core design. *(User, 2026-12-11.)* |

## 4. Site and module system

| ID | Requirement |
|----|-------------|
| S1 | The core website is a **barebones single-page application (SPA)** that shows personal work and a portfolio of projects. |
| S2 | **Modules** extend the core site. A module represents **a type of content**. |
| M1 | Every module has: **(a)** a **web-based editor**; **(b)** a list of **graphics libraries** (bundled TypeScript modules plus attached CSS); **(c)** a list of **fields and values**, where some values can be **HTML from a given page**, meaning a **transcluded fragment of another page** (see Q8), and some can be **references to other media**; **(d)** a **rendering system** that turns the fields and values the editor fills in into HTML for the website. |
| M2 | Modules are **installed on the file system local to the engine that hosts the editor**. |
| M3 | A module is a **type of content**. A module creates **instances**, and **each instance generates at most one page** (an instance may generate no page). One instance can still pull in other content. Examples: a **multi-part blog** instance stitches several blog entries together into its page, and a **minibook** instance arranges entries of a module in book form. *(Clarified by the user, 2026-12-08; resolves Q1.)* *Composite modules (multi-part blog, minibook) are deferred to iteration 2 (DEC-14 D4).* |
| M4 | Users can **create their own modules** as long as they define all the elements of a module (M1). A module is written in a mix of **Rust + HTML/TS/CSS/images**. |
| M5 | Modules support **inheritance**: a child module can use its parent's resources directly. **Single inheritance only** (to avoid the diamond problem). |
| M6 | **Inheritance is one-way.** A child module may call its parent's behaviour and use its resources, but a **parent never calls a child's overridden behaviour** (no template-method or virtual-dispatch callbacks from parent to child). *(Confirmed by the user, 2026-12-09.)* |
| M7 | **Each module declares whether it requires JavaScript.** Pages from a module that declares it get the noscript treatment (notice shown; content kept in the HTML but hidden when scripts are off; see AN20). Modules that don't declare it must render usable pages without JavaScript. *(User, 2026-12-11: "we can try that".)* *The default portfolio module does not require JavaScript (DEC-14 D7).* |
| W1 | To build a site, the user **starts by filling in the default SPA**, then adds modules, which lets them create the pages those modules produce. |

### 4.1 Transclusion (M1c)

| ID | Requirement |
|----|-------------|
| TR1 | A transcluded fragment **updates, eventually, when its source page changes**. It is not captured once and frozen. The preferred approach is to **refresh it when it is read, with caching**. Optimization is discussed later in development. |
| TR2 | If the source fragment **disappears**, a **message appears in its place pointing to the missing content**. The message is shown **both to readers on the published page and to the author in the editor**. **Notifying the author** (beyond the editor message) is **deferred** until suitable backend infrastructure exists. |
| TR3 | **"On read" means in the reader's browser.** The refresh in TR1 happens **client-side**, through a mechanism **built into the generated page**. |
| TR4 | **Same-site only.** A transcluded fragment's source page must be **on this site**. Fragments from other websites are not supported. |
| TR5 | **Build-time fallback copy.** The site build **embeds a copy of each transcluded fragment** in the page's HTML. It is **shown from the first paint**, and the live version (TR3) **replaces it only if it differs**. On a **network failure** the copy stays; if the source fragment has been **deleted**, the TR2 missing-content message is shown instead. The copy is what the **responsive checks** test, and what **readers without JavaScript** (modules that don't require it, M7), **crawlers and link previews** see. *(Confirmed by the user, 2026-12-11.)* |
| TR6 | **Own-site fragments are addressed by anchors the author places** in the source page. *(Confirmed by the user, 2026-12-11.)* *Design notes (Claude):* an anchor can mark a range (possibly reusing the annotation spec's zero-width start/end marker form) or a whole block; anchor IDs are unique within a page; since the editor knows every reference (site data, A2), it warns before an anchor that other pages use is renamed or deleted. |

### 4.2 External excerpts (separate feature from 4.1, 2026-12-11; **deferred to iteration 2**, DEC-15)

| ID | Requirement |
|----|-------------|
| EX1 | An author can **extract part of a page on another website** (quotes or paragraphs, possibly with images, math and other media) **into a blog page**, where it is **displayed**, and the **source website is added as a reference** (B1). |
| EX4 | *(Confirmed by the user, 2026-12-11.)* External HTML is **untrusted and sanitized** before it is stored or displayed. Text excerpts are copied with **automatic attribution**; **copying media** (images, video) is an **explicit per-item choice** (copyright; hotlinking breaks and exposes readers). |
| EX5 | **Browser capture extension (separate feature).** A browser extension for **Chrome** and an add-on for **Firefox** captures excerpts **in the author's own browser**, the way Hypothesis's client does, so pages built by scripts and paywalled pages the author can read can be excerpted. It sends the capture to the editor. *(User, 2026-12-11.)* *Claude notes:* the Chrome build should also cover **Edge and Opera** (both Chromium); **Safari** supports the same extension API, but distribution needs an Xcode-packaged app and an Apple developer account, so it's a later option. The editor's localhost ingress rules (research/localhost-security.md) must admit the extension through a pairing step. |
| EX6 | **What a capture stores:** the same selector and metadata data Hypothesis captures, following the **W3C Web Annotation model**: the **source URL**; **selectors**, i.e. a **text quote** (exact text + prefix + suffix), a **text position** (start/end offsets) and a **structural range** (start/end element paths + offsets); and **document metadata** (title, canonical link, and identifiers such as DOI or citation meta tags where present). *Claude note:* Hypothesis stores the quote text but **not a copy of the page content**, so for EX1/EX3 a capture also stores the **sanitized HTML copy** of the passage, with media per EX4. *(Confirmed by the user, 2026-12-11.)* |
| EX2 | *(Confirmed by the user, 2026-12-11.)* External pages can't carry our anchors, so point at the passage by **its exact text plus surrounding context** (W3C Web Annotation text-quote style), with an element ID as backup. The editor records this when the author selects the passage. The reference link uses a browser "link to text" URL (`#:~:text=`) and optionally an archived copy (e.g. Wayback Machine). This **server fetch plus a manual-paste fallback** (for pages built by scripts or behind logins/paywalls) is the starting point; the capture extension (EX5) is added as its own feature. |
| EX3 | **Recency: capture, then re-check on save.** When the author adds an excerpt, the editor fetches the passage and **stores a copy next to the entry** (displayed with an "as of <date>" label). On **every save, or on demand via a "check sources" action**, the editor re-fetches the sources and, if a passage **changed or disappeared**, **tells the author**, who decides whether to update the copy. Readers always see the stored copy. Live refresh in the reader's browser is ruled out (no server on GitHub Pages; CORS). *(Confirmed by the user, 2026-12-11.)* |

**External excerpts are their own feature** *(user, 2026-12-11)*: same-site transclusion (TR1–TR4, live refresh in the reader's browser) stays as it is, and external excerpts (EX1–EX4, captured and re-checked on save) sit alongside it. Live refresh in the reader's browser (TR3) generally can't reach other websites, because they don't permit cross-site requests (CORS).

## 5. Built-in modules

### 5.1 Default module (the main SPA)

| ID | Requirement |
|----|-------------|
| D1 | A plain SPA editor with: a **hero** at the top, a **layout-based content editor** down the middle, and a **"how to reach me"** footer. |
| D2 | Graphics libraries for: the **hero**, the **interactive layout**, and the **interactive footer**. |
| D3 | The editor shows each element **WYSIWYG**. |

### 5.2 Blog module

| ID | Requirement |
|----|-------------|
| B1 | A blog entry has: **title**, **subtitle (optional)**, **body**, **margin notes**, and **references**. *(Margin notes are produced by annotations; see AN7.)* |
| B2 | The editor (layout designed in Figma) lets the user edit these elements in **Markdown with LaTeX**, plus a **special syntax for annotations**. |
| B3 | The renderer (output designed in Figma) produces HTML where readers can **read the post**, **view all the annotations**, and **open the references**. |
| B4 | **Reference style:** references are rendered in either **APA** or **Chicago notes-bibliography**, chosen **once for the whole site**. *(User, 2026-12-11.)* *Design note (Claude):* store references as **structured data** (e.g. CSL-JSON) and render them with **CSL styles**, so switching style never means re-entering references, and external-excerpt metadata (EX6) can fill references automatically. A Rust CSL renderer (e.g. Hayagriva, the bibliography library used by Typst) would fit `render-core`. |
| B5 | **Chicago citations are endnotes numbered b1, b2, b3, …, separate from annotations** *(user, 2026-12-11; changed from letters to the b-prefix the same day)*. In Chicago notes-bibliography mode, each citation appears in the text as a **marker numbered with a "b" prefix, e.g. "[b3]"**, in its **own sequence (b1, b2, b3, …)**, separate from the annotation numbers (AN3), which stay unchanged. **Hovering over the marker shows a floating pop-up** with the citation; the page does **not** scroll. At the **bottom of the entry**, readers find the **numbered citation list (b1., b2., b3., …)**, followed by the bibliography. Margin notes stay annotations only. **Touch and keyboard:** on touch screens, **tap opens the pop-up and a tap elsewhere closes it**; for keyboard users, the pop-up **opens when the marker receives focus and closes on Escape**. **Repeated citations:** an **identical citation** (same source **and** same locator, e.g. same pages) **reuses its earlier b-number**; the same source with a **different locator** (e.g. different pages) gets a **new b-number** (*Claude note:* rendered in Chicago's shortened form for later citations of a source, e.g. "Smith, *Title*, 45."). *(Confirmed by the user, 2026-12-11.)* |
| B6 | **APA in-text citations get the same pop-up:** citations such as "(Smith, 2020)" show the **full reference in a floating pop-up** on hover (desktop), tap (touch) and focus (keyboard), closing on a tap elsewhere or Escape. *(Confirmed by the user, 2026-12-11.)* |

#### 5.2.1 Annotation syntax (B2)

| ID | Requirement |
|----|-------------|
| AN1 | Any portion of the **title**, **subtitle** or **body** can be annotated with a **footnote**. An annotated span can cover **text, pictures and formulas** (formulas only whole; see AN8). |
| AN2 | Annotated spans can **nest within or overlap** other parts of the text. **Crossing is allowed**: two annotations may partly overlap (A starts, B starts, A ends, B ends), and a span may cross Markdown formatting boundaries (for example, start inside bold text and end after it). The syntax therefore can't rely on tree-shaped nesting. |
| AN3 | Annotations **generate numbered footnotes directly**: numbering is automatic, not entered by the author. **One numbering sequence per post**, running through title, then subtitle, then body, in the **order the annotated spans start**. |
| AN4 | Annotation content supports **limited rich text**: **bold, italic, inline code**, **links**, and **inline LaTeX math**. Citing entries in the post's reference list from inside an annotation is **not** included for now. |
| AN5 | The syntax is **generated by the blog module's editor**. It **may be clunky**; human readability is not a goal. *Amended 2026-12-24 (DEC-34; was "not read or written by hand"): writers can edit the source in the editor's Markdown pane, which shows note markers and citations as tags and inserts them for the writer; nobody has to type marker syntax.* |
| AN6 | The syntax must be **verifiable**: we need a way to show it supports every function in AN1–AN4. |
| AN7 | **Annotations are the margin notes.** The "margin notes" element of a blog entry (B1) is not separate: annotations are its source, and the numbered footnotes render in the margin. |
| AN8 | **Annotations sit on top of Markdown + LaTeX and never split a LaTeX expression.** A math expression is **all-or-nothing**: it is either entirely inside an annotated span or entirely outside it. A span can never start or end inside a formula, and partial-formula annotations are never needed. Example of what is **not allowed**: `⟨start⟩ Foo is a bar, and $a = b ⟨end⟩ + d$`. Crossing **Markdown** formatting (AN2) is still allowed. The same rule applies to **inline math `$…$` and display math `$$…$$`** *(confirmed by the user)*. |
| AN9 | **Reader view, note list:** annotations appear as a **sequence of notes to the side of the blog entry** (see AN7). |
| AN10 | **Reader view, focus from a note:** when the reader **highlights a note** (by **click or tap only**, not hover), the **rest of the entry dims** and **only that note's annotated text, picture or formula stays at full brightness**. |
| AN11 | **Reader view, focus from the text:** when the reader **clicks an annotation's number in the text**, that annotation's text, picture or formula **stays at full brightness while the rest of the entry dims**, and **the note shows up at the side** at the same time. |
| AN12 | **Focus with overlap:** AN10 and AN11 must work when annotations **cross or nest**. Focusing one annotation brightens exactly its own span, including any part shared with other annotations, and dims everything else, including the parts of overlapping annotations that fall outside it. |
| AN13 | **Spans may cross block boundaries:** an annotated span can run across paragraphs, pictures and display formulas (e.g. start mid-paragraph and end in the next, or cover a whole picture between paragraphs). |
| AN14 | **Number at the end of the span:** the clickable annotation number appears **at the end** of its span. Numbering still follows the order spans start (AN3), so with crossing or nested spans the numbers can appear **out of order** in the text. The user accepts this. |
| AN15 | **One span per note:** each note covers exactly **one continuous span**; a note can't point to several separate places. |
| AN16 | **Code is indivisible, like formulas.** An annotation boundary can't fall inside inline code or a code block; a span covers code whole or not at all. |
| AN17 | **Ties:** when two spans start at the same position, the **shorter span is numbered first** (then ID order). |
| AN18 | **Focus scope and clearing:** focus dims **everything in the entry outside the focused span, including the title and subtitle**. The **notes list is not dimmed**. Focus **clears on a click/tap elsewhere or the Escape key**. |
| AN19 | **Narrow screens:** where there is no side margin, **tapping an annotation number scrolls to the notes**. |
| AN20 | **No JavaScript:** readers with JavaScript off see a **noscript notice saying the blog entry is only available with JavaScript enabled** (visual design from Figma). The **entry's full content stays in the HTML** but is **hidden only when scripts are off** (e.g. a `<noscript>` block holding the notice plus a style rule that hides the article), so crawlers, link previews, RSS/reader modes and archives still get the real content and JS-enabled readers never see the notice flash. Each page also carries **title, description and preview-image metadata** (e.g. Open Graph) in its head. The blog module **declares** that it requires JavaScript (see M7). *(Confirmed by the user, 2026-12-11.)* |

### 5.3 Aggregator module

| ID | Requirement |
|----|-------------|
| A1 | Collects all created content and arranges it into a **feed**. |
| A2 | Key point: the rendering agent represents **the whole site as a data structure with exposed values** that modules can reference. |
| A3 | **Blog feed (aggregator, first view).** For blogs, the aggregator shows a **searchable, filterable list in time order** of each entry's **title and subtitle**. When a search or filter matches nothing, it says **"No entries found."** The full aggregator design comes later. *(User, 2026-12-11.)* *Design note (Claude):* GitHub Pages has no server, so search and filtering must run in the browser against an **index generated at build time** (e.g. a Rust/WASM static-search tool such as Pagefind, or a JSON index). |
| A4 | **RSS/Atom feeds are a separate, installable module.** *(User, 2026-12-11.)* |
| A5 | **Installed modules can add elements to other modules' pages automatically.** For example, installing the RSS/Atom module makes its **feed icon appear on the main blog pages automatically**; this is preferred over adding icons by hand. *(User, 2026-12-11.)* *Design notes (Claude):* a general **slot/contribution mechanism**: pages declare named slots (e.g. "feed links" in the blog header), and a module's manifest declares contributions to them, which the build collects. Feed modules also add standard **feed-discovery `<link rel="alternate">` tags** to page heads so browsers and feed readers find feeds automatically. **Contributions appear automatically, and the author can hide or move them** (e.g. move the feed icon to the footer) *(confirmed by the user, 2026-12-11)*. **Scope: a general mechanism, started small** *(confirmed by the user, 2026-12-11)*: **any module may contribute to any slot**, starting with a **small standard set of slot names** (e.g. head links, header, after-entry, footer). At first, **only contributions rendered through `render-core` are allowed**, with **no raw scripts in the page head**. Rules to design: **default ordering** within a slot (overridable by the author); **JavaScript compatibility** (a contribution needing JavaScript can't go on a page that doesn't require it (M7) unless it works without JavaScript); **responsive checks run on the combined page**, and it must be settled whose waivers apply (P5); and **containment**: contributions stay inside their slot and get the same output cleanup as other module output (SEC5). *Resolution pass (2026-12-11): the feed icon goes in the standard `header` slot; the standard slot list is defined in design/01-system-architecture.md.* |
| A6 | **Composite modules organize entries using data the system exposes.** Composite modules (multi-part blog, minibook, …; M3) decide how entries are **displayed and organized**. The core exposes **data structures** (site data, A2) that they consume. For example, **tags on blog entries** let a module **filter** entries by tag, and tags such as "chapter k" or "c1s3" help **organize them into a coherent series**. *(User, 2026-12-11.)* *Proposals (Claude), accepted by the user 2026-12-11:* (a) every entry has a **stable ID** independent of its path, so references survive moves; (b) besides free-form **tags** (membership and filtering), entries can carry **typed properties** (e.g. `series = "rust-wasm"`, `part = 3`) for reliable ordering and hierarchy, avoiding order encoded in tag strings; (c) a composite instance can choose **query-based membership** (e.g. all entries tagged X, ordered by `part` or date; it grows automatically) or an **explicit ordered contents list** of entry IDs (curated table of contents; supports hierarchy and entries in several books); (d) tags and properties live in the entry's front matter and are exposed read-only through `render-core`'s site-data queries. |
| A7 | **Entry header = key/value dictionary with well-known nullable fields.** Each entry's header is a **dictionary of keys and values**, with some **dedicated, nullable fields** defined by the core, such as **`series`** and **`part`**, alongside free-form keys and tags. Entries can therefore be organized in different ways, and composite modules (minibook, multi-part blog) offer **editing features to change the sequence or relationships between entries** easily (e.g. reordering parts). *(User, 2026-12-11; A6 proposals (a)–(d) accepted.)* *Design notes (Claude):* well-known fields have fixed types (e.g. `part` is a number); module-specific keys are **namespaced by module** (e.g. `minibook.chapter`) to avoid collisions, with types declared in the module manifest. A composite module's editor may change only the **organizational fields** of other entries (through a scoped host API), never their content, in line with SEC5. A single `series` field means one series per entry; membership in several books uses the explicit contents list (A6c). *DEC-35 (2026-12-25): a blog entry's Properties don't show `series` and `part`. The file format keeps them for content types built on the blog entry later.* |

## 6. Security

| ID | Requirement |
|----|-------------|
| SEC1 | Module logic loaded at runtime (M4, Q2) must be protected against **malicious injection of logic**. The implementation design must **set out and compare options** for safeguarding the system. *(For early local-mode iterations the scope is narrower; see SEC5.)* |
| SEC2 | **Safety comes before module capability.** If runtime-loaded modules can't be made safe enough, **permitted module functionality is cut back** until they can. |
| SEC3 | **Process controls are a valid safeguard.** Part of SEC1 may be met by a **process that controls and vets modules and their vendors**, alongside or instead of purely technical isolation. The design should weigh process and technical controls together. |
| SEC4 | **Threat model by touchpoint.** Who can install modules shapes the threat model. The **local editor** is designed first. The threat model for the **hosted editor** (multiple authors, third-party modules) is **deferred** along with E2. |
| SEC5 | **Local mode, early iterations.** In local mode, **the user vets modules**. The first few iterations focus on **modules the author writes herself**. She is unlikely to sabotage her own system, so the threat model is **unintended consequences and bugs, not malice**. Protections should contain faulty module behavior (crashes, runaway resource use, corrupting site content or other modules, bad output reaching the published site). **Defending against malicious modules (SEC1) becomes a requirement once third-party modules or the hosted editor are in scope.** |

## 7. Process constraints (for Claude)

| ID | Requirement |
|----|-------------|
| X1 | Claude is the **main orchestrator**. It delegates aggressively to subagents, matching the agent to the problem, and keeps its own context lean. |
| X2 | **No design artifacts** until the user asks ("what do you think?"). |
| X3 | No visual or look-and-feel output (see G6). |

---

## 8. Open questions noted (not yet discussed; for the design phase)

- ~~**Q1 (M3):** What does "each module can [?] one page" mean?~~ **Resolved:** a module is a content type, and each instance it creates generates at most one page. See M3.
- **Q2 (M4, M5): Resolved.** Modules are loaded at runtime as **WASM**, and the same `.wasm` runs on the server (wasmtime) and in the browser (ARCHITECTURE_NOTES DEC-1). Inheritance is one-way through the host (M6, DEC-9). Early bugs-not-malice containment: SEC5. See research/wasm-modules.md.
- **Q3 (E1, G2): Direction set, details deferred (see E4).** Ideally the hosted editor runs in an **AWS Lambda-like (serverless) environment**, with an **S3-like object store** as an alternative to the local file system. Details wait until the hosted version is taken up.
- **Q4 (P3): Mostly resolved (see P4–P7).** Screen sizes are set (P6), the starting criteria are set (P7), and modules add their own checks to a site-wide baseline (P5). Left: the exact viewport list, the additional criteria, and how each is measured.
- **Q5 (P1, P3): Resolved (see R3, R4).** Source lives in `_source/` and generated output in `site/`, in the same repo. Pages serves `site/` through a GitHub Actions deploy workflow (see ARCHITECTURE_NOTES DEC-11).
- **Q6 (P2, P3): Resolved (see R1, R2).** The editor authenticates with **GitHub OAuth** during setup; the user confirms the connection and then picks or creates the repo. Follow-up (ARCHITECTURE_NOTES DEC-2): a **GitHub App** with user tokens, signed in through the web flow with loopback + PKCE; permissions are listed in `research/localhost-security.md`.
- **Q7 (B2): Designed and approved.** Annotation syntax spec **draft 3 was approved by the user on 2026-12-11** (DEC-15); draft 2 was approved earlier. It is in design/annotation-syntax.md (AN1–AN20), with the reference checker passing 56/56 cases. Not yet tested: the Tiptap round trip and real KaTeX output (needs package installs).
- **Q8 (M1c): Resolved.** "HTML from a given page" means **transcluding a fragment of another page** into a field's value. Left for design: how a fragment is addressed (element ID, anchor, or a value in the site data structure, A2); the consequences of refreshing in the browser (TR3): what the page shows before the fragment loads or if the source is unreachable (for example a copy embedded at build time as a fallback), how browser-side caching works, how the responsive checks (P3) handle content that can change after deploy, and what readers with JavaScript off and search engines see. *(Update behavior, missing-fragment handling, who sees the message, where the refresh happens, and same-site sourcing are settled; see TR1–TR4.)* **Update 2026-12-11:** fragments are addressed by author-placed anchors (TR6), and a build-time fallback copy is embedded (TR5). External-site excerpts are a separate feature (§4.2).
