//! The ingress lockdown, as one middleware in a fixed order (04 M1, M3, M4,
//! T1.1–T1.4, T3.2; 01 §6.4; security-editor-service.md; phase 14 plan
//! decision D and task 4):
//!
//! 1. `Host` is exactly `127.0.0.1:<port>` on **every** route (DNS
//!    rebinding, T1.1). An absolute-form request target must name the same.
//! 2. `Sec-Fetch-Site`, except on `/p/{cap}/…` (opaque-origin frames count
//!    as cross-site): `/api` takes `same-origin` or no header (non-browser
//!    clients), which also refuses `same-site`, the other ports of
//!    127.0.0.1 (T1.4); UI documents also take `none` (a typed URL or a
//!    bookmark); `GET /boot` takes any value, since the boot file opens it
//!    from `file://`, and it is a static page with the token in the fragment.
//! 3. Every `/api` request, GETs and long-polls included, needs the `sid`
//!    cookie **and** `X-Camilla-Token` of one session, except the boot
//!    exchange itself.
//! 4. `/api` mutations need the exact `Origin` and `Content-Type:
//!    application/json`; the two upload routes take
//!    `application/octet-stream` instead (plan decision E: not a
//!    CORS-safelisted type either, so a cross-site page still gets a
//!    preflight, which is refused here like every `OPTIONS`).
//! 5. No CORS anywhere but `/p/{cap}/…`, which sends
//!    `Access-Control-Allow-Origin: *` and never credentials.
//! 6. Every UI response gets the UI CSP with `frame-ancestors 'none'`
//!    (M3); `/p/` responses get M4's headers, errors included.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, COOKIE,
    HOST, ORIGIN, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use secrecy::ExposeSecret;

use crate::error::ApiError;
use crate::state::AppState;

/// The session header (01 §6.4; DEC-29).
pub const TOKEN_HEADER: &str = "x-camilla-token";
/// The session cookie's name (01 §6.4).
pub const SESSION_COOKIE: &str = "sid";

const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");
const CORP: HeaderName = HeaderName::from_static("cross-origin-resource-policy");
const COOP: HeaderName = HeaderName::from_static("cross-origin-opener-policy");
const CSP_REPORT_ONLY: HeaderName = HeaderName::from_static("content-security-policy-report-only");

/// What a path is, for the checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// `/api/…`.
    Api,
    /// `GET /boot`, the static boot page.
    Boot,
    /// `/p/{cap}/…`, the preview capability route (M4).
    Cap,
    /// Everything else: UI documents and their assets.
    Ui,
}

/// Classifies a request path.
pub fn classify(path: &str) -> Class {
    if path.starts_with("/p/") {
        Class::Cap
    } else if path == "/boot" {
        Class::Boot
    } else if path == "/api" || path.starts_with("/api/") {
        Class::Api
    } else {
        Class::Ui
    }
}

/// The routes that take raw bytes (plan decision E).
fn takes_octet_stream(method: &Method, path: &str) -> bool {
    if method != Method::POST {
        return false;
    }
    if path == "/api/v1/modules/install" {
        return true;
    }
    // /api/v1/entries/{id}/assets
    let Some(rest) = path.strip_prefix("/api/v1/entries/") else {
        return false;
    };
    matches!(rest.split_once('/'), Some((id, "assets")) if !id.is_empty() && !id.contains('/'))
}

/// Every value of one header, or `None` if a value isn't visible ASCII.
fn values<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<Vec<&'a str>> {
    headers
        .get_all(name)
        .iter()
        .map(|v| v.to_str().ok())
        .collect()
}

/// The single value of a header: `Ok(None)` when absent, `Err` when
/// repeated or unreadable.
fn single<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Result<Option<&'a str>, ()> {
    match values(headers, name).ok_or(())?.as_slice() {
        [] => Ok(None),
        [v] => Ok(Some(v)),
        _ => Err(()),
    }
}

/// Every `sid` cookie value (another app on 127.0.0.1 may set its own:
/// cookies don't separate ports, so each one is tried).
pub fn session_cookies(headers: &HeaderMap) -> Vec<&str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .filter(|(k, _)| *k == SESSION_COOKIE)
        .map(|(_, v)| v)
        .collect()
}

fn host_ok(req: &Request, st: &AppState) -> bool {
    let Ok(Some(host)) = single(req.headers(), &HOST) else {
        return false;
    };
    if host != st.host {
        return false;
    }
    req.uri().authority().is_none_or(|a| a.as_str() == st.host)
}

fn fetch_site_ok(headers: &HeaderMap, class: Class) -> bool {
    let Ok(site) = single(headers, &SEC_FETCH_SITE) else {
        return false;
    };
    match class {
        Class::Cap | Class::Boot => true,
        Class::Api => matches!(site, None | Some("same-origin")),
        Class::Ui => matches!(site, None | Some("same-origin" | "none")),
    }
}

