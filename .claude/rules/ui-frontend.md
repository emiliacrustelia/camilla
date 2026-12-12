---
paths:
  - "ui/**"
  - "modules/**/editor/**"
  - "modules/**/ts/**"
---

# Front-end rules (host UI, editor kit, module editors)

Sources: 01 §1.1, §7; DEC-4, DEC-5, DEC-14 D2; research/module-editor-ui.md §1–§6; 03 (conventions and per-design requests); 04 M3, M5, M21.

## Stack

- Host UI: Vue 3 + Vite + TypeScript (strict). Editor kit: Lit custom elements (`ek-*`). Module editors: any custom element that follows the `editor-api` contract (module-editor-ui §2). The host mounts them with one generic `<ModuleEditorHost>`.
- Target recent browsers only (DEC-5), with no fallbacks for older ones.

## Design comes from Figma only (G6)

- Get structure, states, spacing and look from the Figma frames for the design number (03), through the Figma MCP server or the exports in `planning/figma/`. Run `/figma-checkpoint <NN>` before building a screen.
- Use tokens only: `var(--ed-*)` in the editor, `var(--site-*)` on the published site. No hex, rgb, px font sizes, raw spacing, radii, shadows or durations in components. Missing token: stop and ask (🎨).
- Build the accessibility items in each design's request (landmarks, roles, live regions, target size, focus rings, keyboard paths).
- Copy text that 03 gives verbatim (for example the Save dialog's public notice) is used exactly.

## Security (M3, M5)

- `vue/no-v-html` is an error. Never bind module-supplied or content-supplied strings as HTML.
- The session token lives in a closure inside the API client. It is never on `window`, in a store that module editors can reach, or in `localStorage`.
- `services` passed to a module editor are instance-scoped, and every value is a clone (`structuredClone`). Messages are postMessage-serializable, so the frame shim can be added later.
- Custom-element tags carry their module's prefix. `ek-*` is reserved for the kit.
- The preview frame and the pre-flight frames are `sandbox="allow-scripts"` with an opaque origin, and they talk over a `MessageChannel` only (M4).

## Dependencies (M21)

- pnpm workspace with a frozen lockfile. Dependency build scripts are allowlisted (`allowBuilds` with `strictDepBuilds`), with `minimumReleaseAge` of at least 1 day, `blockExoticSubdeps` and `trustPolicy: no-downgrade`.
- Adding a package needs the user's OK. No CDNs, ever: everything is bundled and served by the editor.

## Tests

- Unit tests with Vitest. End-to-end with Playwright against `site-editor serve` running a fixture workspace in a temporary data directory.
- Before opening a PR, run the `design-reviewer` agent on the screens you changed, at the viewports 03 lists for that design.
