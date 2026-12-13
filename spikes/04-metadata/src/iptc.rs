//! IPTC-IIM inside Photoshop image resources (JPEG APP13, PNG raw
//! profiles), S12. Location datasets are removed by rebuilding the IIM
//! block; the IPTC digest resource (0x0425) is dropped when the IIM
//! changes, since it would no longer match (no MD5 in the tree).

use crate::{Finding, Kind, Policy};

pub const PHOTOSHOP_SIG: &[u8] = b"Photoshop 3.0\0";
const RES_IPTC: u16 = 0x0404;
const RES_IPTC_DIGEST: u16 = 0x0425;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IptcError(pub &'static str);

impl std::fmt::Display for IptcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "IPTC: {}", self.0)
    }
}

pub fn classify(record: u8, dataset: u8) -> Option<(Kind, &'static str)> {
    if record != 2 {
        return None;
    }
    Some(match dataset {
        26 => (Kind::Location, "ContentLocationCode"),
        27 => (Kind::Location, "ContentLocationName"),
        90 => (Kind::Location, "City"),
        92 => (Kind::Location, "Sub-location"),
        95 => (Kind::Location, "Province-State"),
        100 => (Kind::Location, "Country-PrimaryLocationCode"),
        101 => (Kind::Location, "Country-PrimaryLocationName"),
        80 => (Kind::Author, "By-line"),
        85 => (Kind::Author, "By-lineTitle"),
        116 => (Kind::Author, "CopyrightNotice"),
        118 => (Kind::Author, "Contact"),
        _ => return None,
    })
}

/// One IIM dataset: (record, dataset, whole encoded bytes).
struct DataSet<'a> {
    record: u8,
    dataset: u8,
    raw: &'a [u8],
}

fn datasets(iim: &[u8]) -> Result<Vec<DataSet<'_>>, IptcError> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < iim.len() {
        if iim[i] != 0x1C {
            // Trailing padding is common; anything else is malformed.
            if iim[i..].iter().all(|&b| b == 0) {
                break;
            }
            return Err(IptcError("bad tag marker"));
        }
        let hdr = iim.get(i..i + 5).ok_or(IptcError("short header"))?;
        let (record, dataset) = (hdr[1], hdr[2]);
        let len16 = u16::from_be_bytes([hdr[3], hdr[4]]);
        let (hlen, len) = if len16 & 0x8000 != 0 {
            let n = (len16 & 0x7FFF) as usize;
            if n == 0 || n > 4 {
                return Err(IptcError("extended length"));
            }
            let lb = iim.get(i + 5..i + 5 + n).ok_or(IptcError("short length"))?;
            (5 + n, lb.iter().fold(0usize, |a, &b| (a << 8) | b as usize))
        } else {
            (5, len16 as usize)
        };
        let end = i
            .checked_add(hlen)
            .and_then(|x| x.checked_add(len))
            .ok_or(IptcError("overflow"))?;
        let raw = iim.get(i..end).ok_or(IptcError("short value"))?;
        out.push(DataSet {
            record,
            dataset,
            raw,
        });
        i = end;
    }
    Ok(out)
}

/// One Photoshop image resource block.
struct Resource<'a> {
    id: u16,
    raw: &'a [u8],
    data: &'a [u8],
}

fn resources(irb: &[u8]) -> Result<Vec<Resource<'_>>, IptcError> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < irb.len() {
        let hdr = irb.get(i..i + 6).ok_or(IptcError("short resource"))?;
        if !matches!(&hdr[0..4], b"8BIM" | b"PHUT" | b"AgHg" | b"DCSR") {
            if irb[i..].iter().all(|&b| b == 0) {
                break;
            }
            return Err(IptcError("bad resource signature"));
        }
        let id = u16::from_be_bytes([hdr[4], hdr[5]]);
        let name_len = *irb.get(i + 6).ok_or(IptcError("short name"))? as usize;
        let mut p = i + 7 + name_len;
        if (1 + name_len) % 2 == 1 {
            p += 1;
        }
        let sz = irb.get(p..p + 4).ok_or(IptcError("short size"))?;
        let size = u32::from_be_bytes([sz[0], sz[1], sz[2], sz[3]]) as usize;
        let d0 = p + 4;
        let d1 = d0.checked_add(size).ok_or(IptcError("overflow"))?;
        let data = irb.get(d0..d1).ok_or(IptcError("short data"))?;
        let end = (d1 + (size % 2)).min(irb.len());
        out.push(Resource {
            id,
            raw: &irb[i..end],
            data,
        });
        i = end;
    }
    Ok(out)
}

