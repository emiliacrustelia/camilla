# Planning

Requirements, decisions, research and design documents for the Camilla personal-website framework: a Rust editor service that publishes a static site to GitHub Pages.

| Document | Status |
|---|---|
| [REQUIREMENTS.md](REQUIREMENTS.md) | Requirements register with IDs (G, P, R, E, S, M, D, B, AN, TR, EX, A, SEC). Authoritative. |
| [ARCHITECTURE_NOTES.md](ARCHITECTURE_NOTES.md) | Architecture decisions DEC-1 to DEC-13, plus open questions. Binding. |
| [design/annotation-syntax.md](design/annotation-syntax.md) | Blog annotation syntax spec. **Draft 2, approved.** |
| [design/annotation_ref/](design/annotation_ref/) | Reference checker and conformance cases for the annotation spec (`python3 -I design/annotation_ref/annref.py test`). |
| [design/01-system-architecture.md](design/01-system-architecture.md) | Core system architecture. **Draft, open questions pending.** |
| [design/03-figma-design-requests.md](design/03-figma-design-requests.md) | Numbered Figma design requests. **Draft.** |
| `design/02-edit-render-publish-and-github.md` | Edit → render → publish loop, repo layout, GitHub CI/CD. *In progress.* |
| `design/04-stride-threat-model.md` | STRIDE threat assessment and mitigation actions. *In progress.* |
| `design/05-simplifications.md` | Simplification review and cross-document consistency check. *Not started.* |
| [research/](research/) | Background research notes (WASM modules, module editor UI, localhost security, rich-text editors, failed saves and viewports). |

The look and feel are designed separately in Figma; these documents describe structure, behaviour and data only.
