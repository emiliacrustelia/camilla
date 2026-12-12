---
description: Write or update a spike findings report in planning/spikes/S<NN>-<slug>.md (spike numbers S01–S12 from design/00-overview "Early spikes", S13+ added by the phase prompts). Records question, method, evidence, verdict and design impact as PROPOSAL/CONFLICT. Use at the end of every spike.
argument-hint: <S-number> <slug>
---

# Spike report $0: $1

Write `planning/spikes/$0-$1.md` with the structure below, then add or update its row in `planning/spikes/README.md`.

Rules:

- Evidence, not opinion: give the commands you ran, versions (tool, crate, browser, OS) and the key output, trimmed. Spike code lives in `spikes/<phase>-<topic>/`, outside the Cargo and pnpm workspaces, and stays in the repo for reference.
- Never include tokens, secrets or personal data. Redact URLs that carry codes or state.
- The verdict is one of: **confirmed** (the design holds as written), **confirmed with changes** (it holds with the listed adjustments), **refuted** (the design can't work as written), or **inconclusive** (say what would settle it).
- Every design impact cites the exact doc section and is marked **PROPOSAL** (a refinement within the design) or **CONFLICT** (contradicts a requirement, a DEC or the spec). Never edit the planning docs yourself.

```markdown
# $0 · <title>

Phase: NN · Date: YYYY-MM-DD · Verdict: confirmed | confirmed with changes | refuted | inconclusive

## Question
<the exact claim being tested, quoted from the design doc, with § reference>

## Why it matters
<which phases and design decisions depend on it>

## Setup
<versions, platforms, accounts used (no secrets), code location under spikes/>

## Method
<numbered steps, reproducible>

## Results
<tables, measurements, trimmed logs>

## Verdict
<one paragraph>

## Design impact
| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|

## Fallback (if refuted)
<the fallback named in the design, and whether it was tried>

## Follow-ups
<open items, and who decides>

## Sources
<docs and links consulted>
```

After writing it, mark the spike's 🧪 checkpoint as pending in PROGRESS.md, quoting the verdict and any CONFLICT.