fn mutation_ok(req: &Request, st: &AppState) -> Result<(), ApiError> {
    let h = req.headers();
    match single(h, &ORIGIN) {
        Ok(Some(o)) if o == st.origin => {}
        _ => {
            return Err(ApiError::forbidden(
                "origin",
                "this request's Origin isn't the editor's",
            ));
        }
    }
    let ct = single(h, &CONTENT_TYPE)
        .ok()
        .flatten()
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    let ok = ct == "application/json"
        || (ct == "application/octet-stream" && takes_octet_stream(req.method(), req.uri().path()));
    if ok {
        Ok(())
    } else {
        Err(ApiError::unsupported_media_type(
            "this request needs Content-Type: application/json",
        ))
    }
}

fn is_read(m: &Method) -> bool {
    m == Method::GET || m == Method::HEAD
}

/// The checks before the handler; `Err` is the refusal to send.
fn admit(req: &Request, st: &AppState, class: Class) -> Result<(), ApiError> {
    if !host_ok(req, st) {
        return Err(ApiError::forbidden(
            "host",
            "this request's Host isn't the editor's address",
        ));
    }
    if !fetch_site_ok(req.headers(), class) {
        return Err(ApiError::forbidden(
            "fetch-site",
            "requests from other sites are refused",
        ));
    }
    let m = req.method();
    if m == Method::OPTIONS && class != Class::Cap {
        // No CORS, so no preflight ever succeeds.
        return Err(ApiError::forbidden(
            "cors",
            "cross-origin requests are refused",
        ));
    }
    match class {
        Class::Cap | Class::Boot | Class::Ui if !is_read(m) => Err(ApiError::method_not_allowed()),
        Class::Api => {
            let path = req.uri().path();
            let boot = path == "/api/v1/boot" && m == Method::POST;
            if !boot {
                let header = single(req.headers(), &HeaderName::from_static(TOKEN_HEADER))
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                if st
                    .sessions
                    .check(&session_cookies(req.headers()), header)
                    .is_none()
                {
                    return Err(ApiError::unauthorized());
                }
            }
            if is_read(m) {
                Ok(())
            } else {
                mutation_ok(req, st)
            }
        }
        _ => Ok(()),
    }
}

fn set(h: &mut HeaderMap, name: HeaderName, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        h.insert(name, v);
    }
}

/// The UI's CSP (M3; 01 §6.4; plan task 4). `cap` is the session's
/// capability for `frame-src`, if the request carried a session cookie.
pub fn ui_csp(origin: &str, cap: Option<&str>) -> String {
    let frame = cap.map_or_else(|| "'none'".to_owned(), |c| format!("{origin}/p/{c}/"));
    format!(
        "default-src 'self'; script-src {origin}/ui/ {origin}/modules/ 'wasm-unsafe-eval'; \
         worker-src {origin}/ui/; connect-src 'self'; frame-src {frame}; \
         img-src 'self' blob: data:; object-src 'none'; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'"
    )
}

/// The CSP of `/p/` responses unless the handler set one (M4).
pub const CAP_CSP: &str = "sandbox";

/// The one sandbox flag a `/p/` response may grant (04 M4: `frame.html`
/// and pre-flight pages get `sandbox allow-scripts`, nothing more).
const SANDBOX_ALLOWED: [&str; 1] = ["allow-scripts"];

/// Whether a handler's CSP for `/p/` starts with a `sandbox` directive
/// whose flags are all in [`SANDBOX_ALLOWED`] (04 M4, re-review N4: an
/// allowlist, so `allow-forms`, `allow-popups`, `allow-downloads` and
/// any later flag are refused too).
fn keeps_the_sandbox(csp: &str) -> bool {
    let first = csp.split(';').next().unwrap_or_default().trim();
    let mut words = first.split_ascii_whitespace();
    words
        .next()
        .is_some_and(|w| w.eq_ignore_ascii_case("sandbox"))
        && words.all(|flag| {
            SANDBOX_ALLOWED
                .iter()
                .any(|ok| flag.eq_ignore_ascii_case(ok))
        })
}

