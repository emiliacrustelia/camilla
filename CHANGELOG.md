# Changelog

All notable changes to Camilla are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Requirement and decision IDs (e.g. AN17, DEC-15) refer to `planning/REQUIREMENTS.md` and `planning/ARCHITECTURE_NOTES.md`. Built-in modules keep their own versions (e.g. `core.blog@1.0.0`); changes to them are listed here under the editor release that ships them.

## [Unreleased]

### Added

- Claude Code project setup: `CLAUDE.md`, rules, skills, agents, phase prompts, Figma handover folder and feature documentation index.
- Module host with per-call limits, capability-checked imports and one-way inheritance (requirements M2, M5, M6; SEC5).
- Annotation parsing, validation, numbering and canonical serialization in render-core (AN1–AN17, spec draft 3).

### Changed

- Internal: repository scaffolding, CI and security policy.
- Internal: data model and storage layer with path confinement (M8).
- Internal: render-core base (envelope, Markdown, site index) and the WIT host API v0.1.
- Internal: a determinism check of render-core's output on Linux, macOS and Windows (01 §3.6).
- Internal: render-core budgets for large entries (04 M9).
- Internal: a cap on the changes kept between snapshot loads, 256 deltas or 32 MiB, after which a change is refused with E-SNAPSHOT (DEC-22).
- Internal: every top-level module call runs on the host's call pool, and a full pool refuses at once; at install the refusal is `E-HOST-BUSY` (DEC-22, 04 M9).
- Internal: a render-core property test and fuzz target (04 T4.6).
- Internal: Markdown golden tests beyond the reference checker's subset (spec §5.7).
- Internal: the annotation oracle runs on a pinned Python 3.11 whose Unicode version must match render-core's tables (04 M15).
- Internal: a note's body id is `ann-note-ID_body`, so it never equals the id of a note whose ID ends in `-body` (spec §3.2, DEC-23).
