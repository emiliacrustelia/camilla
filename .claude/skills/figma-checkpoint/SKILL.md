---
description: Check that numbered Figma designs (03-figma-design-requests numbering, 1–27) are available through the Figma MCP server or as exports, and compare their frames, components, states and tokens with the request in 03. Writes a report per design. Use at every 🎨 checkpoint, e.g. "/figma-checkpoint 2 3 6".
argument-hint: <NN> [NN ...]
---

# Figma checkpoint for designs: $ARGUMENTS

Goal: confirm that each listed design is available and complete enough to build from, without inventing anything. You only read from Figma; never modify the Figma file.

## For each design number NN

1. **Request.** Read the matching section of `planning/design/03-figma-design-requests.md` ("## NN. …") and the "Conventions used in every request" and "How to hand designs over" sections. Note the requested Frames, Components, States, Interactions, Responsive, Accessibility and Tokens.
2. **Find the design.**
   - Read the row for NN in `planning/figma/LINKS.md`.
   - **Figma link present:** use the `figma` MCP server (`.mcp.json`). If its tools aren't available or it isn't authenticated, stop and tell the user to run `/mcp`, choose `figma`, and authenticate. Exact tool names may vary, so use the server's tools that return design context for a node or page (layout, components, variants), its variables or tokens, and a screenshot. Fetch the page `NN …` and its frames named `NN / <state> / <viewport>`.
   - **No link:** look for exports in `planning/figma/NN-<slug>/`: PNG or SVG frames named `NN--<state>--<viewport>.png`, a DTCG `tokens.json` (or Variables JSON), and an optional `notes.md` holding the designer's notes and prototype descriptions.
   - **Neither:** the design is **missing**.
3. **Compare** what you found with the request:
   - **Frames:** each requested frame or state, and each viewport. Editor designs need laptop 1920x1080, tablet landscape 1280x800 and tablet portrait 768x1024 unless 03 says otherwise; published designs need all of V7.
   - **Components and variants:** `State=default|hover|focus|active|disabled`, plus the extra states the request names.
   - **Tokens:** every token the request lists exists as a Figma variable whose name maps one-to-one to the CSS name (`site/color/text` → `--site-color-text`). Note any raw hex values used in components; 03 asks for none.
   - **Interactions:** prototype flows or notes for the interactions the request marks.
   - **Accessibility notes:** focus order, target sizes, live regions, as requested.
   - **PROPOSAL items** from 03: present (build them) or absent (don't build them).
   - **Light and dark:** whether every colour variable has a Light and a Dark value, and the main screen is drawn in dark at each required size (03 conventions; DEC-34).
4. **Write the report** to `planning/figma/reports/NN-<slug>.md`:

   ```markdown
   # Design NN: <title>, checkpoint report (YYYY-MM-DD)
   Source: <Figma link with node id | export folder>
   Verdict: complete | usable with gaps | missing

   | Requested (03) | Found | Notes |
   |---|---|---|

   ## Token map
   | Figma variable | CSS custom property | Modes |
   |---|---|---|

   ## Gaps and questions for the designer
   ## PROPOSAL items present / absent
   ```

5. **Update** `planning/figma/LINKS.md`: set the "Checked" column to the date and the verdict.

## Verdict and next step

- **complete:** every requested frame category, state and token is present.
- **usable with gaps:** only minor items are missing, such as one viewport or one non-critical state. List them, and **ask the user** whether to build now and fill in later, or wait. Record the answer in PROGRESS.md's Checkpoint log.
- **missing:** stop. Tell the user which designs are needed and point to `planning/figma/README.md`.

End with a short table (design, verdict, blocking gaps) in your reply, and record the checkpoint state in PROGRESS.md for the current phase.
