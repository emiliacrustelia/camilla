# S12 · Lossless removal of location and camera metadata

Phase: 04 · Date: 2026-12-13 · Verdict: confirmed with changes

## Question

00 "Early spikes" #12: "Lossless removal of location/camera metadata for JPEG, PNG, WebP and HEIC."

01 §3.4 (DEC-14 D10, R7 as amended):

> The service scans images at upload and again at pre-flight for EXIF GPS, XMP/IPTC location, owner names and camera or lens serial numbers. It warns, and offers **"Strip location and camera data"**: a lossless rewrite that removes those metadata segments and leaves pixels and orientation untouched.

04 M12(b) verification: "a GPS JPEG raises the warning and strips losslessly".

The phase prompt asks, per format:

- **(a) Detection:** of GPS, XMP/IPTC location, owner names, and camera or lens serials.
- **(b) Removal:** of only those, with a byte-identical pixel hash and orientation kept.
- **Crates:** candidates checked against `deny.toml`, or a custom segment rewriter.
- **HEIC:** warn-only as a PROPOSAL if there is no lossless pure-Rust path.

## Why it matters

- **T6.5:** photo GPS and device serials get published. It was re-rated from High to Medium on the strength of D10's warning and lossless strip.
- **Phase 13:** builds the scanner and the strip with "the S12 method".
- **Phase 14:** builds the upload endpoint, which returns metadata findings, and `…/strip-metadata`.
- **Phase 25:** builds the Save dialog's metadata warnings.

## Setup

| Item | Version |
|---|---|
| OS | macOS (Darwin 25.6), Apple silicon |
| Rust | 1.100.1 (pinned toolchain) |
| `img-parts` | 0.4.2 (MIT/Apache-2.0) |
| `kamadak-exif` | 0.6.2 (BSD-2-Clause) |
| `little_exif` | 0.6.23 (MIT/Apache-2.0) |
| `nom-exif` | 3.8.0 (MIT, from `license-file`; cargo-deny warns that the manifest has no `license` field) |
| `image` | 0.25.10, default features off, `jpeg`, `png`, `webp` (for pixel hashes) |
| `sha2` | 0.11.3 |
| exiftool | 13.68 (Homebrew): writes the fixtures and checks the results independently |
| `sips` | macOS built-in: makes the HEIC fixtures and decodes HEIC for the pixel check |

All six crates were approved by the user on 2026-12-13 (04 M21), and they pass `cargo deny` (licences, bans, sources) against the root `deny.toml`.

**Code:** `spikes/04-metadata/`, its own Cargo workspace.
- **Payload scanners and rewriters:** `src/tiff.rs` (EXIF), `src/xmp.rs`, `src/iptc.rs`.
- **Container code:** `src/jpeg.rs`, `src/png.rs`, `src/webp.rs`, `src/heif.rs`.
- **Checks:** `src/verify.rs` holds the checks, and `src/crates_eval.rs` runs the candidate crates on the same files.

## Method

1. **Fixtures** (`scripts/make-fixtures.sh`, byte-identical across two runs):
   - **Base image:** a 64x48 synthetic image, written with `image` as PNG, JPEG and lossless WebP. `sips` converts it to HEIC.
   - **Fake metadata, written with exiftool:**
     - EXIF GPS: 0.5 N, 25.5 W, open ocean;
     - `BodySerialNumber` `SN-TEST-0001` and `LensSerialNumber` `LENS-TEST-0002`;
     - `CameraOwnerName` "Test Owner";
     - Make, Model and LensModel;
     - `Artist` and `Copyright`;
     - `Orientation` = 6.
   - **XMP:** location, serial and owner fields in the `exif`, `aux`, `exifEX`, `photoshop`, `Iptc4xmpCore` and `Iptc4xmpExt` namespaces.
   - **IPTC location:** in JPEG (APP13) and PNG (zTXt). exiftool won't write IPTC to WebP or HEIC.
   - **ICC profile:** added to JPEG, PNG and WebP.
   - **HEIC:** also carries `irot` = 3.
   - **Extra cases:** a PNG with EXIF in a "Raw profile type exif" text chunk, and a clean control file per format (Orientation only).
2. **Detect:** pure-Rust scanners for each container:
   - **JPEG:** APP1 Exif and XMP, APP13 IPTC.
   - **PNG:** `eXIf`, `iTXt` XMP, `tEXt`/`zTXt` raw profiles.
   - **WebP:** `EXIF` and `XMP ` chunks.
   - **HEIC:** the `Exif` item and the XMP `mime` item, located through `meta`/`iinf`/`iloc`.
