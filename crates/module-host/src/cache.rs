//! The precompiled-component cache in the Store's `cache/` namespace
//! (01 §2.2, §3.5; DEC-16, S15; 04 M14, T4.9).
//!
//! Rules:
//! - A key carries the component's sha256, the full wasmtime version, the
//!   engine's compatibility fingerprint and the editor version, so an
//!   artifact compiled under another `Config` or build is never looked up.
//! - wasmtime also refuses artifacts whose module-version string isn't this
//!   build's ([`crate::engine::module_version_tag`]).
//! - Artifacts are read only from this namespace, as bytes. Deserializing
//!   from bytes copies them, so a later write to the file can't change code
//!   that is running. Writes go through the Store, which writes a temp file
//!   and renames it into place (01 §5.3).
//! - An entry that fails to deserialize is compiled again and replaced.

use sha2::{Digest, Sha256};
use store::{Key, Precondition, Store};
use wasmtime::Engine;
use wasmtime::component::Component;

use crate::HostError;
use crate::engine::{EDITOR_VERSION, HostEngine, WASMTIME_VERSION};

/// Where a component came from, for tests and logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheOutcome {
    /// Deserialized from the cache.
    Loaded,
    /// Compiled and written to the cache (nothing usable was there).
    Compiled,
}

/// Lowercase hex sha256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The cache key for `wasm` under `engine` (DEC-16).
pub fn cache_key(engine: &HostEngine, wasm: &[u8]) -> Result<Key, HostError> {
    let name = format!(
        "cache/cwasm/{}-wasmtime-{WASMTIME_VERSION}-editor-{EDITOR_VERSION}-{}.cwasm",
        sha256_hex(wasm),
        engine.compatibility_fingerprint()
    );
    Key::parse(&name).map_err(|e| HostError::Internal(format!("cache key {name:?}: {e}")))
}

/// Loads `wasm`'s compiled form from the cache, or compiles and stores it.
///
/// Compiling blocks for a few hundred milliseconds per MB (S15); callers on
/// an async runtime run this where blocking is allowed.
pub async fn load_component(
    engine: &HostEngine,
    store: &dyn Store,
    wasm: &[u8],
) -> Result<(Component, CacheOutcome), HostError> {
    let key = cache_key(engine, wasm)?;
    if let Some(obj) = store.get(&key).await?
        && let Ok(c) = deserialize_own_cache(engine.engine(), &obj.body)
    {
        return Ok((c, CacheOutcome::Loaded));
    }
    let component = Component::new(engine.engine(), wasm)?;
    let bytes = component.serialize()?;
    // A full disk or a read-only cache costs a recompile next time, nothing
    // more: the cache is rebuildable (01 §5.3).
    let _ = store.put(&key, bytes.into(), Precondition::None).await;
    Ok((component, CacheOutcome::Compiled))
}

/// Deserializes an artifact read from the editor's own cache.
#[allow(unsafe_code)]
pub(crate) fn deserialize_own_cache(engine: &Engine, bytes: &[u8]) -> wasmtime::Result<Component> {
    // SAFETY: `Component::deserialize` trusts its input to be wasmtime's own
    // output. `bytes` come only from the `cache/cwasm/` namespace, which
    // only `load_component` writes, from `Component::serialize` in this
    // binary (01 §2.2, DEC-16). The key names the wasmtime version, the
    // compatibility fingerprint and the editor version, and the
    // module-version string makes wasmtime refuse artifacts from any other
    // build. Deserializing from bytes copies them, so a later rewrite of the
    // file can't change loaded code. A same-user attacker who rewrites the
    // cache is outside the threat model (04 T4.9: Low, own cache only).
    unsafe { Component::deserialize(engine, bytes) }
}
