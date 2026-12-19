# Developer notes

Notes for people working on Camilla itself, as opposed to the feature docs in `docs/features/`.

## Checks

Run the whole local CI suite with:

```sh
cargo xtask ci
```

It runs, in order, and stops at the first failure:

1. `cargo fmt --all --check`
2. `cargo clippy --workspace --all-targets --locked -- -D warnings`
3. `cargo test --workspace --locked`
4. `python3 -I planning/design/annotation_ref/annref.py test` (the annotation oracle)

The toolchain is pinned in `rust-toolchain.toml`. Dev runs of `camilla` use a throwaway data directory (`CAMILLA_DATA_DIR`, for example `./.camilla-dev/`), never the real one.

## Crates

[crates.md](crates.md) lists the workspace crates, their responsibilities and layering, and the data folder layout.

## render-core

- [entry-model.md](entry-model.md): the entry model JSON.
- [sanitizer.md](sanitizer.md): the sanitizer's profiles, reserved vocabulary, canonical form and budgets.

## ui/ workspace

[ui.md](ui.md): the pnpm workspace in `ui/`, `cargo xtask ui` (pnpm inside a pinned container, 04 M21), the install settings and the M21 check.

[preview.md](preview.md): the live preview: the worker, the budgets, the sandboxed frame, the browser glue, the dev page and the end-to-end tests.
