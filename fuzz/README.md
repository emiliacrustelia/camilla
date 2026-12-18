# Fuzz targets

| Target | Feeds any text to | Checks |
|---|---|---|
| `entry` | render-core's exports (04 T4.6; phase 08 decision F) | No export panics, and a valid entry keeps AN12, RT2 and RT3. The check is `render_core::selfcheck::check`, behind render-core's `selfcheck` feature. |
| `sanitize_module`, `sanitize_excerpt`, `sanitize_svg` | The sanitizer's three profiles (04 M6, M9; phase 09) | No panic, and whatever `sanitize` returns is its own fixed point and passes `assert_policy`. |
| `media_meta` | media-meta's `scan`, `orientation` and `strip`, with and without author credit (04 M12(b), M9; phase 13) | No panic, no strip fails its own check, and a strip that succeeds rescans clean, keeps the orientation and is idempotent. |

This crate is outside the Cargo workspace and has its own `Cargo.lock`. CI only checks that it builds (`cargo xtask ci`, and the `lint` job). The same checks run on every CI run as render-core's proptests: `selfcheck` on generated entries and on arbitrary text, and `tests/sanitizer/idempotence.rs` on 10,000 generated inputs per profile. The proptest uses a fixed seed, so CI runs are repeatable. To soak it with other seeds, set `PROPTEST_RNG_SEED` and `PROPTEST_CASES`:

```bash
PROPTEST_RNG_SEED=12345 PROPTEST_CASES=8192 cargo test -p render-core --release --locked --lib selfcheck
```

A failing case is saved to `crates/render-core/proptest-regressions/` and replayed first on later runs; commit that file with the fix.

For `media_meta`, the always-run check is `crates/media-meta/tests/malformed.rs`: every truncation and a sweep of byte mutations of each S12 fixture, with the same assertions.

## Running it

Running the fuzzer needs `cargo-fuzz` and a nightly toolchain. Both are network installs, so ask before installing them (04 M21). Phase 30 adds the nightly CI run.

```bash
cargo +nightly fuzz run entry
```

```bash
cargo +nightly fuzz run sanitize_module
```

```bash
cargo +nightly fuzz run media_meta
```

Seed `media_meta` with the S12 fixtures in `crates/media-meta/tests/fixtures/`.

A crash leaves its input in `fuzz/artifacts/<target>/`. To keep a finding, add it as a named test: for `entry` in `crates/render-core/src/write/tests.rs` or `crates/render-core/src/selfcheck/tests.rs`, for the sanitizer in `crates/render-core/src/sanitize/tests.rs` or `crates/render-core/tests/sanitizer/`; for `media_meta` in `crates/media-meta/tests/malformed.rs`.

## Licence

`libfuzzer-sys` is `(MIT OR Apache-2.0) AND NCSA`. NCSA is libFuzzer's own permissive licence. The workspace's `cargo deny check` doesn't cover this crate.
