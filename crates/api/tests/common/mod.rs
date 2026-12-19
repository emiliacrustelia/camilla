//! A service on a throwaway data folder, driven through the router with no
//! socket (phase 14 plan "Tests use the router directly").
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use api::changes::ChangeLog;
use api::state::{AppState, PreviewScripts};
use api::workspace::Workspace;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, Response, StatusCode};
use module_host::HostEngine;
use module_host::pool::CallPool;
use serde_json::Value;
use store::LocalFs;
use tower::ServiceExt;

/// The fake port every test service "listens" on.
pub const PORT: u16 = 4321;
pub const HOST: &str = "127.0.0.1:4321";
pub const ORIGIN: &str = "http://127.0.0.1:4321";
/// Stand-ins for the built preview scripts (phase 15).
pub const WORKER_JS: &str = "/* the preview worker */";
pub const FRAME_JS: &str = "/* the preview frame */";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// xtask's rule for the target folder, shared by every reader (DEC-14 D1).
mod target_dir {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../xtask/src/target_dir.rs"
    ));
}

/// The target folder, as `cargo xtask` finds it (phase 14 decision N).
pub fn target() -> PathBuf {
    target_dir::target_dir(&root(), std::env::var_os("CARGO_TARGET_DIR"))
}

/// `render-core.wasm`; missing is a failure with instructions, never a skip
/// (phase 07 decision G).
pub fn render_core() -> Vec<u8> {
    let path = target().join("render-core.wasm");
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Build it first with `cargo xtask build-wasm`.",
            path.display()
        )
    })
}

/// A running service: its data folder, state and router.
pub struct Svc {
    pub dir: tempfile::TempDir,
    pub state: Arc<AppState>,
    pub app: Router,
}

impl Svc {
    /// A service on an empty data folder.
    pub async fn new() -> Self {
        Self::with_files(&[]).await
    }

    /// A service whose workspace starts with these files (repository
    /// paths, e.g. `_source/a.md`).
    pub async fn with_files(files: &[(&str, &[u8])]) -> Self {
        Self::build(files, |_| {}).await
    }

    /// A service on an empty data folder that serves these dev page files
    /// (phase 15 decision G).
    #[cfg(feature = "dev-pages")]
    #[allow(dead_code)] // Each test binary uses a different part of this module.
    pub async fn with_dev_pages(pages: api::dev_pages::DevPages) -> Self {
        Self::build(&[], move |st| st.dev_pages = pages).await
    }

    async fn build(files: &[(&str, &[u8])], tweak: impl FnOnce(&mut AppState)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        // Claimed first (D5: an unmarked folder with files is refused).
        let store = LocalFs::open(&data).unwrap();
        for (path, bytes) in files {
            let p = data.join("workspace").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
        let engine = HostEngine::new().unwrap();
        let pool = Arc::new(CallPool::with_workers(2).unwrap());
        let changes = Arc::new(ChangeLog::new().unwrap());
        let rc: Arc<[u8]> = render_core().into();
        let ws = Workspace::open(store, engine, pool, changes, &rc)
            .await
            .unwrap();
        let mut state = AppState {
            scripts: PreviewScripts {
                worker: WORKER_JS.into(),
                frame: FRAME_JS.into(),
            },
            ..AppState::new(PORT, ws, data.join("run"), rc)
        };
        tweak(&mut state);
        let state = Arc::new(state);
        let app = api::routes::router(Arc::clone(&state));
        Self { dir, state, app }
    }

    pub fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    /// Sends a request and returns the response.
    pub async fn send(&self, req: Request<Body>) -> Response<Body> {
        self.app.clone().oneshot(req).await.unwrap()
    }

    /// A browser session: (cookie header value, header token).
    pub async fn session(&self) -> Session {
        let token = self.state.sessions.mint_boot(None).unwrap();
        let token = secrecy::ExposeSecret::expose_secret(&token).to_owned();
        let res = self
            .send(
                req(Method::POST, "/api/v1/boot")
                    .header("origin", ORIGIN)
                    .header("sec-fetch-site", "same-origin")
                    .header("content-type", "application/json")
                    .body(Body::from(format!("{{\"token\":\"{token}\"}}")))
                    .unwrap(),
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK);
        let cookie = res.headers()["set-cookie"].to_str().unwrap().to_owned();
        let sid = cookie.split(';').next().unwrap().to_owned();
        let body = json(res).await;
        Session {
            cookie: sid,
            token: body["token"].as_str().unwrap().to_owned(),
        }
    }
}

/// A session's credentials.
#[derive(Clone, Debug)]
pub struct Session {
    /// `sid=<…>`.
    pub cookie: String,
    pub token: String,
}

impl Session {
    /// A same-origin API request with both credentials.
    pub fn api(&self, method: Method, path: &str) -> axum::http::request::Builder {
        let b = req(method.clone(), path)
            .header("cookie", &self.cookie)
            .header("x-camilla-token", &self.token)
            .header("sec-fetch-site", "same-origin");
        if method == Method::GET || method == Method::HEAD {
            b
        } else {
            b.header("origin", ORIGIN)
        }
    }

    /// A same-origin JSON mutation.
    pub fn json(&self, method: Method, path: &str, body: &Value) -> Request<Body> {
        self.api(method, path)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    /// A same-origin GET.
    pub fn get(&self, path: &str) -> Request<Body> {
        self.api(Method::GET, path).body(Body::empty()).unwrap()
    }
}

/// A request to the service with the right Host.
pub fn req(method: Method, path: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(path)
        .header("host", HOST)
}

pub async fn body(res: Response<Body>) -> Vec<u8> {
    axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

pub async fn json(res: Response<Body>) -> Value {
    let b = body(res).await;
    serde_json::from_slice(&b)
        .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&b)))
}

pub fn header<'a>(h: &'a HeaderMap, name: &str) -> &'a str {
    h.get(name).map_or("", |v| v.to_str().unwrap())
}

/// A test module's package (`cargo xtask test-modules --build-only`), or a
/// failure that says how to build it (phase 07 decision G: never skip).
pub fn test_package(id: &str) -> Vec<u8> {
    let path = target()
        .join("test-modules/packages")
        .join(id)
        .join("0.1.0/package.sitemod");
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{} is missing ({e}): run `cargo xtask test-modules --build-only` first \
             (phase 07 decision G: these tests never skip)",
            path.display()
        )
    })
}

/// A file the test-module build wrote, `target/test-modules/<id>/<path>`.
pub fn test_module_file(id: &str, path: &str) -> Vec<u8> {
    let path = target().join("test-modules").join(id).join(path);
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{} is missing ({e}): run `cargo xtask test-modules --build-only` first",
            path.display()
        )
    })
}
