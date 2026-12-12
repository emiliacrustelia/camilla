# Phase 02 spikes: editor (S03, S11)

Throwaway code for the phase 02 spikes. The durable results are the reports in `planning/spikes/`. This is its own pnpm project, outside any workspace; install scripts stay off.

| Folder | Spikes | Report |
|---|---|---|
| `tiptap/`, `e2e/` | S03 Tiptap in shadow DOM, annotation model, adapter, draft-3 nodes | `S03-tiptap-shadow-dom.md` |
| `katex/` | S11 KaTeX pin | `S11-katex-pin.md` |

Install with `pnpm install --frozen-lockfile`. Versions: Tiptap 3.35.2, Lit 3.3.3, KaTeX 0.18.10, Vite 8.4.2, TypeScript 7.0.2, Playwright 1.66.0. Each report lists the commands that reproduce its results.
