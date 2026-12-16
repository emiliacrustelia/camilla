//! Same-site transclusion (TR1–TR6; spec §7.1, §7.2; 01 §3.3, §5.1).
//!
//! - [`hash`]: the fallback copy's `data-tx-hash` and `fragments.json`'s
//!   `hash` (TR5).
//! - [`relative_url`]: `data-tx-src`, the source page relative to the
//!   embedding page (05 B9; 04 M7 prep).

use std::fmt::Write as _;

use sha2::{Digest, Sha256};

/// The hash of a fragment (spec §7.2, TR5; phase 11 decision A, approved
/// 2026-12-16): `sha256-` and the lowercase hex SHA-256 of its HTML's UTF-8
/// bytes. `tx-refresh.js` swaps a copy only when the hashes differ.
pub fn hash(html: &str) -> String {
    let digest = Sha256::digest(html.as_bytes());
    let mut out = String::with_capacity(7 + 2 * digest.len());
    out.push_str("sha256-");
    for b in digest.iter() {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// The URL of page `to` relative to page `from` (05 B9, 04 M7 prep), both
/// logical entry paths (`blog/on-margins`, `""` for the root): an entry's
/// page is the folder `<path>/`, so `blog/a` to `blog/on-margins` is
/// `../on-margins/`, the root to `blog/a` is `blog/a/`, `blog/a` to the
/// root is `../../`, and a page to itself is `./`. Entry path segments hold
/// only letters, digits, `-` and `_` (D3), so the result never has a scheme
/// or an authority and always stays on this site.
pub fn relative_url(from: &str, to: &str) -> String {
    let from: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<&str> = to.split('/').filter(|s| !s.is_empty()).collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = String::new();
    for _ in common..from.len() {
        out.push_str("../");
    }
    for seg in to.get(common..).unwrap_or_default() {
        out.push_str(seg);
        out.push('/');
    }
    if out.is_empty() {
        out.push_str("./");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tr5_hash_is_sha256_hex() {
        // FIPS 180-4 test vector "abc".
        assert_eq!(
            hash("abc"),
            "sha256-ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash(""),
            "sha256-e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_ne!(hash("<p>a</p>"), hash("<p>b</p>"));
    }

    #[test]
    fn m7_relative_url_stays_on_the_site() {
        let cases = [
            ("blog/a", "blog/on-margins", "../on-margins/"),
            ("", "blog/a", "blog/a/"),
            ("blog/a", "", "../../"),
            ("blog/a", "blog/a", "./"),
            ("", "", "./"),
            ("blog/2026/a", "notes/b", "../../../notes/b/"),
            ("blog", "blog/a", "a/"),
            ("blog/a", "blog", "../"),
            ("blog/a", "blogs/a", "../../blogs/a/"),
        ];
        for (from, to, want) in cases {
            let got = relative_url(from, to);
            assert_eq!(got, want, "{from:?} -> {to:?}");
            assert!(!got.starts_with('/') && !got.contains(':') && !got.contains("//"));
        }
    }
}
