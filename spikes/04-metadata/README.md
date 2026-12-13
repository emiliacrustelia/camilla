# Phase 04 spike: metadata detection and lossless strip (S12)

Throwaway code for spike S12 (01 §3.4, DEC-14 D10, 04 T6.5 and M12(b)). The durable result is the report `planning/spikes/S12-metadata-strip.md`. This folder is its own Cargo workspace with its own lockfile, outside the root workspace.

## What is here

| Path | What it holds |
|---|---|
| `src/tiff.rs` | EXIF scanner and in-place scrubber, minimal Orientation-only EXIF |
| `src/xmp.rs` | XMP scanner and same-length blanker |
| `src/iptc.rs` | IPTC-IIM in Photoshop resources: scan and dataset removal |
| `src/jpeg.rs`, `src/png.rs`, `src/webp.rs`, `src/heif.rs` | Container readers and rewriters |
| `src/verify.rs` | Pixel hashes, coded-data hashes, exiftool and sips wrappers |
| `src/crates_eval.rs` | The candidate crates run on the same fixtures |
| `src/report.rs` | `run-all`: writes `results/` |
| `scripts/make-fixtures.sh` | Rebuilds `fixtures/` (needs exiftool and macOS sips) |
| `fixtures/` | 64x48 synthetic images with fake metadata, plus an exiftool dump of each |
| `results/` | `s12-results.json`, `s12-results.md`, exiftool dumps of the stripped files |
| `tests/s12.rs` | Fixture tests; they need neither exiftool nor sips |

All metadata in the fixtures is fake: owner "Test Owner", serials `SN-TEST-0001` and `LENS-TEST-0002`, GPS 0.5 N 25.5 W (open ocean), city "Testville", country "Testland".

## Commands

Run them from this folder, with `~/.cargo/bin` on `PATH`.

```sh
cargo test --locked --offline
cargo clippy --locked --offline --all-targets -- -D warnings
cargo fmt --check

./scripts/make-fixtures.sh                    # rebuild fixtures/ (exiftool, sips)
cargo run --locked --offline -- run-all       # rebuild results/ from fixtures/ (exiftool, sips)

cargo run --locked --offline -- detect fixtures/sensitive.jpg
cargo run --locked --offline -- strip fixtures/sensitive.jpg out/s.jpg            # approach (a)
cargo run --locked --offline -- strip --replace fixtures/sensitive.jpg out/s.jpg  # approach (b)
cargo run --locked --offline -- verify fixtures/sensitive.jpg out/s.jpg
```

`strip` also takes `--author` (remove Artist, Copyright, dc:creator, IPTC By-line) and `--makernote`. Scratch output goes to `out/`, which git ignores.

## Versions

Rust 1.100.1 (root `rust-toolchain.toml`). Crates: img-parts 0.4.2, kamadak-exif 0.6.2, little_exif 0.6.23, nom-exif 3.8.0, image 0.25.10 (jpeg, png, webp only), sha2 0.11.3. Tools: exiftool 13.68, macOS sips.
