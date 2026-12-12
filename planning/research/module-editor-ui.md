# Module editor UI: Web Components, theming and a shared widget kit

Status: exploratory note (Candidate A), 2026-12-09. Architecture only; no visual design (G6).

## 1. How Web Components work here

A module editor (M1a) ships as a **custom element**, e.g. `<blog-entry-editor>`, registered via `customElements.define`. Three platform features matter:

- **Custom element**: a class extending `HTMLElement` with lifecycle callbacks (`connectedCallback`, `disconnectedCallback`, `attributeChangedCallback`). The browser instantiates it for the tag.
- **Shadow DOM**: a private DOM subtree (`attachShadow({mode:"open"})`) holding the editor's internals.
- **Slots**: the host can project light-DOM children into named holes, e.g. a toolbar or the WYSIWYG preview pane.

The **public interface** is deliberately small: **properties/attributes in, DOM events out**. Complex data (schema, values) goes in as properties, never attributes (strings only).

**Mounting.** The host creates the tag, sets properties, listens for events. The host never touches module internals, so Vue or React is irrelevant to the author.

```ts
const el = document.createElement(manifest.editorTag);
el.schema = fieldSchema; el.value = values; el.services = hostServices;
el.addEventListener("module-change", e => store.apply(e.detail));
mount.append(el);
```

**Framework state (Dec 2026).**
- **React 19**: a prop becomes a property if the element defines it, else an attribute; events via `on`-prefixed handlers. Gaps: no explicit property syntax in JSX, SSR drops objects. `@lit/react` wrappers remain advisable for typed events.
- **Vue 3**: first-class: `isCustomElement`, `.prop` modifier, `CustomEvent` listeners. Avoid authoring with `defineCustomElement` (about 16 kB runtime, slot/inject caveats).

Recommendation: write one generic host component (about 50 lines) that mounts any module editor. React-versus-Vue then barely matters for modules.

## 2. Encapsulation and the contract

| Layer | Encapsulated by shadow DOM? |
|---|---|
| DOM | Yes. Internals are invisible to `querySelector` from outside; events are retargeted. |
| Styles | Yes for selectors and rules. **No** for inherited properties and CSS custom properties, which cross the boundary (this is the theming hook). |
| Behaviour | Only by convention. A custom element runs in the host's JS realm and can touch globals. Real containment needs an iframe (section 5). |

**Proposed contract (version `editor-api: 1`).**

Inputs (properties):
- `schema`: field definitions from the module manifest (M1c), JSON Schema-like, including field kinds (`text`, `markdown`, `media-ref`, `transclusion`, `layout`).
- `value`: current field values (immutable snapshot; the host owns state).
- `readonly`, `locale`, `colorScheme`.
- `services`: the host-services handle (section 4).
- Theme: not a property. It arrives by CSS custom property inheritance and an adopted stylesheet.

Events out (`CustomEvent`, `bubbles: true, composed: true`):
- `module-change` `{ path, value }` or a JSON patch; host applies it and pushes `value` back (one-way data flow).
- `module-validity` `{ path, errors[] }`.
- `module-dirty` `{ dirty }`.
- `module-request` `{ kind: "media-picker" | "reference-picker", options, replyId }`. Alternatively use `services.pickMedia()` returning a promise; prefer the promise API, as it is simpler.
- `module-ready`, `module-error` `{ error }` (so the host can show a fallback per SEC5).

Lifecycle: `connectedCallback` (render, request preview) -> property updates (idempotent re-render) -> optional `focusField(path)`, `validate()`, `flush()` methods the host calls before Save -> `disconnectedCallback` (release listeners, WASM handles). Elements must tolerate being moved and re-attached.

## 3. Theming

Three complementary mechanisms:

