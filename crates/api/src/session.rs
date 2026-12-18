//! Boot tokens, sessions and preview capabilities (01 §6.4; 04 M1, M3,
//! M4; phase 14 plan decision F).
//!
//! - A **boot token** is single use, valid [`BOOT_TTL`], and kept only in
//!   memory. The owner gets it in a 0600 boot file (`camilla open`), which
//!   sends the browser to `/boot#t=<token>`; the fragment never reaches a
//!   server log or a `Referer`.
//! - `POST /api/v1/boot` swaps it for a **session**: the `sid` cookie
//!   (`HttpOnly; SameSite=Strict; Path=/`) and a **header token** for
//!   `X-Camilla-Token`. That response is the only one that carries the
//!   header token, and it answers a POST (M3: no GET returns it).
//! - Each session has its own **capability** for `/p/{cap}/…` (M4).
//!
//! Every secret is 256 bits from the OS generator, held as a
//! [`SecretString`] (its `Debug` is redacted; it has no `Display` or
//! `Serialize`) and compared in constant time. Sessions last until logout or
//! until the process exits; past [`MAX_SESSIONS`] the oldest is dropped.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use secrecy::{ExposeSecret, SecretString};

/// How long a boot token is valid (01 §6.4).
pub const BOOT_TTL: Duration = Duration::from_secs(60);
/// Sessions kept at once; a new one past this drops the oldest.
pub const MAX_SESSIONS: usize = 8;
/// Boot tokens waiting at once; a new one past this drops the oldest.
const MAX_BOOTS: usize = 8;
/// The bytes of every token and capability (256 bits).
const TOKEN_BYTES: usize = 32;

/// A new random token: 64 lowercase hex digits.
pub fn new_token() -> std::io::Result<SecretString> {
    let mut raw = zeroize::Zeroizing::new([0u8; TOKEN_BYTES]);
    getrandom::fill(&mut *raw).map_err(|e| std::io::Error::other(e.to_string()))?;
    let mut hex = String::with_capacity(TOKEN_BYTES * 2);
    for b in raw.iter() {
        hex.push(char::from(HEX[usize::from(b >> 4)]));
        hex.push(char::from(HEX[usize::from(b & 0xf)]));
    }
    Ok(SecretString::from(hex))
}

const HEX: &[u8; 16] = b"0123456789abcdef";

/// Whether `s` has a token's shape, checked before any comparison.
pub fn is_token_shaped(s: &str) -> bool {
    s.len() == TOKEN_BYTES * 2 && s.bytes().all(|b| HEX.contains(&b))
}

/// Compares in time that depends only on the lengths.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

fn same(secret: &SecretString, given: &str) -> bool {
    ct_eq(secret.expose_secret().as_bytes(), given.as_bytes())
}

/// A session just made by [`Sessions::redeem`].
#[derive(Debug)]
pub struct NewSession {
    /// The `sid` cookie's value.
    pub sid: SecretString,
    /// The `X-Camilla-Token` value.
    pub header: SecretString,
    /// The capability for `/p/{cap}/…`.
    pub cap: SecretString,
}

#[derive(Debug)]
struct Boot {
    token: SecretString,
    expires: Instant,
    file: Option<PathBuf>,
}

#[derive(Debug)]
struct Session {
    sid: SecretString,
    header: SecretString,
    cap: SecretString,
}

#[derive(Debug, Default)]
struct Inner {
    boots: VecDeque<Boot>,
    sessions: VecDeque<Session>,
    /// Files of boots dropped past [`MAX_BOOTS`]: their tokens are dead,
    /// and the next [`Sessions::expire_at`] hands them over for deletion.
    dropped: Vec<PathBuf>,
}

/// The service's boot tokens and sessions.
#[derive(Debug, Default)]
pub struct Sessions {
    inner: Mutex<Inner>,
}

