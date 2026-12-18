//! Synthetic HEIC structures the S12 fixtures don't have: Exif in `idat`,
//! a compressed XMP item, `imir`, and metadata extents that would let a
//! strip touch other bytes (DEC-19, 04 M12(b), S12 follow-ups).
#![allow(clippy::expect_used)]

mod common;

use common::*;
use media_meta::{FindingKind, Format, MetaError, StripOptions, orientation, scan, strip};

/// EXIF with orientation 6, a serial and a GPS latitude.
fn camera_tiff() -> Vec<u8> {
    tiff(
        false,
        vec![short(0x0112, 6, false), ascii(0x013B, "Test Artist")],
        vec![ascii(0xA431, "SN-TEST-0001")],
        vec![ascii(0x0001, "N")],
    )
}

fn xmp_gps() -> Vec<u8> {
    xmp_packet(&[
        (NS_EXIF, "exif", "GPSLatitude", "0,30.0N"),
        (NS_DC, "dc", "format", "image/heic"),
    ])
}

/// The coded image: bytes that must never change.
fn hvc1() -> HeifItem {
    HeifItem::new(1, b"hvc1", (0u8..=250).collect())
}

/// The bytes of every item, by the offsets `heic` laid out.
fn item_at(b: &[u8], data: &[u8]) -> usize {
    b.windows(data.len())
        .position(|w| w == data)
        .expect("item data")
}

#[test]
fn dec19_heic_exif_in_idat_and_xmp_in_mdat_are_stripped_in_place() {
    let mut exif = HeifItem::exif(2, &camera_tiff());
    exif.in_idat = true;
    let items = [hvc1(), exif, HeifItem::xmp(3, xmp_gps(), "")];
    let src = heic(&items, 1, Some(1), Some(1));
    assert_eq!(Format::sniff(&src), Some(Format::Heic));
    let found = scan(&src).expect("scan");
    let kinds: Vec<FindingKind> = found.iter().map(|f| f.kind).collect();
    assert!(kinds.contains(&FindingKind::Serial));
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == FindingKind::Location)
            .count(),
        2
    );

    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_eq!(out.len(), src.len());
    let left = scan(&out).expect("rescan");
    assert!(left.iter().all(|f| f.kind == FindingKind::AuthorCredit));
    let image = item_at(&src, &items[0].data);
    assert_eq!(out[image..image + 251], src[image..image + 251]);
    let o = orientation(&out).expect("orientation");
    assert_eq!(
        (o.exif, o.heif_rotation, o.heif_mirror),
        (Some(6), Some(1), Some(1))
    );
    assert_eq!(orientation(&src), Ok(o));
}

#[test]
fn dec19_heic_compressed_xmp_item_is_scanned_but_not_stripped() {
    let z = zlib_stored(&xmp_gps());
    let src = heic(&[hvc1(), HeifItem::xmp(3, z, "deflate")], 1, None, None);
    let found = scan(&src).expect("scan");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].container, "XMP item");
    assert_eq!(
        strip(&src, StripOptions::default()),
        Err(MetaError::Unsupported("compressed HEIF XMP item"))
    );
    // With nothing to remove in it, the strip is fine.
    let clean = zlib_stored(&xmp_packet(&[(NS_DC, "dc", "format", "image/heic")]));
    let src = heic(&[hvc1(), HeifItem::xmp(3, clean, "deflate")], 1, None, None);
    assert_eq!(strip(&src, StripOptions::default()).as_ref(), Ok(&src));
    // Other encodings are not read.
    let src = heic(&[hvc1(), HeifItem::xmp(3, xmp_gps(), "br")], 1, None, None);
    assert_eq!(
        scan(&src),
        Err(MetaError::Unsupported("HEIF XMP content encoding"))
    );
}

#[test]
fn m9_heic_metadata_overlapping_image_data_is_refused() {
    let mut exif = HeifItem::exif(2, &camera_tiff());
    let probe = heic(&[hvc1(), exif.clone()], 1, None, None);
    // Claim the Exif item starts inside the coded image.
    exif.claim_at = Some(item_at(&probe, &hvc1().data) as u32 + 10);
    let src = heic(&[hvc1(), exif], 1, None, None);
    let want = MetaError::Malformed("HEIF metadata extents overlap");
    assert_eq!(scan(&src), Err(want));
    assert_eq!(strip(&src, StripOptions::default()), Err(want));
}

#[test]
fn m9_heic_metadata_outside_mdat_is_refused() {
    let mut exif = HeifItem::exif(2, &[0; 8]);
    // Point the Exif item at the file's own boxes.
    exif.claim_at = Some(0);
    let src = heic(&[hvc1(), exif], 1, None, None);
    assert_eq!(
        scan(&src),
        Err(MetaError::Unsupported("HEIF metadata outside mdat"))
    );
}

#[test]
fn m9_heic_structure_errors() {
    // No top-level meta: metadata could be elsewhere, so fail closed.
    let no_meta = [bmff(b"ftyp", b"heic\0\0\0\0mif1heic"), bmff(b"mdat", b"x")].concat();
    assert_eq!(
        scan(&no_meta),
        Err(MetaError::Unsupported("HEIF without a top-level meta box"))
    );
    // An Exif item without a location: its iloc entry names item 9.
    let src = heic(&[hvc1(), HeifItem::exif(2, &camera_tiff())], 1, None, None);
    let mut bad = src.clone();
    let at = item_at(&bad, &[0, 2, 0, 0, 0, 0, 0, 1]);
    bad[at + 1] = 9;
    assert_eq!(scan(&bad), Err(MetaError::Malformed("HEIF item location")));
    // An Exif item whose TIFF offset points past its payload: item 1 is
    // now the Exif item, and its first bytes are 00 01 02 03.
    let src = heic(&[hvc1()], 1, None, None);
    let at = item_at(&src, b"hvc1\0");
    let mut bad = src.clone();
    bad[at..at + 4].copy_from_slice(b"Exif");
    assert_eq!(scan(&bad), Err(MetaError::Malformed("HEIF Exif item")));
    // AVIF is not HEIC.
    let mut avif = src.clone();
    avif[8..12].copy_from_slice(b"avif");
    avif[16..20].copy_from_slice(b"avif");
    avif[20..24].copy_from_slice(b"avif");
    assert_eq!(scan(&avif), Err(MetaError::UnknownFormat));
}