3. **Strip:** two custom approaches, plus the candidate crates:
   - **(a) Scrub:** remove only the sensitive entries.
     - **EXIF:** edited in place at the same length. The GPS IFD pointer and the owner and serial entries are dropped, each IFD is compacted, and freed bytes are zeroed. MakerNote offsets stay valid.
     - **XMP:** matched properties are blanked with spaces, so the packet keeps its length.
     - **IPTC:** location datasets are removed.
   - **(b) Replace:** drop the EXIF, XMP and IPTC containers and insert a minimal EXIF holding only Orientation.
   - **HEIC, both approaches:** the Exif and XMP item payloads are overwritten in place with data of the same length, so no `iloc` offset moves.
4. **Verify each output:**
   - **Pixels:** decoded RGBA8 sha256 equal. JPEG, PNG and WebP are decoded with `image`; HEIC is decoded with `sips` to PNG.
   - **Coded data:** byte-identical, meaning:
     - JPEG first SOS to EOI;
     - PNG IDAT;
     - WebP VP8/VP8L/ALPH;
     - HEIC coded items with `hvcC`, `ispe`, `colr`, `irot`, and every byte outside the metadata extents.
   - **Orientation:** unchanged, checked with the spike's parser and with exiftool.
   - **Residuals:** exiftool reports no GPS, location, owner or serial field.
   - **Clean files:** pass through byte-identical.

**Reproduce:**
- `cd spikes/04-metadata && cargo test --locked --offline` runs 35 tests, which need neither exiftool nor sips.
- `cargo run --locked --offline -- run-all` writes `results/s12-results.{json,md}`; it needs exiftool and sips.
- `./scripts/make-fixtures.sh` rebuilds the fixtures.

## Results

### Detection

| Fixture | GPS | Location | Owner | Serial | Author (Artist, Copyright, creator, rights, By-line) |
|---|---|---|---|---|---|
| JPEG (7110 B) | 10 | 11 | 3 | 6 | 6 |
| PNG (3747 B) | 10 | 11 | 3 | 6 | 6 |
| WebP (5836 B) | 10 | 6 | 3 | 6 | 4 |
| HEIC (6299 B) | 10 | 6 | 3 | 6 | 4 |
| PNG raw-profile EXIF (1641 B) | 7 | 0 | 1 | 2 | 2 |
| Clean controls (4 formats) | 0 | 0 | 0 | 0 | 0 |

### Strip, approach (a) scrub

Every row passed every check: pixels equal, coded data equal, orientation kept, no residual sensitive fields per exiftool, no new exiftool warnings.

| Fixture | Pixels equal (how) | Coded data equal | Orientation after | Non-sensitive metadata lost | Size |
|---|---|---|---|---|---|
| JPEG | yes (`image`) | yes (SOS..EOI) | EXIF 6 | none (ICC kept) | 7110 → 7040 |
| PNG | yes (`image`) | yes (IDAT) | EXIF 6 | none (ICC kept) | 3747 → 3749 (IPTC zTXt rewritten as tEXt) |
| PNG raw-profile | yes | yes | none before or after | none | 1641 → 1641 |
| WebP | yes (`image`) | yes (VP8L) | EXIF 6 | none (ICC kept) | 5836 → 5836 |
| HEIC | yes (`sips` decode) | yes (items, properties, every byte outside metadata) | EXIF 6, `irot` 3 | none | 6299 → 6299 |
| Clean controls | yes | yes | EXIF 6 (and `irot` 3) | none | byte-identical |

The author fields (Artist, Copyright, dc:creator, dc:rights, IPTC By-line) are kept by (a); a `--author` switch removes them.

### Strip, approach (b) replace

It also passed every check, but the files lose Make, Model, LensModel, ExifVersion, ColorSpace, the resolution tags, `dc:title` and IPTC ObjectName. On JPEG, exiftool adds a new warning (required IFD0 tag YCbCrPositioning missing). Sizes: JPEG 7110 → 1671, PNG 3747 → 733, WebP 5836 → 642, HEIC unchanged.

### Candidate crates

| Crate | Reads EXIF | Reads XMP or IPTC location | Writes | Verdict |
|---|---|---|---|---|
| `kamadak-exif` | all four formats; not PNG raw profiles | no | experimental writer re-serializes the whole TIFF: pixels intact, but the layout is normalized (WebP clean file 354 → 346 B) and MakerNote offsets would not survive | good reader, not a lossless writer |
| `nom-exif` | all four formats; serial and owner tags by numeric code only | no | no | reader only |
| `little_exif` | all four formats, raw profiles included | no | **WebP:** overwrites the last 8 bytes of the VP8L bitstream, so the file no longer decodes. **PNG:** moves EXIF into a zTXt raw profile, so browsers lose the orientation. **JPEG:** leaves an empty GPS IFD. **HEIC:** correct, but rewrites the file | not usable for writing |
| `img-parts` | containers only (JPEG, PNG, WebP; no HEIC) | no | approach (b) works on JPEG and PNG. On WebP it leaves the VP8X XMP flag set after removing the chunk, and the decoder refuses the file | optional for JPEG and PNG, adds little |

