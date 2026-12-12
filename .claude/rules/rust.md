---
paths:
  - "**/*.rs"
  - "**/Cargo.toml"
  - "Cargo.lock"
  - "rust-toolchain.toml"
  - "deny.toml"
---

# Rust conventions

- **Toolchain:** pinned in `rust-toolchain.toml`. Always build with `--locked`. Edition and lint levels live in `[workspace.package]` and `[workspace.lints]`.
- **Lints:** `cargo clippy --workspace --all-targets --locked -- -D warnings` stays clean. Set `unsafe_code = "forbid"` in every crate except where a crate needs `unsafe` (platform calls in `api`/`site-editor`, such as `prctl` or pipe DACLs). There, use the smallest `unsafe` block with a `// SAFETY:` comment, and get a `security-reviewer` pass.
- **Errors:** libraries use `thiserror` and typed errors; binaries and `xtask` may use `anyhow`. No `unwrap`/`expect` outside tests, except for proven invariants, and then with a message that says why it holds. Never panic on user, network or module input.
- **Logging:** `tracing` only, never `println!` in libraries. Respect the redaction rules in `security-editor-service.md`.
- **Determinism:** in `model` and `render-core`, use `BTreeMap`/`BTreeSet`/`IndexMap`, and no `HashMap` iteration into output. No `SystemTime`, `Instant` or `rand` (01 §1.2).
- **Secrets:** use `secrecy`/`zeroize` types, never `String`, for tokens and client secrets.
- **Dependencies (M21):** adding or upgrading a crate needs the user's OK (it's a network install), a `cargo deny check` pass, and a note of why it is needed. Prefer crates already in the tree. New crates are recorded for `cargo vet` once that is set up (phase 30).
- **Layout:** crates live in `crates/<name>/`, `xtask/` holds the build tasks, and built-in modules live in `modules/<id>/`. Unit tests sit next to the code; golden and fixture tests go in `tests/`. Regenerate goldens only with `UPDATE_GOLDEN=1`.
- **Docs:** public items get rustdoc with their IDs (`/// Implements AN17 (spec §2 N-TIE).`).
- **wasm32:** `model` and `render-core` must keep building for `wasm32-unknown-unknown` (`cargo build -p render-core --target wasm32-unknown-unknown`).
