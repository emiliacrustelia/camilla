//! The page's fixed parts: the content security policy, the noscript
//! style and the noscript notice (04 M7, T8.2; spec §3.9; phase 12
//! decision I). Each is a constant, pinned by a test, so step 7's policy
//! check can leave them out (decision D).

use sha2::{Digest, Sha256};

/// The noscript style (spec §3.9), exactly: its hash is in [`csp`].
pub const NOSCRIPT_STYLE: &str = "[data-requires-js]{display:none!important}";

/// The head part of a page that needs JavaScript (spec §3.9).
pub const NOSCRIPT_HEAD: &str =
    "<noscript><style>[data-requires-js]{display:none!important}</style></noscript>";

/// The body notice of a page that needs JavaScript (spec §3.9). The copy
/// is a placeholder until Design 7 (phase 18).
pub const NOSCRIPT_NOTICE: &str = "<noscript><div class=\"requires-js-notice\"><p>This entry \
    needs JavaScript. Turn on JavaScript in your browser to read it.</p></div></noscript>";

/// The meta CSP, the same on every page (04 M7, `page-runtime.md`): the
/// noscript style's hash is in it whether or not the page uses the style.
/// A meta CSP can't carry `frame-ancestors`, `sandbox` or reporting
/// (T8.2).
pub fn csp() -> String {
    format!(
        "default-src 'self'; script-src 'self'; style-src-elem 'self' '{}'; \
         style-src-attr 'unsafe-inline'; img-src 'self' data:; object-src 'none'; \
         base-uri 'none'; form-action 'none'",
        style_hash(NOSCRIPT_STYLE)
    )
}

/// A CSP hash source for an inline style: `sha256-` and the base64 of the
/// SHA-256 of its UTF-8 text (CSP Level 3).
pub fn style_hash(style: &str) -> String {
    format!("sha256-{}", base64(&Sha256::digest(style.as_bytes())))
}

/// Standard base64 with padding (RFC 4648 §4).
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            let sextet = ((n >> shift) & 63) as usize;
            match ALPHABET.get(sextet) {
                Some(&c) if i <= chunk.len() => out.push(char::from(c)),
                _ => out.push('='),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4648 §10 test vectors.
    #[test]
    fn m7_base64_matches_rfc_4648() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (input, want) in cases {
            assert_eq!(base64(input.as_bytes()), want, "{input:?}");
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }

    /// 04 M7: the CSP is the policy of `page-runtime.md`, with the
    /// noscript style's hash (computed independently with Python's
    /// hashlib and base64).
    #[test]
    fn m7_csp_carries_the_noscript_style_hash() {
        assert_eq!(
            style_hash(NOSCRIPT_STYLE),
            "sha256-Bwmc2PsHZXOLUf6SB4sInKpA9n6XI/7JyM76lFLlZWI="
        );
        assert_eq!(
            csp(),
            "default-src 'self'; script-src 'self'; style-src-elem 'self' \
             'sha256-Bwmc2PsHZXOLUf6SB4sInKpA9n6XI/7JyM76lFLlZWI='; style-src-attr 'unsafe-inline'; \
             img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'none'"
        );
    }

    /// Spec §3.9: the head part holds exactly the hashed style, and the
    /// notice is the spec's markup.
    #[test]
    fn m7_noscript_parts_match_spec_3_9() {
        assert_eq!(
            NOSCRIPT_HEAD,
            format!("<noscript><style>{NOSCRIPT_STYLE}</style></noscript>")
        );
        assert_eq!(
            NOSCRIPT_NOTICE,
            "<noscript><div class=\"requires-js-notice\"><p>This entry needs JavaScript. Turn on \
             JavaScript in your browser to read it.</p></div></noscript>"
        );
    }
}