**No crate reads XMP or IPTC location.** The scanner needs its own XMP and IPTC code in any case.

## Verdict

**Confirmed with changes.** A pure-Rust, lossless strip works for all four formats, **HEIC included**, so no warn-only PROPOSAL for HEIC is needed and D10 holds as written.

**The method that works everywhere** is a small custom rewriter, approach (a), about 1.5k lines of non-test code in the spike:
- It removes only the sensitive entries inside each payload, at the same length.
- For HEIC it overwrites the Exif and XMP item payloads in place, so no `iloc` offset moves.
- The pixels and the coded image data are byte-identical, and orientation is kept (EXIF, and `irot`/`imir` for HEIC).
- exiftool confirms that no GPS, location, owner or serial field is left.

**None of the candidate crates is enough:** they read EXIF only, and their writers either re-serialize the EXIF (losing MakerNote offsets) or corrupt files.

**Product decisions left:**
1. Approach (a), which removes only the sensitive entries and keeps Make, Model, ICC and the like, versus (b), which matches "removes those metadata segments" literally but drops unrelated metadata.
2. Whether author credit fields count as "owner names".
3. Whether MakerNote counts as "camera data".
4. What to do with data after a JPEG's end marker.

## Design impact

| Doc § | Change | Kind (PROPOSAL/CONFLICT) | Affects phases |
|---|---|---|---|
| 01 §3.4 (D10) | Implement the strip as approach (a): remove only the sensitive entries inside the EXIF, XMP and IPTC payloads, at the same length, rather than whole segments; for HEIC, overwrite the item payloads in place. Wording: "removes those metadata fields" instead of "segments" | PROPOSAL | 13 |
| 01 §3.4 (D10) | Owner names = `CameraOwnerName` and XMP `aux:OwnerName`/`exifEX:CameraOwnerName`. Author credit (`Artist`, `Copyright`, `dc:creator`, `dc:rights`, IPTC By-line) is listed in the warning as "author credit" but kept unless the author ticks it | PROPOSAL | 13, 14, 25 |
| 01 §3.4 (D10) | "Camera data" includes the EXIF MakerNote: vendor blobs can hold serials that no generic parser can find. Strip removes it by default (the spike keeps it unless `--makernote` is given; no fixture has a MakerNote, only a unit test) | PROPOSAL | 13 |
| 01 §3.4 (D10) | Data after the JPEG end marker (MPF secondary images, motion-photo video) can carry its own EXIF and GPS. The spike's scanner reports it as a trailer finding but doesn't strip it. Proposed: the strip removes the trailer, which leaves the primary image's pixels unchanged | PROPOSAL | 13 |
| 01 §3.4, 04 M12(b) verification | Extend "a GPS JPEG raises the warning and strips losslessly" to all four formats, using fixtures like this spike's (pixel hash, coded-data bytes, orientation, no residuals) | PROPOSAL | 13 |
| Phase 13 dependencies (04 M21) | The product code needs an XML parser for XMP (the spike blanks matched text; a real parser is safer) and an inflate crate for compressed PNG text chunks. Both are new to the root workspace and need the user's OK in phase 13 | PROPOSAL | 13 |

There is no CONFLICT. HEIC needs no change to D10.

## Fallback (if refuted)

The fallback in the phase prompt, HEIC warn-only, was not needed.

## Follow-ups

- **The user decides:** (a) or (b), author credit, MakerNote and the JPEG trailer.
- **Phase 13, not covered by the spike's fixtures:**
  - real camera files with MakerNotes and MPF trailers;
  - Extended XMP, where blanking leaves the `HasExtendedXMP` MD5 stale;
  - XMP in UTF-16, and compressed XMP in HEIC;
  - compressed PNG text chunks after IDAT.
- **Phase 13:** when IPTC changes, the strip drops the Photoshop IPTC digest resource. Check that Photoshop and Lightroom still read such files.

## Sources

- `planning/design/01-system-architecture.md` §3.4.
- `planning/ARCHITECTURE_NOTES.md` DEC-14 D10.
- `planning/design/04-stride-threat-model.md` T6.5, M12.
- Specifications as implemented in the spike:
  - Exif 2.32 (TIFF IFDs, GPS IFD, tags 0xA430–0xA435);
  - XMP Part 3 (embedding in JPEG, PNG, WebP);
  - IPTC IIM 4.2 (datasets 2:90–2:101 in Photoshop resource 0x0404);
  - PNG 3rd edition (`eXIf`);
  - WebP container (RIFF, VP8X flags);
  - ISO/IEC 23008-12 HEIF (`meta`, `iinf`, `iloc`, `irot`, `imir`).
- `spikes/04-metadata/results/s12-results.md` (every fixture and approach, including the crate runs).