/// Scans raw IIM bytes.
pub fn scan_iim(iim: &[u8], container: &str) -> Result<Vec<Finding>, IptcError> {
    Ok(datasets(iim)?
        .iter()
        .filter_map(|d| classify(d.record, d.dataset))
        .map(|(kind, name)| Finding {
            kind,
            field: format!("IPTC:{name}"),
            container: container.to_string(),
        })
        .collect())
}

/// Scans a Photoshop IRB stream (without the "Photoshop 3.0" signature).
pub fn scan_irb(irb: &[u8], container: &str) -> Result<Vec<Finding>, IptcError> {
    let mut out = Vec::new();
    for r in resources(irb)? {
        if r.id == RES_IPTC {
            out.extend(scan_iim(r.data, container)?);
        }
    }
    Ok(out)
}

/// Rebuilds IIM without the datasets the policy removes.
pub fn scrub_iim(iim: &[u8], policy: &Policy) -> Result<Option<Vec<u8>>, IptcError> {
    let mut out = Vec::with_capacity(iim.len());
    let mut changed = false;
    for d in datasets(iim)? {
        match classify(d.record, d.dataset) {
            Some((kind, _)) if policy.removes(kind) => changed = true,
            _ => out.extend_from_slice(d.raw),
        }
    }
    Ok(changed.then_some(out))
}

/// Rebuilds an IRB stream with a scrubbed IPTC resource. Drops the IPTC
/// digest resource when the IIM changed.
pub fn scrub_irb(irb: &[u8], policy: &Policy) -> Result<Option<Vec<u8>>, IptcError> {
    let res = resources(irb)?;
    let mut new_iim = None;
    for r in &res {
        if r.id == RES_IPTC
            && let Some(n) = scrub_iim(r.data, policy)?
        {
            new_iim = Some(n);
        }
    }
    let Some(new_iim) = new_iim else {
        return Ok(None);
    };
    let mut out = Vec::with_capacity(irb.len());
    for r in &res {
        match r.id {
            RES_IPTC_DIGEST => {}
            RES_IPTC => {
                out.extend_from_slice(b"8BIM");
                out.extend_from_slice(&RES_IPTC.to_be_bytes());
                out.extend_from_slice(&[0, 0]); // empty name, padded
                out.extend_from_slice(&(new_iim.len() as u32).to_be_bytes());
                out.extend_from_slice(&new_iim);
                if new_iim.len() % 2 == 1 {
                    out.push(0);
                }
            }
            _ => out.extend_from_slice(r.raw),
        }
    }
    Ok(Some(out))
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

    fn irb(iim: &[u8]) -> Vec<u8> {
        let mut r = b"8BIM".to_vec();
        r.extend_from_slice(&RES_IPTC.to_be_bytes());
        r.extend_from_slice(&[0, 0]);
        r.extend_from_slice(&(iim.len() as u32).to_be_bytes());
        r.extend_from_slice(iim);
        if iim.len() % 2 == 1 {
            r.push(0);
        }
        r.extend_from_slice(b"8BIM");
        r.extend_from_slice(&RES_IPTC_DIGEST.to_be_bytes());
        r.extend_from_slice(&[0, 0, 0, 0, 0, 16]);
        r.extend_from_slice(&[7u8; 16]);
        r
    }

    #[test]
    fn s12_iptc_city_detected_and_removed_title_kept() {
        let mut iim = ds(2, 0, &[0, 4]);
        iim.extend(ds(2, 5, b"Kept title"));
        iim.extend(ds(2, 90, b"Testville"));
        iim.extend(ds(2, 101, b"Testland"));
        let block = irb(&iim);
        let f = scan_irb(&block, "t").expect("parse");
        assert_eq!(f.len(), 2);
        let out = scrub_irb(&block, &Policy::default())
            .expect("parse")
            .expect("changed");
        assert!(scan_irb(&out, "t").expect("parse").is_empty());
        assert!(out.windows(10).any(|w| w == b"Kept title"));
        assert!(!out.windows(9).any(|w| w == b"Testville"));
        // The digest resource is gone.
        assert!(
            resources(&out)
                .expect("parse")
                .iter()
                .all(|r| r.id != RES_IPTC_DIGEST)
        );
    }

    #[test]
    fn s12_iptc_garbage_is_an_error() {
        assert!(scan_irb(b"8BIM\x04\x04\x00\x00\xff\xff\xff\xff", "t").is_err());
        assert!(scan_iim(b"\x1c\x02", "t").is_err());
    }
}
