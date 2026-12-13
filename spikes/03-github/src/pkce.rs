//! PKCE (RFC 7636, `S256` only) and `state` values (DEC-2, 04 T6.2).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};

/// 32 random bytes as base64url: 43 characters, inside RFC 7636's 43–128.
pub fn random_b64(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| format!("getrandom: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

pub fn verifier() -> Result<SecretString, String> {
    random_b64(32).map(SecretString::from)
}

pub fn challenge(verifier: &SecretString) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.expose_secret().as_bytes()))
}

/// Constant-time comparison for the `state` check.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dec2_pkce_s256_matches_rfc7636_appendix_b() {
        let v = SecretString::from("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(challenge(&v), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn dec2_verifier_length_is_in_range() {
        let v = verifier().unwrap();
        let n = v.expose_secret().len();
        assert!((43..=128).contains(&n), "{n}");
        assert_ne!(v.expose_secret(), verifier().unwrap().expose_secret());
    }

    #[test]
    fn t62_state_compare() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
    }
}
