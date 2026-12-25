//! New ULIDs for entries and audit records (01 §6.1 "mints the stable ID";
//! phase 14 plan decision A: through `model`, no `ulid` crate).

use model::entry::EntryId;

/// The clock, in milliseconds since 1970; 0 when it is set before that.
pub fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
        .unwrap_or_default()
}

/// A new ULID from the clock and 80 random bits.
pub fn mint() -> std::io::Result<EntryId> {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(std::io::Error::other)?
        .as_millis();
    let ms = u64::try_from(ms).map_err(std::io::Error::other)?;
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw[6..]).map_err(|e| std::io::Error::other(e.to_string()))?;
    let random = u128::from_be_bytes(raw);
    EntryId::from_ulid_parts(ms, random).map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn minted_ids_are_ulids_and_differ() {
        let (a, b) = (mint().unwrap(), mint().unwrap());
        assert_eq!(a.as_str().len(), 26);
        assert_ne!(a, b);
        assert!(EntryId::parse(a.as_str()).is_ok());
    }
}
