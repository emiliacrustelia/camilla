//! The ingress lockdown, the session and the service's own endpoints,
//! through the router (04 M1, M3, M4 headers, T1.1–T1.4, T3.2; 01 §6.1,
//! §6.3, §6.4; phase 14 tasks 3–5, 11, 14).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use common::{HOST, ORIGIN, Svc, body, header, json, req};
use serde_json::json;

const CAP_PATH: &str = "/p/0000000000000000000000000000000000000000000000000000000000000000/x.js";

/// 04 M1, T1.1 (DNS rebinding): `Host` must be exactly `127.0.0.1:<port>`
/// on every route, including `/p/` and unknown paths.
#[tokio::test]
async fn m1_rebinding_host_and_wrong_port_are_refused_everywhere() {
    let svc = Svc::new().await;
    for path in [
        "/",
        "/boot",
        "/ui/boot.js",
        "/api/v1/status",
        CAP_PATH,
        "/nope",
    ] {
        for host in [
            Some("evil.example:4321"),
            Some("127.0.0.1:9999"),
            Some("localhost:4321"),
            Some("127.0.0.1"),
            None,
        ] {
            let mut r = axum::http::Request::builder().uri(path);
            if let Some(h) = host {
                r = r.header("host", h);
            }
            let res = svc.send(r.body(Body::empty()).unwrap()).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path} {host:?}");
            assert_eq!(json(res).await["error"]["code"], "host");
        }
    }
    // An absolute-form target naming another host, with the right Host.
    let res = svc
        .send(
            req(Method::GET, "http://evil.example:4321/")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    // Two Host headers.
    let res = svc
        .send(
            req(Method::GET, "/")
                .header("host", "evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

/// 04 M1, T1.4: `/api` takes only same-origin fetches (or none), so other
/// sites and the other ports of 127.0.0.1 (`same-site`) are refused.
#[tokio::test]
async fn m1_sec_fetch_site_is_checked() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    for site in ["cross-site", "same-site", "none"] {
        let r = s
            .api(Method::GET, "/api/v1/status")
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap();
        // The builder already set same-origin; a second value is refused too.
        assert_eq!(svc.send(r).await.status(), StatusCode::FORBIDDEN, "{site}");
        let r = req(Method::GET, "/api/v1/status")
            .header("cookie", &s.cookie)
            .header("x-camilla-token", &s.token)
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap();
        assert_eq!(svc.send(r).await.status(), StatusCode::FORBIDDEN, "{site}");
    }
    let ui = |site: &'static str| {
        req(Method::GET, "/")
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(
        svc.send(ui("cross-site")).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        svc.send(ui("same-site")).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(svc.send(ui("none")).await.status(), StatusCode::OK);
    assert_eq!(svc.send(ui("same-origin")).await.status(), StatusCode::OK);
    // The boot page opens from file://, whatever the browser calls that.
    let boot = req(Method::GET, "/boot")
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    assert_eq!(svc.send(boot).await.status(), StatusCode::OK);
    // /p/ is exempt (opaque-origin frames count as cross-site): no
    // fetch-site refusal, only the unknown capability's 404.
    let p = req(Method::GET, CAP_PATH)
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    assert_eq!(svc.send(p).await.status(), StatusCode::NOT_FOUND);
}

/// 01 §6.4, 04 T1.4: every `/api` request, GETs and long-polls included,
/// needs the cookie and the header token of one session.
#[tokio::test]
async fn m1_api_needs_the_cookie_and_the_header() {
    let svc = Svc::new().await;
    let a = svc.session().await;
    let b = svc.session().await;
    for path in ["/api/v1/status", "/api/v1/changes", "/api/v1/nope"] {
        let without_header = req(Method::GET, path)
            .header("cookie", &a.cookie)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            svc.send(without_header).await.status(),
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
        let without_cookie = req(Method::GET, path)
            .header("x-camilla-token", &a.token)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            svc.send(without_cookie).await.status(),
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
        let mixed = req(Method::GET, path)
            .header("cookie", &a.cookie)
            .header("x-camilla-token", &b.token)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            svc.send(mixed).await.status(),
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
    }
    assert_eq!(
        svc.send(a.get("/api/v1/status")).await.status(),
        StatusCode::OK
    );
    // Another app's `sid` cookie next to ours doesn't hide ours.
    let r = req(Method::GET, "/api/v1/status")
        .header("cookie", format!("sid=other; {}", a.cookie))
        .header("x-camilla-token", &a.token)
        .body(Body::empty())
        .unwrap();
    assert_eq!(svc.send(r).await.status(), StatusCode::OK);
}

/// 04 M1, T1.2, T1.4: a page on another port of 127.0.0.1 gets our cookie
/// sent (cookies don't separate ports) but not the header token, and its
/// Origin isn't ours.
#[tokio::test]
async fn m1_cookie_replayed_from_another_port_is_refused() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let r = req(Method::POST, "/api/v1/auth/logout")
        .header("cookie", &s.cookie)
        .header("origin", "http://127.0.0.1:9999")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(svc.send(r).await.status(), StatusCode::UNAUTHORIZED);
    // Even with the token (a page that somehow had it), its Origin fails.
    let r = s
        .api(Method::POST, "/api/v1/auth/logout")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let mut r = r;
    r.headers_mut()
        .insert("origin", "http://127.0.0.1:9999".parse().unwrap());
    let res = svc.send(r).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json(res).await["error"]["code"], "origin");
    assert_eq!(svc.state.sessions.len(), 1, "the logout must not have run");
}

/// 04 M1, T1.2: mutations need the exact Origin and a JSON body:
/// `Origin: null`, a missing Origin, `text/plain` and form encodings are
/// refused.
#[tokio::test]
async fn m1_mutations_need_exact_origin_and_json() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let post = |origin: Option<&str>, ct: Option<&str>| {
        let mut r = req(Method::POST, "/api/v1/auth/logout")
            .header("cookie", &s.cookie)
            .header("x-camilla-token", &s.token)
            .header("sec-fetch-site", "same-origin");
        if let Some(o) = origin {
            r = r.header("origin", o);
        }
        if let Some(c) = ct {
            r = r.header("content-type", c);
        }
        r.body(Body::from("{}")).unwrap()
    };
    for (origin, ct, want) in [
        (
            Some("null"),
            Some("application/json"),
            StatusCode::FORBIDDEN,
        ),
        (None, Some("application/json"), StatusCode::FORBIDDEN),
        (
            Some("http://127.0.0.1:4321/"),
            Some("application/json"),
            StatusCode::FORBIDDEN,
        ),
        (
            Some("https://127.0.0.1:4321"),
            Some("application/json"),
            StatusCode::FORBIDDEN,
        ),
        (
            Some(ORIGIN),
            Some("text/plain"),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            Some(ORIGIN),
            Some("application/x-www-form-urlencoded"),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            Some(ORIGIN),
            Some("multipart/form-data; boundary=x"),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            Some(ORIGIN),
            Some("application/octet-stream"),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (Some(ORIGIN), None, StatusCode::UNSUPPORTED_MEDIA_TYPE),
    ] {
        assert_eq!(
            svc.send(post(origin, ct)).await.status(),
            want,
            "{origin:?} {ct:?}"
        );
    }
    assert_eq!(
        svc.state.sessions.len(),
        1,
        "no refused logout may have run"
    );
    let ok = post(Some(ORIGIN), Some("application/json; charset=utf-8"));
    assert_eq!(svc.send(ok).await.status(), StatusCode::OK);
    assert!(svc.state.sessions.is_empty());
}

/// 04 M1: a cross-site HTML form POST (the browser sends the cookie, a
/// form encoding, the attacker's Origin and `cross-site`).
#[tokio::test]
async fn m1_cross_site_form_post_is_refused() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let r = req(Method::POST, "/api/v1/auth/logout")
        .header("cookie", &s.cookie)
        .header("origin", "https://evil.example")
        .header("sec-fetch-site", "cross-site")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from("a=b"))
        .unwrap();
    assert_eq!(svc.send(r).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(svc.state.sessions.len(), 1);
}