impl Sessions {
    /// No tokens, no sessions.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // A panic while holding this lock can't leave it half updated: every
        // change is one push or one removal. So a poisoned lock is used as is.
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Mints a boot token valid until `now + BOOT_TTL`. `file` is the boot
    /// file that carries it, deleted when the token is used or expires.
    pub fn mint_boot_at(
        &self,
        file: Option<PathBuf>,
        now: Instant,
    ) -> std::io::Result<SecretString> {
        let token = new_token()?;
        let mut inner = self.lock();
        while inner.boots.len() >= MAX_BOOTS {
            if let Some(file) = inner.boots.pop_front().and_then(|b| b.file) {
                inner.dropped.push(file);
            }
        }
        inner.boots.push_back(Boot {
            token: SecretString::from(token.expose_secret().to_owned()),
            expires: now + BOOT_TTL,
            file,
        });
        Ok(token)
    }

    /// [`Self::mint_boot_at`] now.
    pub fn mint_boot(&self, file: Option<PathBuf>) -> std::io::Result<SecretString> {
        self.mint_boot_at(file, Instant::now())
    }

    /// Swaps a valid, unused boot token for a new session, once. Returns the
    /// session and the boot file to delete. An expired, used or unknown
    /// token gives `None`.
    pub fn redeem_at(
        &self,
        token: &str,
        now: Instant,
    ) -> std::io::Result<Option<(NewSession, Option<PathBuf>)>> {
        if !is_token_shaped(token) {
            return Ok(None);
        }
        let (sid, header, cap) = (new_token()?, new_token()?, new_token()?);
        let mut inner = self.lock();
        let Some(i) = inner.boots.iter().position(|b| same(&b.token, token)) else {
            return Ok(None);
        };
        let Some(boot) = inner.boots.remove(i) else {
            return Ok(None);
        };
        if now >= boot.expires {
            return Ok(None);
        }
        while inner.sessions.len() >= MAX_SESSIONS {
            inner.sessions.pop_front();
        }
        let copy = |s: &SecretString| SecretString::from(s.expose_secret().to_owned());
        inner.sessions.push_back(Session {
            sid: copy(&sid),
            header: copy(&header),
            cap: copy(&cap),
        });
        Ok(Some((NewSession { sid, header, cap }, boot.file)))
    }

    /// [`Self::redeem_at`] now.
    pub fn redeem(&self, token: &str) -> std::io::Result<Option<(NewSession, Option<PathBuf>)>> {
        self.redeem_at(token, Instant::now())
    }

    /// Drops the boot tokens expired at `now` and returns their files.
    pub fn expire_at(&self, now: Instant) -> Vec<PathBuf> {
        let mut inner = self.lock();
        let mut files = std::mem::take(&mut inner.dropped);
        inner.boots.retain_mut(|b| {
            if now >= b.expires {
                files.extend(b.file.take());
                false
            } else {
                true
            }
        });
        files
    }

    /// The capability of the session whose cookie is one of `sids` and
    /// whose header token is `header` (01 §6.4: both, on every `/api`
    /// request).
    pub fn check(&self, sids: &[&str], header: &str) -> Option<SecretString> {
        if !is_token_shaped(header) {
            return None;
        }
        let inner = self.lock();
        inner
            .sessions
            .iter()
            .find(|s| same(&s.header, header) && sids.iter().any(|c| same(&s.sid, c)))
            .map(|s| SecretString::from(s.cap.expose_secret().to_owned()))
    }

    /// The capability of the session whose cookie is one of `sids`: for a
    /// UI document's `frame-src`, where a navigation carries no header.
    pub fn cap_for_cookie(&self, sids: &[&str]) -> Option<SecretString> {
        let inner = self.lock();
        inner
            .sessions
            .iter()
            .find(|s| sids.iter().any(|c| same(&s.sid, c)))
            .map(|s| SecretString::from(s.cap.expose_secret().to_owned()))
    }

    /// Whether `cap` is a live session's capability (04 M4).
    pub fn cap_is_valid(&self, cap: &str) -> bool {
        if !is_token_shaped(cap) {
            return false;
        }
        self.lock().sessions.iter().any(|s| same(&s.cap, cap))
    }

    /// Ends every session (logout). Boot tokens stay valid until used or
    /// expired: the owner may be opening a new tab right now.
    pub fn end_all(&self) {
        self.lock().sessions.clear();
    }

    /// The number of sessions.
    pub fn len(&self) -> usize {
        self.lock().sessions.len()
    }

