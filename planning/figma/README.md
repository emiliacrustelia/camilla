# Handing over Figma designs

The look and feel of Camilla are designed in Figma (G6). Claude Code builds UI only from these designs, so each UI phase starts with a 🎨 checkpoint that names the designs it needs. This folder is how designs reach Claude.

The 27 designs and what each must contain are in [`../design/03-figma-design-requests.md`](../design/03-figma-design-requests.md). The numbers here are the same.

## Two ways to hand over a design

### 1. Figma link (preferred)

1. Put the Figma link in [`LINKS.md`](LINKS.md), on the design's row. Link the page, or the top-level frame with its `node-id`, e.g. `https://www.figma.com/design/<fileKey>/<name>?node-id=12-345`.
2. Make sure Claude Code can reach Figma through the MCP server in `.mcp.json` (server `figma`, `https://mcp.figma.com/mcp`):
   - Start `claude` in the repo and approve the `figma` project server when asked.
   - Run `/mcp`, choose `figma` and **Authenticate**. This signs in with Figma OAuth in your browser.
   - Alternatives: `claude plugin install figma@claude-plugins-official`, or `claude mcp add --transport http figma https://mcp.figma.com/mcp`.
   - Your Figma account needs view access to the file.
3. Run `/figma-checkpoint <NN>`. Claude reads the frames, components, variables and screenshots, checks them against 03's request, and writes a report to `reports/NN-<slug>.md`.

### 2. Exports (no MCP access)

Create `planning/figma/NN-<slug>/` (slugs are listed in `LINKS.md`) and add:

| File | Content |
|---|---|
| `NN--<state>--<viewport>.png` | One PNG per frame at 1x, e.g. `03--focused--390x844.png`. SVG is fine too. |
| `tokens.json` | The Variables used, exported as DTCG JSON (W3C Design Tokens format; e.g. Tokens Studio or a Variables export plugin). Design 1 must include the full `--site-*` and `--ed-*` sets. |
| `notes.md` | Your notes: behaviour that isn't visible (hover does nothing, scroll targets, reduced motion, no-JS), prototype flows described step by step, and component variants. |
| `components/` (optional) | Exported component sheets with their variants. |

Then run `/figma-checkpoint <NN>`.

## Conventions (from 03)

- **Files and pages:** one Figma file for the published site and one for the editor. One page per design, named `NN Title` (e.g. `07 Noscript notice`).
- **Frames:** named `NN / state / viewport`, e.g. `03 / focused / 390x844`, at the exact viewport sizes:
  - **V7** (published pages): laptop 1920x1080@1, tablet portrait 768x1024@2, tablet landscape 1280x800@2, phones 360x640@3, 390x844@3, 430x932@3, 414x896@3 (P6).
  - Editor screens need at least laptop, tablet landscape 1280x800 and tablet portrait 768x1024. Other sizes are optional.
- **Variables and tokens:**
  - Collections `primitive`, `semantic` (modes Light and Dark) and `component`.
  - Collection `responsive` (modes base, sm, md, lg) holds breakpoint-dependent tokens such as `--site-text-*`; its modes map to min-width media queries at `--site-bp-*`, not to `[data-theme]`.
  - Variable names map one-to-one to CSS custom properties: `site/color/text` → `--site-color-text`, `ed/space/2` → `--ed-space-2`.
  - The published site uses `--site-*`; the editor and module editors use `--ed-*`. Only semantic tokens reach code; primitives stay in Figma.
  - Please leave no raw hex values in components.
  - The published site and the editor follow the system setting, and a switch overrides it through `[data-theme="…"]`. Every colour needs a Light and a Dark value, and Claude builds both modes. Drawing the main screen in dark is enough; draw other states in dark only where they differ by more than colour (03 conventions, DEC-34).
- **Components:** variants for state (`State=default|hover|focus|active|disabled`), plus the extra states each request lists. Boolean properties for optional parts. Auto layout, so that spacing reads as tokens.
- **Prototypes:** for the interactions marked in 03 (Designs 3, 4, 6, 9, 10, 13, 27), one flow per interaction, named on the page.
- **Annotations:** add short Figma notes for behaviour that isn't visible.
- **Copy:** text in the frames is used as-is. Placeholder copy in the spec (e.g. "Citations", "Bibliography", the noscript notice) can be changed in the design.

## Priority

The phases need designs in this order. Send them in batches.

| Batch | Designs | First needed by |
|---|---|---|
| A | 1, 8, 11, 14 | phase 16 (UI shell) |
| B | 15 | phase 17 (editor kit) |
| C | 2, 3, 4, 5, 6, 7 | phase 18 (blog reader) |
| D | 12, 13, 18 | phases 19–20 (blog editor, references) |
| E | 16, 17 | phase 21 (default SPA) |
| F | 9, 27, 10 | phases 23 and 25 (setup, Save) |
| G | 19, 20, 22, 21 | phases 26–28 |
| Iteration 2 | 23, 24, 25, 26 | phases 40–42 |

03's own advice still holds: if you're short on time, 1, 2, 3, 4, 5, 6, 8 and 10 matter most.

## What happens with gaps

`/figma-checkpoint` reports each design as **complete**, **usable with gaps** or **missing**. With gaps, Claude asks whether to build now and fill in later, or wait. Claude never invents a missing state, layout or token.