1. **Design tokens as CSS custom properties** on `:root` (host). Inherited through every shadow root: `--ed-color-surface`, `--ed-space-2`, `--ed-radius-1`, `--ed-font-body`. Module authors only reference `var(--ed-*)`. Dark mode and brand themes swap values on a wrapper element; no module change.
2. **`::part()` and `exportparts`**: widgets expose named parts (`part="control"`, `part="label"`) so a module (or host) can restyle specific pieces without the widget leaking all internals. Keep parts few and versioned as API.
3. **Constructable stylesheets**: the host builds one `CSSStyleSheet` (base reset, typography, focus ring) and every shadow root adopts it (`shadowRoot.adoptedStyleSheets = [sharedSheet, ownSheet]`). One parsed sheet, shared memory, live updates when tokens change.

**Figma to CSS.** The W3C Design Tokens spec reached a first stable version (2025.10) with Figma among supporters, but Figma's native Variables export remains weak. Use a plugin (Tokens Studio, TokensBruecke) or the Variables REST API to emit DTCG JSON, then Style Dictionary or Terrazzo in CI to generate `tokens.css` and TS constants; Figma modes map to `[data-theme]` selectors. Expose only semantic tokens to modules, not raw primitives. Verify the exact export path when G6 starts.

## 4. Shared widget kit

The host ships `@site/editor-kit`: framework-agnostic custom elements plus a services SDK.

**Widgets**: `<ek-text-field>`, `<ek-markdown-field>` (Markdown + LaTeX + annotation hooks, B2), `<ek-media-picker>`, `<ek-reference-picker>` (A2/transclusion), `<ek-layout-controls>`, toolbar, dialogs, toasts. A generic schema-driven `<ek-form schema value>` renders most modules with no custom UI: simple modules ship a manifest only, complex ones override individual fields. That is the biggest time saver.

**Services SDK** (`services` handle, promise-based, versioned):
`assets.upload/list`, `media.pick`, `site.query(path)` (A2 site data structure, read-only), `site.resolveFragment`, `history.group/undo/redo` (host owns the undo stack; modules submit transactions), `notify.toast`, `render.preview(value)` (DEC-1 WASM), `log`. Capability-scoped so a module sees only what its manifest requests, which also prepares for SEC1.

**Lit versus vanilla.** Lit (about 5 kB) gives reactive properties, templates and adoptedStyleSheets handling, and its output is plain custom elements, so authors may use Lit, vanilla or anything else. Vanilla means boilerplate and drift. Author the kit in Lit; the contract stays "any custom element". Share one Lit copy via an import map.

**Versioning.** Semver for the kit and an integer `editor-api` in each manifest (`"requires": {"editor-api": "^1"}`); the host refuses or shims incompatible modules. Tag names are versioned only at major breaks (`ek-text-field` stays; changes are additive attributes/events). Publish a custom-elements manifest (`custom-elements.json`) for docs and type generation. Deprecate across at least one major.

**Inheritance (M5).** A child manifest names its parent and inherits schema, tag names and stylesheet. It may (a) reuse the parent's editor element, (b) subclass it (`class Child extends ParentEditor`, overriding `renderField()`), or (c) fill the parent's named slots. Single inheritance keeps the class chain and override order linear. Only documented extension points (protected methods, slots, parts) are stable API.

## 5. Sandboxed iframes

For SEC5 (contain bugs: crashes, runaway loops, DOM corruption, global leakage) wrap the module editor in `<iframe sandbox="allow-scripts">` (opaque origin, no host cookies/storage) served from the editor service. A hung module blocks only its own frame's thread if it is cross-origin (site isolation may give it a separate process, not guaranteed), and the host can destroy and reload it.

Costs:
- **Theming**: tokens do not inherit; the host must inject tokens.css and the shared sheet and re-send on change.
- **Widgets**: the kit loads again inside the frame; pickers and dialogs must be proxied to the host.
- **Focus/a11y**: Tab hand-off, shortcuts and autosize need `postMessage` relays; screen-reader order across frames is awkward.
- **Protocol**: the section 2 contract becomes structured-clone messages with request/response ids; `services` becomes an RPC proxy (`MessageChannel`). Functions and DOM nodes cannot cross.

