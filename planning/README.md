# Planning

Requirements, decisions, research and design documents for the Camilla personal-website framework: a Rust editor service that publishes a static site to GitHub Pages.

| Document | Status |
|---|---|
| [REQUIREMENTS.md](REQUIREMENTS.md) | Requirements register with IDs (G, P, R, E, S, M, D, B, AN, TR, EX, A, SEC). Authoritative. |
| [ARCHITECTURE_NOTES.md](ARCHITECTURE_NOTES.md) | Architecture decisions DEC-1 to DEC-13, plus open questions. Binding. |
| [design/annotation-syntax.md](design/annotation-syntax.md) | Blog annotation syntax spec. **Draft 3, pending approval** (draft 2 approved). |
| [design/annotation_ref/](design/annotation_ref/) | Reference checker and conformance cases for the annotation spec (`python3 -I design/annotation_ref/annref.py test`; 90/90 pass). |
| [design/00-overview.md](design/00-overview.md) | **Start here:** index of the design package, decisions D1–D18 (accepted as DEC-14), early spikes. |
| [design/01-system-architecture.md](design/01-system-architecture.md) | Core system architecture. **Draft; fact-checked; resolution pass applied (DEC-14).** |
| [design/03-figma-design-requests.md](design/03-figma-design-requests.md) | Numbered Figma design requests. **Draft.** |
| [design/02-edit-render-publish-and-github.md](design/02-edit-render-publish-and-github.md) | Edit → render → publish loop, user journeys, repo layout, GitHub CI/CD and DevSecOps. **Draft; fact-checked; resolution pass applied (DEC-14).** |
| [design/04-stride-threat-model.md](design/04-stride-threat-model.md) | STRIDE threat assessment (76 threats) and mitigation actions M1–M21. **Draft; fact-checked; resolution pass applied (DEC-14).** |
| [design/05-simplifications.md](design/05-simplifications.md) | Simplifications ranked by leverage, and 36 cross-document inconsistencies. **Draft.** |
| [design/06-fact-check.md](design/06-fact-check.md) | Independent fact-check of 56 external claims; corrections applied. |
| [research/](research/) | Background research notes (WASM modules, module editor UI, localhost security, rich-text editors, failed saves and viewports). |

The look and feel are designed separately in Figma; these documents describe structure, behaviour and data only.