/// 04 M1: no CORS. Preflights are refused, and no API or UI response
/// carries `Access-Control-Allow-*`.
#[tokio::test]
async fn m1_no_cors_outside_p() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let pre = req(Method::OPTIONS, "/api/v1/status")
        .header("origin", "https://evil.example")
        .header("access-control-request-method", "GET")
        .header("access-control-request-headers", "x-camilla-token")
        .body(Body::empty())
        .unwrap();
    let res = svc.send(pre).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert!(res.headers().get("access-control-allow-origin").is_none());
    for r in [
        s.get("/api/v1/status"),
        req(Method::GET, "/").body(Body::empty()).unwrap(),
    ] {
        let res = svc.send(r).await;
        assert!(
            !res.headers()
                .keys()
                .any(|k| k.as_str().starts_with("access-control-")),
            "{:?}",
            res.headers()
        );
    }
}

/// 04 M3, 01 §6.4: the UI's CSP, with `frame-ancestors 'none'` on every UI
/// response and the preview route as `frame-src`.
#[tokio::test]
async fn m3_ui_csp_and_frame_ancestors() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let r = req(Method::GET, "/")
        .header("cookie", &s.cookie)
        .body(Body::empty())
        .unwrap();
    let res = svc.send(r).await;
    let csp = header(res.headers(), "content-security-policy").to_owned();
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    assert!(csp.contains("frame-src http://127.0.0.1:4321/p/"), "{csp}");
    assert!(
        csp.contains("script-src http://127.0.0.1:4321/ui/"),
        "{csp}"
    );
    assert_eq!(
        header(res.headers(), "content-security-policy-report-only"),
        "require-trusted-types-for 'script'"
    );
    for path in ["/boot", "/ui/boot.js", "/nope"] {
        let res = svc
            .send(req(Method::GET, path).body(Body::empty()).unwrap())
            .await;
        assert!(
            header(res.headers(), "content-security-policy").contains("frame-ancestors 'none'"),
            "{path}"
        );
        assert_eq!(header(res.headers(), "x-content-type-options"), "nosniff");
    }
    let res = svc.send(s.get("/api/v1/status")).await;
    assert!(header(res.headers(), "content-security-policy").contains("frame-ancestors 'none'"));
    assert_eq!(header(res.headers(), "cache-control"), "no-store");
}

