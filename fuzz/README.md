# render-core fuzz target

One target, `entry`, feeds any text to render-core (04 T4.6; phase 08 decision F). It checks that no export panics, and that a valid entry keeps AN12, RT2 and RT3. The check is `render_core::selfcheck::check`, behind render-core's `selfcheck` feature.

This crate is outside the Cargo workspace and has its own `Cargo.lock`. CI only checks that it builds (`cargo xtask ci`, and the `lint` job). The same check runs on every CI run as render-core's proptest (`selfcheck` tests), on generated entries and on arbitrary text. The proptest uses a fixed seed, so CI runs are repeatable. To soak it with other seeds, set `PROPTEST_RNG_SEED` and `PROPTEST_CASES`:

```bash
PROPTEST_RNG_SEED=12345 PROPTEST_CASES=8192 cargo test -p render-core --release --locked --lib selfcheck
```

A failing case is saved to `crates/render-core/proptest-regressions/` and replayed first on later runs; commit that file with the fix.

## Running it

Running the fuzzer needs `cargo-fuzz` and a nightly toolchain. Both are network installs, so ask before installing them (04 M21). Phase 30 adds the nightly CI run.

```bash
cargo +nightly fuzz run entry
```

A crash leaves its input in `fuzz/artifacts/entry/`. To keep a finding, add it as a named test in `crates/render-core/src/write/tests.rs` or `crates/render-core/src/selfcheck/tests.rs`.

## Licence

`libfuzzer-sys` is `(MIT OR Apache-2.0) AND NCSA`. NCSA is libFuzzer's own permissive licence. The workspace's `cargo deny check` doesn't cover this crate.
