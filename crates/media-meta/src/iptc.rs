//! IPTC-IIM inside Photoshop image resources: JPEG APP13 and PNG raw
//! profiles (S12, DEC-19, 04 M12(b)).
//!
//! The sensitive datasets are removed and the IIM block is rebuilt without
//! them, so it gets shorter. The IPTC digest resource (0x0425), an MD5 of
//! the old block, is then dropped: it would no longer match, and Photoshop
//! treats a missing digest like a changed one.

use std::ops::Range;

use crate::{Finding, FindingKind, MetaError, StripOptions};

/// The signature before the resources in JPEG APP13.
pub(crate) const PHOTOSHOP_SIG: &[u8] = b"Photoshop 3.0\0";
/// The largest IPTC block read: 16 MiB.
const MAX_IPTC: usize = 16 << 20;
const RES_IPTC: u16 = 0x0404;
const RES_IPTC_DIGEST: u16 = 0x0425;

/// The finding a record 2 dataset gives (01 §3.4, DEC-19).
fn classify(record: u8, dataset: u8) -> Option<(FindingKind, &'static str)> {
    if record != 2 {
        return None;
    }
    Some(match dataset {
        26 => (FindingKind::Location, "2:26 ContentLocationCode"),
        27 => (FindingKind::Location, "2:27 ContentLocationName"),
        90 => (FindingKind::Location, "2:90 City"),
        92 => (FindingKind::Location, "2:92 Sub-location"),
        95 => (FindingKind::Location, "2:95 Province-State"),
        100 => (FindingKind::Location, "2:100 Country-PrimaryLocationCode"),
        101 => (FindingKind::Location, "2:101 Country-PrimaryLocationName"),
        80 => (FindingKind::AuthorCredit, "2:80 By-line"),
        85 => (FindingKind::AuthorCredit, "2:85 By-lineTitle"),
        116 => (FindingKind::AuthorCredit, "2:116 CopyrightNotice"),
        118 => (FindingKind::AuthorCredit, "2:118 Contact"),
        _ => return None,
    })
}

/// One IIM dataset: its record, number and whole encoded bytes.
struct DataSet {
    record: u8,
    dataset: u8,
    raw: Range<usize>,
}