fn finish(res: &mut Response, st: &AppState, class: Class, cap: Option<&str>) {
    let ok = res.status().is_success();
    let h = res.headers_mut();
    h.remove(ACCESS_CONTROL_ALLOW_ORIGIN);
    h.remove(HeaderName::from_static("access-control-allow-credentials"));
    set(h, X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(h, REFERRER_POLICY, "no-referrer");
    match class {
        Class::Cap => {
            // Handlers set a more specific CSP (frame.html); never weaker
            // than `sandbox`, which every /p/ CSP starts with.
            let contained = h
                .get(CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok())
                .is_some_and(keeps_the_sandbox);
            if !contained {
                set(h, CONTENT_SECURITY_POLICY, CAP_CSP);
            }
            set(h, ACCESS_CONTROL_ALLOW_ORIGIN, "*");
            if !ok {
                set(h, CACHE_CONTROL, "no-store");
            }
        }
        Class::Api => {
            set(
                h,
                CONTENT_SECURITY_POLICY,
                "default-src 'none'; frame-ancestors 'none'",
            );
            set(h, CACHE_CONTROL, "no-store");
            set(h, CORP, "same-origin");
            set(h, X_FRAME_OPTIONS, "DENY");
        }
        Class::Ui | Class::Boot => {
            set(h, CONTENT_SECURITY_POLICY, &ui_csp(&st.origin, cap));
            set(h, CSP_REPORT_ONLY, "require-trusted-types-for 'script'");
            set(h, CORP, "same-origin");
            set(h, COOP, "same-origin");
            set(h, X_FRAME_OPTIONS, "DENY");
            if !h.contains_key(CACHE_CONTROL) {
                set(h, CACHE_CONTROL, "no-store");
            }
        }
    }
}

/// The middleware: [`admit`], the handler, then the response headers.
///
/// The session's capability goes into `frame-src` only on an admitted,
/// successful `GET /`, the editor document that frames the preview: never
/// on a refused request, an asset or an error (security review finding 4).
pub async fn guard(State(st): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let class = classify(req.uri().path());
    let editor_document =
        class == Class::Ui && req.method() == Method::GET && req.uri().path() == "/";
    let cookies: Vec<String> = session_cookies(req.headers())
        .into_iter()
        .map(str::to_owned)
        .collect();
    let (mut res, admitted) = match admit(&req, &st, class) {
        Ok(()) => (next.run(req).await, true),
        Err(e) => {
            tracing::warn!(class = ?class, code = e.code(), "request refused");
            (e.into_response(), false)
        }
    };
    let cap = if admitted && editor_document && res.status().is_success() {
        let sids: Vec<&str> = cookies.iter().map(String::as_str).collect();
        st.sessions
            .cap_for_cookie(&sids)
            .map(|c| c.expose_secret().to_owned())
    } else {
        None
    };
    finish(&mut res, &st, class, cap.as_deref());
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 04 M4: a handler's `/p/` CSP may add `allow-scripts`, never a flag
    /// that leaves the sandbox.
    #[test]
    fn m4_handler_csp_keeps_the_sandbox() {
        assert!(keeps_the_sandbox("sandbox"));
        assert!(keeps_the_sandbox(
            "sandbox allow-scripts; default-src 'none'"
        ));
        for bad in [
            "sandbox allow-scripts allow-same-origin",
            "sandbox Allow-Same-Origin",
            "sandbox allow-top-navigation-by-user-activation",
            "sandbox allow-popups-to-escape-sandbox",
            "sandbox allow-scripts allow-forms",
            "sandbox allow-popups",
            "sandbox allow-downloads",
            "sandbox allow-modals",
            "sandbox allow-scripts-x",
            "default-src 'none'; sandbox",
            "sandboxed",
            "",
        ] {
            assert!(!keeps_the_sandbox(bad), "{bad}");
        }
    }

    #[test]
    fn classes() {
        assert_eq!(classify("/p/abc/x"), Class::Cap);
        assert_eq!(classify("/boot"), Class::Boot);
        assert_eq!(classify("/boot/x"), Class::Ui);
        assert_eq!(classify("/api/v1/status"), Class::Api);
        assert_eq!(classify("/apix"), Class::Ui);
        assert_eq!(classify("/"), Class::Ui);
    }

    #[test]
    fn e_octet_stream_only_on_the_upload_routes() {
        let post = Method::POST;
        assert!(takes_octet_stream(&post, "/api/v1/modules/install"));
        assert!(takes_octet_stream(&post, "/api/v1/entries/01J/assets"));
        assert!(!takes_octet_stream(&post, "/api/v1/entries/01J/assets/x"));
        assert!(!takes_octet_stream(&post, "/api/v1/entries//assets"));
        assert!(!takes_octet_stream(&post, "/api/v1/entries/01J"));
        assert!(!takes_octet_stream(&Method::PUT, "/api/v1/modules/install"));
    }

    #[test]
    fn cookies_are_all_collected() {
        let mut h = HeaderMap::new();
        h.append(COOKIE, HeaderValue::from_static("a=1; sid=x"));
        h.append(COOKIE, HeaderValue::from_static("sid=y;b=2"));
        assert_eq!(session_cookies(&h), ["x", "y"]);
    }

    #[test]
    fn m3_ui_csp() {
        let c = ui_csp("http://127.0.0.1:9", Some("ab"));
        for part in [
            "frame-ancestors 'none'",
            "object-src 'none'",
            "base-uri 'none'",
            "connect-src 'self'",
            "frame-src http://127.0.0.1:9/p/ab/",
            "script-src http://127.0.0.1:9/ui/ http://127.0.0.1:9/modules/ 'wasm-unsafe-eval'",
        ] {
            assert!(c.contains(part), "{part}");
        }
        assert!(!c.contains("unsafe-inline") && !c.contains("'unsafe-eval'"));
        assert!(ui_csp("o", None).contains("frame-src 'none'"));
    }
}
