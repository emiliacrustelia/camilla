---
paths:
  - "docs/**"
  - "CHANGELOG.md"
  - "README.md"
  - "SECURITY.md"
  - "planning/prompts/**"
  - "planning/spikes/**"
  - "planning/figma/**"
---

# Documentation style

## Voice

- Plain English, short sentences, active voice. Write for the site's author (feature docs) or for an engineer reviewing the code (dev docs, spike reports).
- Explain what the reader does and sees. Don't describe internals unless the doc is for developers.
- No marketing words ("seamless", "powerful", "simply"). No emojis, except the checkpoint legend (🎨 ✅ 🔒 🧪) in `planning/prompts/` and `planning/figma/`.
- Sentence-case headings. Prefer tables and numbered steps to long prose.

## Accuracy

- Document behaviour as built and verified in this PR, not as designed. If the code differs from a design doc, the doc says what the code does, and the PR raises the difference (PROPOSAL or CONFLICT).
- Name the requirement and decision IDs a feature implements, e.g. "(B5, DEC-15)".
- Don't describe visual design (colours, layout) beyond naming the Figma design number. The look belongs to Figma (G6).
- Examples use placeholder data: `example.org`, `<login>`, `<repo>`, fake tokens such as `ghu_TESTTESTTEST`. Never real tokens, emails or personal data.

## Format

- Feature docs follow `docs/features/_TEMPLATE.md` exactly, with all sections present. Write "None." rather than deleting a section.
- `CHANGELOG.md` follows Keep a Changelog 1.1.0: `## [Unreleased]`, then `### Added | Changed | Deprecated | Removed | Fixed | Security`. One line per change, user-facing wording, IDs in parentheses. Internal-only work goes under "Changed" with the prefix "Internal:", or stays out.
- `docs/FEATURES.md`: keep one row per feature, and keep the column order.
- Use relative links (`features/annotations.md`), code blocks with a language tag, ISO dates (2026-12-11), and CSS px with the device pixel ratio for viewports (`390x844@3`).
- Spike reports follow the template in `.claude/skills/spike-report/SKILL.md`.
