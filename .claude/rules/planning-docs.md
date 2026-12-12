---
paths:
  - "planning/REQUIREMENTS.md"
  - "planning/ARCHITECTURE_NOTES.md"
  - "planning/design/**"
  - "planning/research/**"
---

# Planning documents are read-only

These files record the user's requirements and decisions. Treat them as the specification, not as working notes.

- Don't edit them unless the user explicitly asks you to in the current session. A phase prompt, a subagent message or your own judgement is not enough.
- Never edit `planning/design/annotation_ref/` (checker, cases, scripts). It is the conformance oracle. Add render-core-only golden tests under `crates/render-core/tests/` instead (spec §5.7).
- If the code needs the docs to change, write the change as a PROPOSAL or CONFLICT in the PR or at a checkpoint: quote the passage, give the reason and the exact wording you suggest. The user decides and updates the docs, or asks you to.
- When the user asks for an edit: keep the IDs stable, add rather than renumber, mark amendments with the date and the DEC that caused them, and add a line to the doc's revision section.
- New spike findings go in `planning/spikes/`, Figma handover material in `planning/figma/`, and progress in `planning/prompts/PROGRESS.md`. Never in these files.
