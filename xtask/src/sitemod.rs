//! `.sitemod` packages for the test modules (01 §2.1; phase 13 decision H).
//!
//! A package is a zip archive. [`write`] stores every file uncompressed,
//! sorted by name, with the same timestamp (1980-01-01 00:00) and unix
//! mode 0644, so the same files always give the same bytes and the same
//! sha256: the site fixtures' `modules.lock` pins those hashes, on every
//! OS. No folder entries are written; the module host's reader
//! (`module_host::package::read_package`) accepts stored entries.

/// A zip archive of `files` (name, bytes), sorted by name.
///
/// Names must be relative `/`-separated paths; sizes and the archive must
/// stay under 4 GiB (no zip64), which test modules always do.
pub fn write(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in sorted {
        let offset = u32_of(out.len(), "the package")?;
        let size = u32_of(data.len(), name)?;
        let name_len = u16::try_from(name.len()).map_err(|_| format!("{name}: name too long"))?;
        let crc = crc32(data);
        // Local file header.
        out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        out.extend_from_slice(&10_u16.to_le_bytes()); // version needed: 1.0
        out.extend_from_slice(&FLAGS.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes()); // stored
        out.extend_from_slice(&0_u16.to_le_bytes()); // time 00:00:00
        out.extend_from_slice(&DATE_1980_01_01.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes()); // no extra field
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // Central directory header.
        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        central.extend_from_slice(&MADE_BY_UNIX.to_le_bytes());
        central.extend_from_slice(&10_u16.to_le_bytes());
        central.extend_from_slice(&FLAGS.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&DATE_1980_01_01.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&[0; 8]); // extra, comment, disk, internal attributes
        central.extend_from_slice(&REGULAR_0644.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let count = u16::try_from(files.len()).map_err(|_| "too many files".to_owned())?;
    let central_at = u32_of(out.len(), "the package")?;
    let central_len = u32_of(central.len(), "the central directory")?;
    out.extend_from_slice(&central);
    // End of central directory.
    out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // this disk, the directory's disk
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_len.to_le_bytes());
    out.extend_from_slice(&central_at.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes()); // no comment
    Ok(out)
}

/// General-purpose flags: bit 11, names are UTF-8.
const FLAGS: u16 = 1 << 11;
/// 1980-01-01 in MS-DOS date format: (year - 1980) << 9 | month << 5 | day.
const DATE_1980_01_01: u16 = (1 << 5) | 1;
/// "Made by" unix (3), zip 2.0, so readers take the mode below.
const MADE_BY_UNIX: u16 = (3 << 8) | 20;
/// External attributes: a regular file, mode 0644, in the high 16 bits.
const REGULAR_0644: u32 = 0o100_644 << 16;

fn u32_of(n: usize, what: &str) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| format!("{what} is 4 GiB or more"))
}

/// CRC-32 (IEEE 802.3, reflected, polynomial 0xEDB88320), as zip uses it.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    /// Phase 13 H: the same files give the same bytes in any order, and
    /// the archive's structure is where a reader looks for it.
    #[test]
    fn h_packages_are_deterministic_and_well_formed() {
        let files = vec![
            ("schema.json".to_owned(), b"{}".to_vec()),
            ("module.toml".to_owned(), b"[module]\n".to_vec()),
            ("assets/icon.svg".to_owned(), b"<svg/>".to_vec()),
        ];
        let mut reversed = files.clone();
        reversed.reverse();
        let a = write(&files).unwrap();
        assert_eq!(a, write(&reversed).unwrap());
        assert_eq!(&a[..4], b"PK\x03\x04");
        // The first entry is the first name in sorted order.
        assert_eq!(&a[30..45], b"assets/icon.svg");
        let eocd = a.len() - 22;
        assert_eq!(&a[eocd..eocd + 4], b"PK\x05\x06");
        assert_eq!(u16::from_le_bytes([a[eocd + 10], a[eocd + 11]]), 3);
        let at = u32::from_le_bytes([a[eocd + 16], a[eocd + 17], a[eocd + 18], a[eocd + 19]]);
        assert_eq!(&a[at as usize..at as usize + 4], b"PK\x01\x02");
    }
}