Hybrid: the contract is identical either way. The same custom element runs directly (built-ins) or inside a generated frame shim bridging events and services over `postMessage` (user/third-party modules), so isolation is a per-module manifest choice (`"isolation": "none" | "frame"`), not a second API. Start unframed for built-ins; add the shim when SEC5 incidents or third parties (SEC1) appear.

## 6. Pitfalls

- **Rich text in shadow DOM.** Selection is retargeted to the host. `Selection.getComposedRanges()` is Baseline 2025 (Chrome/Edge 137, Firefox 142, Safari 17+). Lexical supports open shadow roots using it, with fallbacks; ProseMirror/Tiptap and CodeMirror 6 have had shadow-DOM selection issues that need verification per version. Closed roots break these tools; use `mode:"open"` with `delegatesFocus`. Test rich-text libraries early.
- **Forms.** Shadow inputs do not join an outer `<form>`. Make kit widgets form-associated custom elements (`ElementInternals.setFormValue/setValidity`) for autofill and constraint validation, though the host-owned value/event model mostly replaces native forms.
- **Accessibility.** ARIA ID references (`aria-labelledby`, `for`) do not cross shadow roots; keep label and control in one root. Test with axe/Playwright that pierce shadow DOM.
- **Style leakage.** Inheriting properties (font, color, `line-height`) still leak in; set explicit resets (`:host { all: initial; }` or `contain`) in the base sheet. Global CSS from a host framework does not reach inside, so the kit must ship its own resets. Module graphics libraries (M1b) that inject global CSS must not run in the editor realm.
- **Events.** `composed: true` is required to leave shadow roots; `event.target` retargeting and `document.activeElement` returning the host break outside-click handlers.

**WYSIWYG preview (DEC-1).** The WASM renderer produces HTML from `value`. Do not render it into the editor's shadow root, because published CSS and graphics libraries would collide with editor styles. Put it **next to** the editor in its own sandboxed same-origin iframe (`srcdoc`) with the real site CSS, so preview matches published output and responsive widths are testable (P4). The editor element receives `render.preview()` from services and the host owns the frame; clicks in the preview post `focus-field` messages back, enabling inline editing. This is the one place where an iframe is clearly right.

## Recommended approach

1. Contract = custom element with properties in, composed `CustomEvent`s out, plus a promise-based `services` handle; versioned as `editor-api`.
2. Kit in Lit, schema-driven `<ek-form>` as default editor; modules override fields only where needed.
3. Theme by Figma-sourced DTCG tokens -> CSS custom properties + one adopted stylesheet + a few `::part`s.
4. Built-ins run in-realm; the same element can be wrapped in an iframe shim later for SEC5/SEC1; preview always in its own iframe.

## Open questions

1. Are module authors expected to write custom editor UIs often (then the kit and contract matter most), or mostly declare fields (then `<ek-form>` suffices)?
2. Should the first release isolate module editors in iframes by default (safer per SEC5, costlier), or only built-ins unframed?
3. Which rich-text engine for B2 (Markdown + LaTeX + overlapping annotations)? It constrains shadow-DOM choices.
4. Is the editor-kit allowed to require a modern-browser baseline (Chrome 137 / Firefox 142 / Safari 17)?

## Sources

- Lexical, Shadow DOM and iframes: https://lexical.dev/docs/concepts/shadow-dom
- MDN, Selection.getComposedRanges: https://developer.mozilla.org/en-US/docs/Web/API/Selection/getComposedRanges
- Vue, Web Components guide: https://vuejs.org/guide/extras/web-components
- React 19 and Web Component examples: https://blog.master.dev/react-19-and-web-component-examples/
- Lit, React integration: https://lit.dev/docs/frameworks/react/
- Custom Elements Everywhere: https://custom-elements-everywhere.com/
- W3C Design Tokens spec first stable version: https://w3.org/community/design-tokens/2025/10/28/design-tokens-specification-reaches-first-stable-version/
- Figma variable export discussion: https://forum.figma.com/ask-the-community-7/native-variable-export-feature-47831
- TokensBruecke plugin: https://github.com/tokens-bruecke/figma-plugin