fn datasets(iim: &[u8]) -> Result<Vec<DataSet>, MetaError> {
    if iim.len() > MAX_IPTC {
        return Err(MetaError::Limit("IPTC block"));
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < iim.len() {
        if iim[i] != 0x1C {
            // Trailing NUL padding is common; anything else is malformed.
            if iim[i..].iter().all(|&b| b == 0) {
                break;
            }
            return Err(MetaError::Malformed("IPTC dataset"));
        }
        let hdr = iim
            .get(i..i + 5)
            .ok_or(MetaError::Truncated("IPTC dataset"))?;
        let (record, dataset) = (hdr[1], hdr[2]);
        let len16 = u16::from_be_bytes([hdr[3], hdr[4]]);
        let (head, len) = if len16 & 0x8000 != 0 {
            // Extended length: the next n bytes hold it.
            let n = usize::from(len16 & 0x7FFF);
            if n == 0 || n > 4 {
                return Err(MetaError::Malformed("IPTC dataset length"));
            }
            let lb = iim
                .get(i + 5..i + 5 + n)
                .ok_or(MetaError::Truncated("IPTC dataset"))?;
            (
                5 + n,
                lb.iter().fold(0usize, |a, &b| (a << 8) | usize::from(b)),
            )
        } else {
            (5, usize::from(len16))
        };
        let end = i
            .checked_add(head)
            .and_then(|x| x.checked_add(len))
            .filter(|&e| e <= iim.len())
            .ok_or(MetaError::Truncated("IPTC dataset"))?;
        out.push(DataSet {
            record,
            dataset,
            raw: i..end,
        });
        i = end;
    }
    Ok(out)
}

/// One Photoshop image resource.
struct Resource {
    id: u16,
    /// The whole resource, padding included.
    raw: Range<usize>,
    /// Signature, id and padded name.
    head: Range<usize>,
    data: Range<usize>,
}

fn resources(irb: &[u8]) -> Result<Vec<Resource>, MetaError> {
    if irb.len() > MAX_IPTC {
        return Err(MetaError::Limit("Photoshop resources"));
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < irb.len() {
        let Some(hdr) = irb.get(i..i + 7) else {
            if irb[i..].iter().all(|&b| b == 0) {
                break;
            }
            return Err(MetaError::Truncated("Photoshop resource"));
        };
        if !matches!(&hdr[0..4], b"8BIM" | b"PHUT" | b"AgHg" | b"DCSR" | b"MeSa") {
            if irb[i..].iter().all(|&b| b == 0) {
                break;
            }
            return Err(MetaError::Malformed("Photoshop resource"));
        }
        let id = u16::from_be_bytes([hdr[4], hdr[5]]);
        // A Pascal name, padded to an even length.
        let name_len = usize::from(hdr[6]);
        let size_at = i + 6 + (1 + name_len).next_multiple_of(2);
        let size = crate::bytes::be_u32_at(irb, size_at)
            .ok_or(MetaError::Truncated("Photoshop resource"))?;
        let size = crate::bytes::to_usize(size, "Photoshop resource")?;
        let d0 = size_at + 4;
        let d1 = d0
            .checked_add(size)
            .filter(|&e| e <= irb.len())
            .ok_or(MetaError::Truncated("Photoshop resource"))?;
        let end = (d1 + size % 2).min(irb.len());
        out.push(Resource {
            id,
            raw: i..end,
            head: i..size_at,
            data: d0..d1,
        });
        i = end;
    }
    Ok(out)
}

fn push_findings(iim: &[u8], container: &str, out: &mut Vec<Finding>) -> Result<(), MetaError> {
    for d in datasets(iim)? {
        if let Some((kind, name)) = classify(d.record, d.dataset) {
            out.push(Finding {
                kind,
                field: format!("IPTC {name}"),
                container: container.to_string(),
            });
        }
    }
    Ok(())
}

/// Lists the findings in a Photoshop resource block (after any
/// "Photoshop 3.0" signature).
pub(crate) fn scan_irb(
    irb: &[u8],
    container: &str,
    out: &mut Vec<Finding>,
) -> Result<(), MetaError> {
    for r in resources(irb)? {
        if r.id == RES_IPTC {
            push_findings(&irb[r.data], container, out)?;
        }
    }
    Ok(())
}

/// Lists the findings in an IPTC payload as PNG raw profiles hold it: a
/// resource block, with or without the "Photoshop 3.0" signature, or bare
/// IIM.
pub(crate) fn scan_any(p: &[u8], container: &str, out: &mut Vec<Finding>) -> Result<(), MetaError> {
    if let Some(irb) = p.strip_prefix(PHOTOSHOP_SIG) {
        scan_irb(irb, container, out)
    } else if p.first() == Some(&0x1C) {
        push_findings(p, container, out)
    } else {
        scan_irb(p, container, out)
    }
}

/// The IIM without the datasets `opts` removes, or `None` if there are
/// none.
fn scrub_iim(iim: &[u8], opts: StripOptions) -> Result<Option<Vec<u8>>, MetaError> {
    let mut out = Vec::with_capacity(iim.len());
    let mut changed = false;
    for d in datasets(iim)? {
        match classify(d.record, d.dataset) {
            Some((kind, _)) if opts.removes(kind) => changed = true,
            _ => out.extend_from_slice(&iim[d.raw]),
        }
    }
    Ok(changed.then_some(out))
}

/// The resource block with its IPTC rebuilt and the digest dropped, or
/// `None` if there is nothing to remove.
pub(crate) fn scrub_irb(irb: &[u8], opts: StripOptions) -> Result<Option<Vec<u8>>, MetaError> {
    let res = resources(irb)?;
    let mut new_iim = Vec::with_capacity(res.len());
    let mut changed = false;
    for r in &res {
        let n = if r.id == RES_IPTC {
            scrub_iim(&irb[r.data.clone()], opts)?
        } else {
            None
        };
        changed |= n.is_some();
        new_iim.push(n);
    }
    if !changed {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(irb.len());
    for (r, n) in res.iter().zip(new_iim) {
        match (r.id, n) {
            (RES_IPTC_DIGEST, _) => {}
            (_, Some(iim)) => {
                let size = u32::try_from(iim.len()).map_err(|_| MetaError::Limit("IPTC block"))?;
                out.extend_from_slice(&irb[r.head.clone()]);
                out.extend_from_slice(&size.to_be_bytes());
                out.extend_from_slice(&iim);
                if iim.len() % 2 == 1 {
                    out.push(0);
                }
            }
            (_, None) => out.extend_from_slice(&irb[r.raw.clone()]),
        }
    }
    Ok(Some(out))
}

/// [`scrub_irb`] or the IIM equivalent, for the payload shapes
/// [`scan_any`] reads.
pub(crate) fn scrub_any(p: &[u8], opts: StripOptions) -> Result<Option<Vec<u8>>, MetaError> {
    if let Some(irb) = p.strip_prefix(PHOTOSHOP_SIG) {
        Ok(scrub_irb(irb, opts)?.map(|v| [PHOTOSHOP_SIG, &v].concat()))
    } else if p.first() == Some(&0x1C) {
        scrub_iim(p, opts)
    } else {
        scrub_irb(p, opts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ds(record: u8, dataset: u8, v: &[u8]) -> Vec<u8> {
        let mut d = vec![0x1C, record, dataset];
        d.extend_from_slice(&(v.len() as u16).to_be_bytes());
        d.extend_from_slice(v);
        d
    }

    fn resource(id: u16, name: &[u8], data: &[u8]) -> Vec<u8> {
        let mut r = b"8BIM".to_vec();
        r.extend_from_slice(&id.to_be_bytes());
        r.push(name.len() as u8);
        r.extend_from_slice(name);
        if (1 + name.len()) % 2 == 1 {
            r.push(0);
        }
        r.extend_from_slice(&(data.len() as u32).to_be_bytes());
        r.extend_from_slice(data);
        if data.len() % 2 == 1 {
            r.push(0);
        }
        r
    }

    fn sample() -> (Vec<u8>, Vec<u8>) {
        let mut iim = ds(2, 0, &[0, 4]);
        iim.extend(ds(2, 5, b"Kept title"));
        iim.extend(ds(2, 90, b"Testville"));
        iim.extend(ds(2, 80, b"Test Artist"));
        iim.extend(ds(2, 101, b"Testland"));
        let mut irb = resource(0x03ED, b"", &[1; 16]);
        irb.extend(resource(RES_IPTC, b"IPTC", &iim));
        irb.extend(resource(RES_IPTC_DIGEST, b"", &[7; 16]));
        (iim, irb)
    }

    fn fields(irb: &[u8]) -> Vec<(FindingKind, String)> {
        let mut out = Vec::new();
        scan_irb(irb, "t", &mut out).expect("parse");
        out.into_iter().map(|f| (f.kind, f.field)).collect()
    }

    #[test]
    fn d10_iptc_location_found_and_removed_title_and_byline_kept() {
        let (_, irb) = sample();
        assert_eq!(
            fields(&irb),
            vec![
                (FindingKind::Location, "IPTC 2:90 City".into()),
                (FindingKind::AuthorCredit, "IPTC 2:80 By-line".into()),
                (
                    FindingKind::Location,
                    "IPTC 2:101 Country-PrimaryLocationName".into()
                ),
            ]
        );
        let out = scrub_irb(&irb, StripOptions::default())
            .expect("parse")
            .expect("changed");
        assert_eq!(
            fields(&out),
            vec![(FindingKind::AuthorCredit, "IPTC 2:80 By-line".into())]
        );
        let has = |needle: &[u8]| out.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"Kept title") && has(b"Test Artist"));
        assert!(!has(b"Testville") && !has(b"Testland"));
        // The resource name and the other resources are kept.
        assert!(has(b"\x04\x04\x04IPTC\x00"));
        let ids: Vec<u16> = resources(&out)
            .expect("parse")
            .iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, vec![0x03ED, RES_IPTC]);
    }

    #[test]
    fn dec19_iptc_digest_dropped_only_when_iptc_changes() {
        let (_, irb) = sample();
        let all = StripOptions {
            author_credit: true,
        };
        let out = scrub_irb(&irb, all).expect("parse").expect("changed");
        assert!(fields(&out).is_empty());
        assert!(
            resources(&out)
                .expect("parse")
                .iter()
                .all(|r| r.id != RES_IPTC_DIGEST)
        );
        assert_eq!(scrub_irb(&out, all), Ok(None));
    }

    #[test]
    fn dec19_iptc_payload_shapes_in_png_raw_profiles() {
        let (iim, irb) = sample();
        let sig = [PHOTOSHOP_SIG, &irb].concat();
        for p in [iim.as_slice(), irb.as_slice(), sig.as_slice()] {
            let mut f = Vec::new();
            scan_any(p, "t", &mut f).expect("parse");
            assert_eq!(f.len(), 3);
            let out = scrub_any(p, StripOptions::default())
                .expect("parse")
                .expect("changed");
            let mut f = Vec::new();
            scan_any(&out, "t", &mut f).expect("parse");
            assert_eq!(f.len(), 1);
        }
    }

    #[test]
    fn m9_iptc_garbage_is_an_error() {
        let mut f = Vec::new();
        assert_eq!(
            scan_irb(b"8BIM\x04\x04\x00\x00\xff\xff\xff\xff", "t", &mut f),
            Err(MetaError::Truncated("Photoshop resource"))
        );
        assert_eq!(
            scan_irb(b"XXXX\x04\x04\x00\x00\x00\x00\x00\x00", "t", &mut f),
            Err(MetaError::Malformed("Photoshop resource"))
        );
        assert_eq!(
            push_findings(b"\x1c\x02", "t", &mut f),
            Err(MetaError::Truncated("IPTC dataset"))
        );
        assert_eq!(
            push_findings(b"\x1c\x02\x5a\xff\xff", "t", &mut f),
            Err(MetaError::Malformed("IPTC dataset length"))
        );
        assert_eq!(
            push_findings(b"\x1c\x02\x5a\x80\x04\xff\xff\xff\xff", "t", &mut f),
            Err(MetaError::Truncated("IPTC dataset"))
        );
        assert_eq!(
            push_findings(b"\x1c\x02\x5a\x00\x00\x07", "t", &mut f),
            Err(MetaError::Malformed("IPTC dataset"))
        );
        // Trailing NUL padding is fine.
        assert_eq!(
            push_findings(b"\x1c\x02\x00\x00\x00\x00\x00", "t", &mut f),
            Ok(())
        );
        assert!(f.is_empty());
    }
}
