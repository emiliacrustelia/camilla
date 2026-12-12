# Phase 01 spikes: WASM (S04, S05, S13, S14, S15)

Throwaway code for the phase 01 spikes. The durable results are the reports in `planning/spikes/`. This folder sits outside the root Cargo workspace (`exclude = ["spikes"]`).

Each topic is its own Cargo workspace, so the experiments don't share a lockfile:

| Folder | Spikes | Report |
|---|---|---|
| `host/` | S04 cross-Store forwarding, S15 `.cwasm` cache | `S04-wasmtime-cross-store.md`, `S15-cwasm-cache.md` |
| `jco/` | S05 jco vs wasmtime determinism | `S05-jco-determinism.md` |
| `parsers/` | S13 Markdown parser | `S13-markdown-parser.md` |
| `csl/` | S14 Hayagriva and CSL | `S14-hayagriva-csl.md` |

Each report lists the exact commands that reproduce its results. Tool versions: Rust 1.100.1 (root `rust-toolchain.toml`), wasm-tools 1.264.0, wasmtime 51.0.1, wit-bindgen 0.64.1.
