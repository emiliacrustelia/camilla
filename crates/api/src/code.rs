//! The preview's code, made and kept in memory (01 §1.3, §3.5, §6.2, §7.1;
//! 04 M4, M11; phase 15 decision D).
//!
//! - **Glue** ([`PreviewCode::glue`]): jco glue and core wasm from
//!   [`module_host::transpile`], cached by (component sha256,
//!   [`TRANSPILER`]). render-core's comes from the bytes the binary embeds,
//!   a module's from its package's renderer as the workspace load read and
//!   hash-checked it (04 M11); never from disk. Each is made once, on first
//!   need, off the async threads; a refusal is kept too, so it isn't
//!   retried on every request.
//! - **Packages** ([`PreviewCode::remember`]): the packages the bundle
//!   named, by package sha256, so `/p/{cap}/m/…` can serve their library
//!   files and media assets ([`servable`]) and nothing else.
//!
//! Entries stay until the service stops: one per component and package a
//! bundle has named, so the memory is bounded by what is installed during
//! the run. `/p/{cap}/g/…` and `/p/{cap}/m/…` serve only what is here, so a
//! URL the bundle never gave is a 404.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::body::Bytes;
use module_host::package::Package;
use module_host::transpile::{Glue, TRANSPILER, TranspileError, transpile};
use tokio::sync::OnceCell;

use crate::error::{ApiError, ApiResult};

/// `Content-Type` of glue and library scripts.
pub const JS: &str = "text/javascript; charset=utf-8";
/// `Content-Type` of core wasm.
pub const WASM: &str = "application/wasm";
/// `Content-Type` of library style sheets.
pub const CSS: &str = "text/css; charset=utf-8";

/// A glue, or why the component has none.
pub type GlueResult = Result<Arc<Glue>, TranspileError>;

/// (component sha256, transpiler): the glue cache key (decision D).
type GlueKey = (String, &'static str);

/// The preview's code cache (see the module docs).
#[derive(Default)]
pub struct PreviewCode {
    /// The sha256 of the embedded render-core.wasm, hashed once.
    render_core_sha256: OnceCell<String>,
    glue: Mutex<HashMap<GlueKey, Arc<OnceCell<GlueResult>>>>,
    packages: Mutex<HashMap<String, Arc<Package>>>,
}

/// Counts only: never file bytes.
impl std::fmt::Debug for PreviewCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let glue = self
            .glue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        let packages = self
            .packages
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        f.debug_struct("PreviewCode")
            .field("glue", &glue)
            .field("packages", &packages)
            .finish_non_exhaustive()
    }
}

/// Something whose bytes are a component: render-core's embedded bytes, or
/// a package's renderer.
pub trait ComponentBytes: Send + 'static {
    /// The component's bytes.
    fn bytes(&self) -> &[u8];
}

impl ComponentBytes for Arc<[u8]> {
    fn bytes(&self) -> &[u8] {
        self
    }
}

/// A package's own renderer (01 §2.1), read and hash-checked at load.
#[derive(Debug, Clone)]
pub struct Renderer(pub Arc<Package>);

impl ComponentBytes for Renderer {
    fn bytes(&self) -> &[u8] {
        self.0.renderer().unwrap_or_default()
    }
}

/// Why [`PreviewCode::glue`] left the cache empty.
enum NotCached {
    /// The bytes don't hash to their key.
    Mismatch,
    /// The transpile task couldn't run.
    Task(ApiError),
}

impl PreviewCode {
    /// The lowercase hex sha256 of render-core's embedded bytes, hashed
    /// once, off the async threads (a few MiB).
    pub async fn render_core_sha256(&self, wasm: &Arc<[u8]>) -> ApiResult<String> {
        let wasm = Arc::clone(wasm);
        self.render_core_sha256
            .get_or_try_init(|| async move {
                tokio::task::spawn_blocking(move || module_host::cache::sha256_hex(&wasm))
                    .await
                    .map_err(|e| ApiError::internal(&e))
            })
            .await
            .cloned()
    }

    /// The glue of the component `bytes`, whose sha256 is `sha256`: made
    /// on first need off the async threads, then cached (decision D).
    /// `Err` only if the transpile task couldn't run; a component jco
    /// refuses is `Ok(Err(…))`.
    ///
    /// The bytes are hashed before they are transpiled, and bytes that
    /// don't match `sha256` give `Ok(Err(TranspileError::Output))` without
    /// filling the cache: what is cached under a key, glue or refusal, is
    /// always that of the bytes the key names, and the right bytes can
    /// still fill it later (04 M11).
    pub async fn glue<B: ComponentBytes>(&self, sha256: &str, bytes: B) -> ApiResult<GlueResult> {
        let cell = {
            let mut glue = self.glue.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(
                glue.entry((sha256.to_owned(), TRANSPILER))
                    .or_insert_with(|| Arc::new(OnceCell::new())),
            )
        };
        let expected = sha256.to_owned();
        let result = cell
            .get_or_try_init(|| async move {
                tokio::task::spawn_blocking(move || {
                    let bytes = bytes.bytes();
                    // The key must be the hash of what is transpiled.
                    if module_host::cache::sha256_hex(bytes) != expected {
                        return Err(NotCached::Mismatch);
                    }
                    Ok(transpile(bytes).map(Arc::new))
                })
                .await
                .map_err(|e| NotCached::Task(ApiError::internal(&e)))?
            })
            .await;
        match result {
            Ok(glue) => Ok(glue.clone()),
            Err(NotCached::Mismatch) => Ok(Err(TranspileError::Output(
                "the component's bytes don't have the expected sha256".to_owned(),
            ))),
            Err(NotCached::Task(e)) => Err(e),
        }
    }