/// Phase 15 task 9 (04 M3): the UI document can't compile wasm; the
/// preview worker's scripts carry their own CSP, which can, and which
/// reaches only the preview route. Reads only, same-origin only.
#[tokio::test]
async fn m3_wasm_only_in_the_worker_csp() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let r = req(Method::GET, "/")
        .header("cookie", &s.cookie)
        .body(Body::empty())
        .unwrap();
    let ui = svc.send(r).await;
    assert!(!header(ui.headers(), "content-security-policy").contains("wasm-unsafe-eval"));
    assert!(
        header(ui.headers(), "content-security-policy")
            .contains("worker-src http://127.0.0.1:4321/ui/worker/preview.js;")
    );
    let w = svc
        .send(
            req(Method::GET, "/ui/worker/preview.js")
                .header("sec-fetch-site", "same-origin")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(
        header(w.headers(), "content-security-policy"),
        "default-src 'none'; script-src http://127.0.0.1:4321/ui/worker/preview.js \
         http://127.0.0.1:4321/p/ 'wasm-unsafe-eval'; connect-src http://127.0.0.1:4321/p/; \
         base-uri 'none'; frame-ancestors 'none'"
    );
    assert_eq!(header(w.headers(), "x-frame-options"), "DENY");
    // Any other path under /ui/worker/ is an ordinary UI response: no wasm.
    let other = svc
        .send(
            req(Method::GET, "/ui/worker/other.js")
                .header("cookie", &s.cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert!(!header(other.headers(), "content-security-policy").contains("wasm-unsafe-eval"));
    assert_eq!(w.status(), StatusCode::OK);
    assert_eq!(
        header(w.headers(), "content-type"),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(header(w.headers(), "x-content-type-options"), "nosniff");
    assert_eq!(
        header(w.headers(), "cross-origin-resource-policy"),
        "same-origin"
    );
    for site in ["cross-site", "same-site", "none"] {
        let res = svc
            .send(
                req(Method::GET, "/ui/worker/preview.js")
                    .header("sec-fetch-site", site)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{site}");
    }
    let post = req(Method::POST, "/ui/worker/preview.js")
        .header("origin", "http://127.0.0.1:4321")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(
        svc.send(post).await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
}

/// Phase 15 decision G (security re-review): with the `dev-pages` feature,
/// the dev page is guarded like the rest of the UI. It gets the UI CSP
/// (with `frame-ancestors 'none'`) and is never stored, a rebinding `Host`
/// or a cross-site request is refused, and only the embedded files exist.
/// That a default build has no dev page at all is checked in CI with
/// `cargo tree` (the `lint` job), since no test in a default build can
/// fill the table.
#[cfg(feature = "dev-pages")]
#[tokio::test]
async fn g_dev_page_is_guarded_like_the_ui() {
    use api::dev_pages::DevPages;
    let pages = DevPages::from_static(&[
        ("index.html", b"<!DOCTYPE html><title>dev</title>"),
        ("dev.js", b"// dev"),
    ]);
    let svc = Svc::with_dev_pages(pages).await;
    let s = svc.session().await;
    let get = |path: &str| {
        req(Method::GET, path)
            .header("cookie", &s.cookie)
            .body(Body::empty())
            .unwrap()
    };
    for (path, kind) in [
        ("/ui/dev/preview/", "text/html; charset=utf-8"),
        ("/ui/dev/preview/index.html", "text/html; charset=utf-8"),
        ("/ui/dev/preview/dev.js", "text/javascript; charset=utf-8"),
    ] {
        let res = svc.send(get(path)).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        let h = res.headers();
        assert_eq!(header(h, "content-type"), kind, "{path}");
        assert_eq!(
            header(h, "content-security-policy"),
            api::guard::ui_csp(ORIGIN),
            "{path}"
        );
        assert!(header(h, "content-security-policy").contains("frame-ancestors 'none'"));
        assert_eq!(header(h, "cache-control"), "no-store", "{path}");
        assert_eq!(header(h, "x-content-type-options"), "nosniff", "{path}");

        let rebound = axum::http::Request::builder()
            .uri(path)
            .header("host", "evil.example:4321")
            .header("cookie", &s.cookie)
            .body(Body::empty())
            .unwrap();
        let res = svc.send(rebound).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path}");
        assert_eq!(json(res).await["error"]["code"], "host");

        let cross = req(Method::GET, path)
            .header("cookie", &s.cookie)
            .header("sec-fetch-site", "cross-site")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            svc.send(cross).await.status(),
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    for path in ["/ui/dev/preview/other.js", "/ui/dev/preview/../index.html"] {
        assert_eq!(
            svc.send(get(path)).await.status(),
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

/// 04 M3: no GET response ever carries the session's header token.
#[tokio::test]
async fn m3_no_get_returns_the_session_token() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    for path in [
        "/",
        "/boot",
        "/ui/boot.js",
        "/api/v1/status",
        "/api/v1/changes",
        "/api/v1/changes?since=x",
        "/api/v1/entries",
        "/api/v1/modules",
        "/api/v1/preview/bundle",
        "/api/v1/preview/snapshot",
    ] {
        let r = req(Method::GET, path)
            .header("cookie", &s.cookie)
            .header("x-camilla-token", &s.token)
            .header("sec-fetch-site", "same-origin")
            .body(Body::empty())
            .unwrap();
        let res = svc.send(r).await;
        for (k, v) in res.headers() {
            assert!(
                !v.to_str().unwrap_or_default().contains(&s.token),
                "{path}: header {k}"
            );
        }
        let b = body(res).await;
        assert!(
            !String::from_utf8_lossy(&b).contains(&s.token),
            "{path}: body"
        );
    }
}

/// 01 §6.4: the boot token works once; the cookie is `HttpOnly;
/// SameSite=Strict; Path=/`.
#[tokio::test]
async fn f_boot_exchange_is_single_use_with_a_strict_cookie() {
    let svc = Svc::new().await;
    let token = svc.state.sessions.mint_boot(None).unwrap();
    let token = secrecy::ExposeSecret::expose_secret(&token).to_owned();
    let boot = || {
        req(Method::POST, "/api/v1/boot")
            .header("origin", ORIGIN)
            .header("sec-fetch-site", "same-origin")
            .header("content-type", "application/json")
            .body(Body::from(json!({ "token": token }).to_string()))
            .unwrap()
    };
    let res = svc.send(boot()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let cookie = header(res.headers(), "set-cookie").to_owned();
    assert!(cookie.starts_with("sid="));
    for attr in ["HttpOnly", "SameSite=Strict", "Path=/"] {
        assert!(cookie.contains(attr), "{cookie}");
    }
    let again = svc.send(boot()).await;
    assert_eq!(again.status(), StatusCode::UNAUTHORIZED);
    assert!(again.headers().get("set-cookie").is_none());
    // The boot exchange is a mutation: a cross-site one is refused.
    let r = req(Method::POST, "/api/v1/boot")
        .header("origin", "https://evil.example")
        .header("content-type", "application/json")
        .body(Body::from("{\"token\":\"x\"}"))
        .unwrap();
    assert_eq!(svc.send(r).await.status(), StatusCode::FORBIDDEN);
}

/// 01 §6.3 over HTTP: the current rev at once, then an empty page.
#[tokio::test]
async fn long_poll_over_http() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let first = json(svc.send(s.get("/api/v1/changes")).await).await;
    let rev = first["rev"].as_str().unwrap().to_owned();
    assert_eq!(first["events"], json!([]));
    let next = json(
        svc.send(s.get(&format!("/api/v1/changes?since={rev}&wait=0")))
            .await,
    )
    .await;
    assert_eq!(next["rev"], rev);
    let reset = json(svc.send(s.get("/api/v1/changes?since=old-1")).await).await;
    assert_eq!(reset["reset"], true);
}

/// 01 §6.1, 04 T1.5: logout ends every session and is audited.
#[tokio::test]
async fn t1_5_logout_ends_sessions_and_is_audited() {
    let svc = Svc::new().await;
    let a = svc.session().await;
    let b = svc.session().await;
    let res = svc
        .send(a.json(Method::POST, "/api/v1/auth/logout", &json!({})))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(header(res.headers(), "set-cookie").contains("Max-Age=0"));
    for s in [&a, &b] {
        assert_eq!(
            svc.send(s.get("/api/v1/status")).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
    let audit: Vec<_> = std::fs::read_dir(svc.data().join("state/audit"))
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    assert_eq!(audit.len(), 1);
    assert!(audit[0].contains("\"logout\""));
}

/// Phase 14 task 11: later phases' endpoints answer 501 naming the phase.
#[tokio::test]
async fn stubs_answer_501_with_their_phase() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    for (method, path, phase) in [
        (Method::POST, "/api/v1/publish", "phase 24"),
        (Method::POST, "/api/v1/publish/j1/run-again", "phase 24"),
        (Method::GET, "/api/v1/discarded", "phase 24"),
        (Method::POST, "/api/v1/discarded/j1/restore", "phase 24"),
        (Method::GET, "/api/v1/setup/app", "phase 23"),
        (Method::POST, "/api/v1/setup/app", "phase 23"),
        (Method::GET, "/api/v1/oauth/callback", "phase 23"),
        (Method::GET, "/api/v1/github/permissions", "phase 23"),
        (Method::POST, "/api/v1/references/import", "phase 20"),
        (Method::POST, "/api/v1/captures", "iteration 2"),
        (Method::POST, "/api/v1/excerpts/fetch", "iteration 2"),
    ] {
        let r = if method == Method::GET {
            s.get(path)
        } else {
            s.json(method.clone(), path, &json!({}))
        };
        let res = svc.send(r).await;
        assert_eq!(res.status(), StatusCode::NOT_IMPLEMENTED, "{method} {path}");
        let j = json(res).await;
        assert_eq!(j["error"]["code"], "not-implemented");
        assert!(
            j["error"]["message"].as_str().unwrap().contains(phase),
            "{path}"
        );
    }
}

/// 04 M4: `/p/` responses carry the containment headers, errors included,
/// and only GET is allowed there.
#[tokio::test]
async fn m4_p_headers_even_on_errors() {
    let svc = Svc::new().await;
    let res = svc
        .send(req(Method::GET, CAP_PATH).body(Body::empty()).unwrap())
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let h = res.headers();
    assert!(header(h, "content-security-policy").starts_with("sandbox"));
    assert_eq!(header(h, "x-content-type-options"), "nosniff");
    assert_eq!(header(h, "referrer-policy"), "no-referrer");
    assert_eq!(header(h, "access-control-allow-origin"), "*");
    assert!(h.get("access-control-allow-credentials").is_none());
    let res = svc
        .send(req(Method::POST, CAP_PATH).body(Body::empty()).unwrap())
        .await;
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
    let _ = HOST;
}

/// 01 §6.1: status reports the workspace and the feed's rev.
#[tokio::test]
async fn status_reports_the_workspace() {
    let svc = Svc::with_files(&[(
        "_source/a.md",
        b"+++\nid = \"01jd0000000000000000000000\"\nmodule = \"t.page\"\n+++\n\n::: title\nA\n:::\n",
    )])
    .await;
    let s = svc.session().await;
    let j = json(svc.send(s.get("/api/v1/status")).await).await;
    assert!(j["rev"].as_str().is_some());
    assert_eq!(j["auth"]["github"], "not-connected");
    assert_eq!(j["workspace"]["errors"], json!([]), "{j}");
    assert_eq!(j["workspace"]["entries"], 1, "{j}");
}

/// 04 M4, security review finding 4, user decision 2026-12-18 (option
/// b): no UI response carries a session's capability, not even an
/// admitted `GET /` with the cookie, as a server on another local port
/// that receives the cookie could replay it. `frame-src` is the preview
/// route itself. The preview API refuses the cookie alone.
#[tokio::test]
async fn m4_capability_never_in_a_ui_response() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let sid = s.cookie.strip_prefix("sid=").unwrap();
    let cap = svc.state.sessions.check(&[sid], &s.token).unwrap();
    let cap = secrecy::ExposeSecret::expose_secret(&cap);
    let get = |path: &str, host: &str, site: Option<&str>| {
        let mut r = axum::http::Request::builder()
            .uri(path)
            .header("host", host)
            .header("cookie", &s.cookie);
        if let Some(site) = site {
            r = r.header("sec-fetch-site", site);
        }
        r.body(Body::empty()).unwrap()
    };
    for (path, host, site) in [
        ("/", HOST, Some("none")),
        ("/", HOST, None),
        ("/ui/boot.js", HOST, None),
        ("/boot", HOST, None),
        ("/nope", HOST, None),
        ("/", HOST, Some("cross-site")),
        ("/", "evil.example:4321", None),
    ] {
        let res = svc.send(get(path, host, site)).await;
        let csp = header(res.headers(), "content-security-policy");
        assert!(
            csp.contains("frame-src http://127.0.0.1:4321/p/;"),
            "{path} {host} {site:?}: {csp}"
        );
        for (name, value) in res.headers() {
            let value = value.to_str().unwrap_or_default();
            assert!(!value.contains(cap), "{path}: the capability is in {name}");
        }
        let text = String::from_utf8_lossy(&body(res).await).into_owned();
        assert!(!text.contains(cap), "{path}: the capability is in the body");
    }
    // The preview API with the cookie but no header token.
    let res = svc.send(get("/api/v1/preview/bundle", HOST, None)).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    for (name, value) in res.headers() {
        let value = value.to_str().unwrap_or_default();
        assert!(
            !value.contains(cap),
            "preview API: the capability is in {name}"
        );
    }
    let text = String::from_utf8_lossy(&body(res).await).into_owned();
    assert!(
        !text.contains(cap),
        "preview API: the capability is in the body"
    );
}

/// The boot exchange answers bad JSON with the API's own 400, never the
/// parser's text about the body.
#[tokio::test]
async fn boot_with_bad_json_is_the_apis_400() {
    let svc = Svc::new().await;
    for body in ["{\"token\": 5}", "not json", "{}"] {
        let r = req(Method::POST, "/api/v1/boot")
            .header("origin", ORIGIN)
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let res = svc.send(r).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(json(res).await["error"]["code"], "json", "{body}");
    }
}
