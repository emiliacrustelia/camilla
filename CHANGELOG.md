# Changelog

All notable changes to Camilla are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Requirement and decision IDs (e.g. AN17, DEC-15) refer to `planning/REQUIREMENTS.md` and `planning/ARCHITECTURE_NOTES.md`. Built-in modules keep their own versions (e.g. `core.blog@1.0.0`); changes to them are listed here under the editor release that ships them.

## [Unreleased]

### Added

- Claude Code project setup: `CLAUDE.md`, rules, skills, agents, phase prompts, Figma handover folder and feature documentation index.
- Module host with per-call limits, capability-checked imports and one-way inheritance (requirements M2, M5, M6; SEC5).

### Changed

- Internal: repository scaffolding, CI and security policy.
- Internal: data model and storage layer with path confinement (M8).
- Internal: render-core base (envelope, Markdown, site index) and the WIT host API v0.1.
- Internal: a determinism check of render-core's output on Linux, macOS and Windows (01 §3.6).