    /// A file of a glue already made: its type and bytes, or `None` for a
    /// component not in the cache, one jco refused, or a name it didn't
    /// produce (04 M4).
    pub fn glue_file(&self, component_sha256: &str, name: &str) -> Option<(&'static str, Bytes)> {
        let cell = {
            let glue = self.glue.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(glue.get(&(component_sha256.to_owned(), TRANSPILER))?)
        };
        let glue = cell.get()?.as_ref().ok()?;
        let file = glue.file(name)?;
        let mime = if file.name == glue.js.name { JS } else { WASM };
        Some((mime, file.bytes.clone()))
    }

    /// Lets `/p/{cap}/m/<sha256>/…` serve this package's servable files.
    pub fn remember(&self, package: &Arc<Package>) {
        self.packages
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(package.sha256().to_owned())
            .or_insert_with(|| Arc::clone(package));
    }

    /// A file of a remembered package, if [`servable`]: its type and
    /// bytes.
    pub fn package_file(&self, package_sha256: &str, path: &str) -> Option<(&'static str, Bytes)> {
        let package = {
            let packages = self.packages.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(packages.get(package_sha256)?)
        };
        let mime = servable(&package, path)?;
        let bytes = package.file(path)?;
        Some((mime, Bytes::copy_from_slice(bytes)))
    }
}

/// The type of a package file the preview may serve, or `None` (04 M4):
///
/// - a `[[libraries]]` script (`.js`, `.mjs`) or style sheet (`.css`) the
///   manifest declares (01 §2.1 M1b), outside `editor/` and `checks/`;
/// - a file under `assets/` on the media allowlist
///   ([`engine::media::mime`]; 01 §2.4 "Assets").
///
/// Never `module.toml`, the renderer, `schema.json`, editor files, check
/// probes or anything else.
pub fn servable(package: &Package, path: &str) -> Option<&'static str> {
    if path.starts_with("editor/") || path.starts_with("checks/") {
        return None;
    }
    let m = package.manifest();
    let declared = m
        .libraries
        .iter()
        .any(|lib| lib.script.as_str() == path || lib.css.iter().any(|css| css.as_str() == path));
    if declared {
        return match path.rsplit_once('.').map(|(_, ext)| ext) {
            Some("js" | "mjs") => Some(JS),
            Some("css") => Some(CSS),
            _ => None,
        };
    }
    if path.starts_with("assets/") {
        return engine::media::mime(path);
    }
    None
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use model::SafePath;
    use module_host::package::{pack, read_package};

    use super::*;

    /// 04 M4: a package's servable files are its declared library scripts
    /// and style sheets (by type) and its allowlisted media under
    /// `assets/`; nothing else.
    #[test]
    fn m4_servable_package_files() {
        let manifest = "[module]\nid = \"t.x\"\nversion = \"0.1.0\"\nhost-api = \"^0.1\"\n\
             format = \"x/1\"\n\n[[libraries]]\nname = \"a\"\nscript = \"lib/a.js\"\n\
             css = [\"lib/a.css\"]\n";
        let mut files = BTreeMap::new();
        for (path, bytes) in [
            ("module.toml", manifest.as_bytes()),
            ("lib/a.js", b"x".as_slice()),
            ("lib/a.css", b"x"),
            ("lib/other.js", b"x"),
            ("editor/c.js", b"x"),
            ("assets/i.svg", b"<svg/>"),
            ("assets/i.js", b"x"),
            ("checks/k.js", b"x"),
        ] {
            files.insert(SafePath::parse(path).unwrap(), bytes.to_vec());
        }
        let package = read_package(&pack(&files).unwrap()).unwrap();
        assert_eq!(servable(&package, "lib/a.js"), Some(JS));
        assert_eq!(servable(&package, "lib/a.css"), Some(CSS));
        assert_eq!(servable(&package, "assets/i.svg"), Some("image/svg+xml"));
        for path in [
            "module.toml",
            "lib/other.js",
            "editor/c.js",
            "assets/i.js",
            "checks/k.js",
            "assets/../module.toml",
            "",
        ] {
            assert_eq!(servable(&package, path), None, "{path}");
        }
    }

    /// Logging rules: the cache's `Debug` shows counts, never file bytes.
    #[test]
    fn debug_shows_counts_not_bytes() {
        let code = PreviewCode::default();
        assert_eq!(
            format!("{code:?}"),
            "PreviewCode { glue: 0, packages: 0, .. }"
        );
    }
}