    /// Whether there is no session.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn s(x: &SecretString) -> &str {
        x.expose_secret()
    }

    #[test]
    fn f_tokens_are_256_bit_hex_and_differ() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert!(is_token_shaped(s(&a)));
        assert_ne!(s(&a), s(&b));
        assert!(!format!("{a:?}").contains(s(&a)), "Debug must redact");
    }

    /// 01 §6.4: a boot token works once, within 60 s.
    #[test]
    fn f_boot_token_is_single_use_and_expires() {
        let sessions = Sessions::new();
        let t0 = Instant::now();
        let tok = sessions.mint_boot_at(None, t0).unwrap();
        assert!(sessions.redeem_at(s(&tok), t0).unwrap().is_some());
        assert!(sessions.redeem_at(s(&tok), t0).unwrap().is_none(), "reused");
        let late = sessions.mint_boot_at(None, t0).unwrap();
        assert!(
            sessions
                .redeem_at(s(&late), t0 + BOOT_TTL)
                .unwrap()
                .is_none(),
            "expired"
        );
        assert!(sessions.redeem_at("zz", t0).unwrap().is_none());
    }

    #[test]
    fn f_expired_boot_files_are_returned_for_deletion() {
        let sessions = Sessions::new();
        let t0 = Instant::now();
        sessions
            .mint_boot_at(Some(PathBuf::from("run/boot-a.html")), t0)
            .unwrap();
        assert!(sessions.expire_at(t0).is_empty());
        assert_eq!(
            sessions.expire_at(t0 + BOOT_TTL),
            [PathBuf::from("run/boot-a.html")]
        );
    }

    /// A boot dropped past the cap has its file deleted at the next tick
    /// too, not only at stop (security review nit).
    #[test]
    fn f_dropped_boot_files_are_returned_for_deletion() {
        let sessions = Sessions::new();
        let t0 = Instant::now();
        for n in 0..=MAX_BOOTS {
            sessions
                .mint_boot_at(Some(PathBuf::from(format!("run/boot-{n}.html"))), t0)
                .unwrap();
        }
        assert_eq!(sessions.expire_at(t0), [PathBuf::from("run/boot-0.html")]);
        assert!(sessions.expire_at(t0).is_empty());
    }

    /// 01 §6.4, T1.4: the cookie and the header token, both, of one session.
    #[test]
    fn m1_check_needs_the_cookie_and_header_of_one_session() {
        let sessions = Sessions::new();
        let t = Instant::now();
        let a = sessions.mint_boot_at(None, t).unwrap();
        let b = sessions.mint_boot_at(None, t).unwrap();
        let (a, _) = sessions.redeem_at(s(&a), t).unwrap().unwrap();
        let (b, _) = sessions.redeem_at(s(&b), t).unwrap().unwrap();
        assert!(sessions.check(&[s(&a.sid)], s(&a.header)).is_some());
        assert!(sessions.check(&["x", s(&a.sid)], s(&a.header)).is_some());
        assert!(sessions.check(&[s(&a.sid)], s(&b.header)).is_none());
        assert!(sessions.check(&[], s(&a.header)).is_none());
        assert!(sessions.check(&[s(&a.sid)], "").is_none());
        assert!(sessions.cap_is_valid(s(&a.cap)));
        sessions.end_all();
        assert!(sessions.check(&[s(&a.sid)], s(&a.header)).is_none());
        assert!(!sessions.cap_is_valid(s(&a.cap)));
    }

    #[test]
    fn f_oldest_session_is_dropped_past_the_cap() {
        let sessions = Sessions::new();
        let t = Instant::now();
        let mut first = None;
        for _ in 0..=MAX_SESSIONS {
            let tok = sessions.mint_boot_at(None, t).unwrap();
            let (n, _) = sessions.redeem_at(s(&tok), t).unwrap().unwrap();
            first.get_or_insert(n);
        }
        let first = first.unwrap();
        assert_eq!(sessions.len(), MAX_SESSIONS);
        assert!(sessions.check(&[s(&first.sid)], s(&first.header)).is_none());
    }

    #[test]
    fn ct_eq_compares_bytes() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }
}
