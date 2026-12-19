//! Installing a `.sitemod` (01 §2.1 "Install-time validation", §2.2;
//! 04 M8, M11, T4.7, T4.8; phase 07 decision D).
//!
//! [`install`] runs, in order, and stops at the first step that refuses:
//!
//! 1. [`read_package`]: paths, layout, caps, manifest syntax, files the
//!    manifest names, and `[renderer] sha256` (04 M8, M11);
//! 2. the same id and version already installed: identical bytes are a
//!    no-op, other bytes `E-MODULE-HASH`;
//! 3. the parent chain resolves (`E-MODULE-CHAIN`, 01 §2.4), and
//!    [`validate_manifest`] passes with the chain as context (it refuses
//!    `core.*` from packages, 04 M11);
//! 4. the renderer compiles (through the editor's cache, 01 §2.2), its
//!    actual imports are a subset of `capabilities.imports`
//!    (`E-MODULE-IMPORTS`, 01 §4.2), `describe()` equals `schema.json`
//!    (`E-MODULE-SCHEMA`), and jco can turn it into browser glue
//!    (`E-MODULE-TRANSPILE`; 01 §2.2 "transpile for the browser", phase 15
//!    decision D). The glue is thrown away: the editor makes it again in
//!    memory from the hash-checked package when a preview needs it (04
//!    M11), and nothing of it is written to disk;
//! 5. the unchanged `.sitemod` is stored at
//!    `modules/<id>/<version>/package.sitemod`, created only if absent
//!    (decision D), and the registry learns it.

use bytes::Bytes;
use model::manifest::{Capability, Manifest};
use model::{Diagnostic, ModuleSource, SUPPORTED_HOST_API, validate_manifest};
use semver::Version;
use serde_json::Value;
use store::{Precondition, Store};
use wasmtime::Engine;
use wasmtime::component::Component;

use crate::HostError;
use crate::cache::{load_component, sha256_hex};
use crate::codes::{
    E_MODULE_HASH, E_MODULE_IMPORTS, E_MODULE_SCHEMA, E_MODULE_TRANSPILE, E_PACKAGE,
};
use crate::engine::HostEngine;
use crate::package::{Package, SCHEMA_FILE, read_package};
use crate::registry::{ModuleError, Registry, RegistryEntry, package_key, split_errors};

/// The WIT package modules import from (01 §4.1).
pub const WIT_PACKAGE: &str = "site:module";

/// Runs a compiled renderer's `describe()` with its manifest's
/// capabilities and returns its JSON: [`crate::linker::ModuleHost::describe_package`]
/// does it in wasmtime; tests may pass a stub.
pub type Describe<'a> =
    dyn Fn(&Component, &Manifest) -> Result<String, Vec<Diagnostic>> + Sync + 'a;

/// Whether an install wrote anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    /// The package was checked, stored (packages) and registered.
    Installed,
    /// The same bytes were installed already; nothing changed.
    AlreadyInstalled,
}

/// A successful install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The registry entry.
    pub entry: RegistryEntry,
    /// Whether anything was written.
    pub outcome: InstallOutcome,
    /// Validation warnings (such as `W-MANIFEST-SLOT-UNRESOLVED`).
    pub warnings: Vec<Diagnostic>,
}

/// Installs a package (see the module docs for the steps).
///
/// `source` is [`ModuleSource::Package`] for a user's `.sitemod`, stored in
/// the Store, or [`ModuleSource::Builtin`] for bytes the binary supplies,
/// kept in memory and never stored (04 M11). Dev links aren't packages and
/// are refused. `store` holds both `modules/` and the compiled-code cache.
///
/// Compiling and `describe` block; on an async runtime, call this where
/// blocking is allowed (01 §1.1).
pub async fn install(
    engine: &HostEngine,
    store: &dyn Store,
    registry: &mut Registry,
    bytes: Bytes,
    source: ModuleSource,
    describe: &Describe<'_>,
) -> Result<Installed, ModuleError> {
    if source == ModuleSource::DevLink {
        return Err(ModuleError::one(Diagnostic::error(
            E_PACKAGE,
            "dev links are linked from a build folder, not installed from a package",
        )));
    }
    let package = read_package(&bytes).map_err(ModuleError::Refused)?;
    if let Some(entry) = registry
        .same_or_conflict(&package, source)
        .map_err(ModuleError::Refused)?
    {
        return Ok(Installed {
            entry,
            outcome: InstallOutcome::AlreadyInstalled,
            warnings: Vec::new(),
        });
    }
    let m = package.manifest();
    if source == ModuleSource::Builtin && !m.module.id.is_core() {
        return Err(ModuleError::one(
            Diagnostic::error(
                E_PACKAGE,
                format!("the built-in {} must have a core.* id", m.module.id),
            )
            .with_field("module.id"),
        ));
    }
    let ctx = registry
        .validation_context(m, package.probes(), source, None)
        .map_err(ModuleError::Refused)?;
    let warnings = split_errors(validate_manifest(m, &ctx)).map_err(ModuleError::Refused)?;
    check_component(engine, store, &package, describe).await?;
    let entry = RegistryEntry {
        id: m.module.id.clone(),
        version: m.module.version.clone(),
        sha256: package.sha256().to_owned(),
        source,
        manifest: m.clone(),
    };
    let (outcome, builtin) = match source {
        ModuleSource::Package => (store_package(store, &entry, bytes).await?, None),
        _ => (InstallOutcome::Installed, Some(bytes)),
    };
    registry.insert(entry.clone(), builtin);
    Ok(Installed {
        entry,
        outcome,
        warnings,
    })
}

/// Writes the unchanged `.sitemod`, create-only (decision D). If the file
/// appeared meanwhile (another process, a stale registry), identical bytes
/// are a no-op and other bytes are `E-MODULE-HASH`.
async fn store_package(
    store: &dyn Store,
    entry: &RegistryEntry,
    bytes: Bytes,
) -> Result<InstallOutcome, ModuleError> {
    let key = package_key(&entry.id, &entry.version).map_err(ModuleError::Refused)?;
    match store.put(&key, bytes, Precondition::IfNoneMatch).await {
        Ok(_) => Ok(InstallOutcome::Installed),
        Err(store::Error::PreconditionFailed { .. }) => {
            let existing = store.get(&key).await?;
            match existing {
                Some(obj) if sha256_hex(&obj.body) == entry.sha256 => {
                    Ok(InstallOutcome::AlreadyInstalled)
                }
                Some(obj) => Err(ModuleError::one(Diagnostic::error(
                    E_MODULE_HASH,
                    format!(
                        "{} is already installed with sha256 {}; this package has sha256 {}. \
                         Give the new package another version, or uninstall the installed one first",
                        entry.label(),
                        sha256_hex(&obj.body),
                        entry.sha256
                    ),
                ))),
                None => Err(HostError::Internal(format!(
                    "{key} was there for create-only and then wasn't; try again"
                ))
                .into()),
            }
        }
        Err(e) => Err(e.into()),
    }
}

/// The component checks of 01 §2.1: the renderer compiles (through the
/// editor's cache, 01 §2.2), imports only declared capabilities (01 §4.2),
/// `describe()` equals `schema.json`, and it transpiles to browser glue
/// ([`crate::transpile`], `E-MODULE-TRANSPILE`; phase 15 decision D). A
/// package without its own renderer (it inherits its parent's, 01 §2.4)
/// has nothing to check.
pub async fn check_component(
    engine: &HostEngine,
    store: &dyn Store,
    package: &Package,
    describe: &Describe<'_>,
) -> Result<(), ModuleError> {
    let Some(wasm) = package.renderer() else {
        return Ok(());
    };
    let component = match load_component(engine, store, wasm).await {
        Ok((component, _)) => component,
        Err(HostError::Wasmtime(e)) => {
            return Err(ModuleError::one(Diagnostic::error(
                E_PACKAGE,
                format!("the renderer isn't a component this editor can run: {e:#}"),
            )));
        }
        Err(e) => return Err(e.into()),
    };
    let declared = &package.manifest().capabilities.imports;
    let refused = check_imports(engine.engine(), &component, declared);
    if !refused.is_empty() {
        return Err(ModuleError::Refused(refused));
    }
    let described = describe(&component, package.manifest()).map_err(ModuleError::Refused)?;
    if let Some(d) = compare_schema(&described, package.schema()) {
        return Err(ModuleError::one(d));
    }
    check_transpile(wasm).map_err(|d| ModuleError::one(*d))
}

/// `E-MODULE-TRANSPILE` unless the renderer transpiles to the preview
/// worker's glue ([`crate::transpile::transpile`]; 01 §2.2 "transpile for
/// the browser", phase 15 decision D). The glue is dropped; nothing is
/// written.
pub fn check_transpile(wasm: &[u8]) -> Result<(), Box<Diagnostic>> {
    match crate::transpile::transpile(wasm) {
        Ok(_) => Ok(()),
        Err(e) => Err(Box::new(Diagnostic::error(
            E_MODULE_TRANSPILE,
            format!("the renderer can't run in the browser preview: {e}"),
        ))),
    }
}

/// How the host treats one import of a module component (01 §4.2, 04 T4.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportKind {
    /// `site:module/types`: type definitions only, always allowed.
    Types,
    /// A capability interface; allowed only if declared.
    Capability(Capability),
    /// Never linked into a module; the reason is for the message.
    Forbidden(String),
}

/// Classifies a component import name such as `site:module/content@0.1.0`
/// (01 §4.1, §4.2). The version must be this editor's host API minor
/// ([`SUPPORTED_HOST_API`], 0.1.x). render-core's own interfaces
/// (`snapshot`, `editor`, `build`, 04 T4.7), the `renderer` export, WASI
/// and anything outside `site:module` are forbidden.
pub fn classify_import(name: &str) -> ImportKind {
    let forbidden = |why: &str| ImportKind::Forbidden(why.to_owned());
    let Some((path, version)) = name.split_once('@') else {
        return forbidden("it has no version (module imports are site:module/<interface>@0.1.x)");
    };
    let Some(interface) = path
        .strip_prefix(WIT_PACKAGE)
        .and_then(|rest| rest.strip_prefix('/'))
    else {
        if path.starts_with("wasi:") {
            return forbidden("WASI is never linked into a module");
        }
        return forbidden("it isn't a site:module interface");
    };
    let supported = Version::parse(version)
        .is_ok_and(|v| v.major == SUPPORTED_HOST_API.major && v.minor == SUPPORTED_HOST_API.minor);
    if !supported {
        return ImportKind::Forbidden(format!(
            "this editor implements {WIT_PACKAGE}@{}.{}.x",
            SUPPORTED_HOST_API.major, SUPPORTED_HOST_API.minor
        ));
    }
    match interface {
        "types" => ImportKind::Types,
        "content" => ImportKind::Capability(Capability::Content),
        "site" => ImportKind::Capability(Capability::Site),
        "assets" => ImportKind::Capability(Capability::Assets),
        "transclusion" => ImportKind::Capability(Capability::Transclusion),
        "diagnostics" => ImportKind::Capability(Capability::Diagnostics),
        "parent" => ImportKind::Capability(Capability::Parent),
        "snapshot" | "editor" | "build" => forbidden("it is one of render-core's own interfaces"),
        "renderer" => forbidden("modules export it; they never import it"),
        _ => forbidden("it isn't a site:module interface"),
    }
}

/// The manifest spelling of a capability (`capabilities.imports`).
pub fn capability_name(c: Capability) -> &'static str {
    match c {
        Capability::Content => "content",
        Capability::Site => "site",
        Capability::Assets => "assets",
        Capability::Transclusion => "transclusion",
        Capability::Diagnostics => "diagnostics",
        Capability::Parent => "parent",
    }
}

/// `E-MODULE-IMPORTS` for every import that is forbidden or not declared
/// in `capabilities.imports` (01 §4.2). Pure, so it is unit-tested on
/// names.
pub fn check_import_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
    declared: &[Capability],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for name in names {
        let message = match classify_import(name) {
            ImportKind::Types => continue,
            ImportKind::Capability(c) if declared.contains(&c) => continue,
            ImportKind::Capability(c) => format!(
                "the renderer imports {name:?}, but capabilities.imports doesn't list {:?}",
                capability_name(c)
            ),
            ImportKind::Forbidden(why) => {
                format!("the renderer imports {name:?}, which no module may import: {why}")
            }
        };
        out.push(Diagnostic::error(E_MODULE_IMPORTS, message).with_field("capabilities.imports"));
    }
    out
}

/// [`check_import_names`] over a compiled component's actual imports.
pub fn check_imports(
    engine: &Engine,
    component: &Component,
    declared: &[Capability],
) -> Vec<Diagnostic> {
    let ty = component.component_type();
    let names: Vec<&str> = ty.imports(engine).map(|(name, _)| name).collect();
    check_import_names(names, declared)
}

/// `E-MODULE-SCHEMA` unless `describe()`'s JSON equals `schema.json` as
/// JSON values (key order and whitespace don't matter) (01 §2.1).
pub fn compare_schema(described: &str, schema: Option<&[u8]>) -> Option<Diagnostic> {
    let refuse = |message: String| Some(Diagnostic::error(E_MODULE_SCHEMA, message));
    let Some(schema) = schema else {
        return refuse(format!(
            "the package has no {SCHEMA_FILE}; `module build` writes it from describe()"
        ));
    };
    let stored: Value = match serde_json::from_slice(schema) {
        Ok(v) => v,
        Err(e) => return refuse(format!("{SCHEMA_FILE} isn't valid JSON: {e}")),
    };
    let actual: Value = match serde_json::from_str(described) {
        Ok(v) => v,
        Err(e) => return refuse(format!("describe() didn't return valid JSON: {e}")),
    };
    let at = first_difference(&actual, &stored, String::new())?;
    let at = if at.is_empty() { "/".to_owned() } else { at };
    refuse(format!(
        "describe() returns a different schema than {SCHEMA_FILE} (first difference at {at}); \
         rebuild the package"
    ))
}

/// The JSON pointer of the first place where `a` and `b` differ.
fn first_difference(a: &Value, b: &Value, at: String) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            keys.into_iter().find_map(|k| match (x.get(k), y.get(k)) {
                (Some(p), Some(q)) => first_difference(p, q, format!("{at}/{}", pointer_escape(k))),
                _ => Some(format!("{at}/{}", pointer_escape(k))),
            })
        }
        (Value::Array(x), Value::Array(y)) => {
            let shared = x
                .iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (p, q))| first_difference(p, q, format!("{at}/{i}")));
            match shared {
                Some(found) => Some(found),
                None if x.len() != y.len() => Some(format!("{at}/{}", x.len().min(y.len()))),
                None => None,
            }
        }
        _ if a == b => None,
        _ => Some(at),
    }
}

fn pointer_escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t4_7_classify_capability_imports() {
        for (iface, cap) in [
            ("content", Capability::Content),
            ("site", Capability::Site),
            ("assets", Capability::Assets),
            ("transclusion", Capability::Transclusion),
            ("diagnostics", Capability::Diagnostics),
            ("parent", Capability::Parent),
        ] {
            assert_eq!(
                classify_import(&format!("site:module/{iface}@0.1.0")),
                ImportKind::Capability(cap)
            );
            assert_eq!(capability_name(cap), iface);
        }
        assert_eq!(
            classify_import("site:module/types@0.1.0"),
            ImportKind::Types
        );
        assert_eq!(
            classify_import("site:module/types@0.1.7"),
            ImportKind::Types
        );
    }

    #[test]
    fn t4_7_render_core_interfaces_wasi_and_others_are_forbidden() {
        for name in [
            "site:module/snapshot@0.1.0",
            "site:module/editor@0.1.0",
            "site:module/build@0.1.0",
            "site:module/renderer@0.1.0",
            "site:module/nope@0.1.0",
            "site:module/content",
            "site:module/content@0.2.0",
            "site:module/content@1.1.0",
            "site:module/content@x",
            "site:modulex/content@0.1.0",
            "site:other/content@0.1.0",
            "wasi:filesystem/types@0.2.0",
            "wasi:cli/environment@0.2.0",
            "env",
            "",
        ] {
            assert!(
                matches!(classify_import(name), ImportKind::Forbidden(_)),
                "{name}"
            );
        }
        let ImportKind::Forbidden(why) = classify_import("site:module/snapshot@0.1.0") else {
            unreachable!()
        };
        assert!(why.contains("render-core"), "{why}");
        let ImportKind::Forbidden(why) = classify_import("wasi:io/streams@0.2.0") else {
            unreachable!()
        };
        assert!(why.contains("WASI"), "{why}");
    }

    #[test]
    fn t4_7_undeclared_and_forbidden_imports_are_refused() {
        let names = [
            "site:module/types@0.1.0",
            "site:module/content@0.1.0",
            "site:module/site@0.1.0",
            "wasi:io/streams@0.2.0",
        ];
        let out = check_import_names(names, &[Capability::Content]);
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|d| d.code == E_MODULE_IMPORTS));
        assert!(
            out[0].message.contains("doesn't list \"site\""),
            "{}",
            out[0].message
        );
        assert!(out[1].message.contains("WASI"), "{}", out[1].message);
        assert_eq!(out[0].field.as_deref(), Some("capabilities.imports"));
        assert!(check_import_names(names[..2].iter().copied(), &[Capability::Content]).is_empty());
        assert!(check_import_names([], &[]).is_empty());
    }

    /// Phase 15 decision D: a renderer jco can't transpile is refused at
    /// install with its own code, and the reason is in the message.
    #[test]
    fn d_untranspilable_renderer_is_e_module_transpile() {
        let d = check_transpile(b"\0asm\x01\0\0\0").unwrap_err();
        assert_eq!(d.code, E_MODULE_TRANSPILE);
        assert!(d.message.contains("browser preview"), "{}", d.message);
        assert!(d.message.contains("core module"), "{}", d.message);
        let d = check_transpile(b"").unwrap_err();
        assert_eq!(d.code, E_MODULE_TRANSPILE);
    }

    #[test]
    fn schema_compares_json_values() {
        let schema = br#"{ "fields": [ {"name": "a", "kind": "text"} ], "v": 1 }"#;
        assert_eq!(
            compare_schema(
                r#"{"v":1,"fields":[{"kind":"text","name":"a"}]}"#,
                Some(schema)
            ),
            None
        );
        let d = compare_schema(
            r#"{"v":1,"fields":[{"kind":"markdown","name":"a"}]}"#,
            Some(schema),
        )
        .unwrap();
        assert_eq!(d.code, E_MODULE_SCHEMA);
        assert!(d.message.contains("/fields/0/kind"), "{}", d.message);
        let d = compare_schema(r#"{"v":1,"fields":[]}"#, Some(schema)).unwrap();
        assert!(d.message.contains("/fields/0"), "{}", d.message);
        let d = compare_schema(
            r#"{"v":1,"fields":[{"kind":"text","name":"a"}],"x/y":0}"#,
            Some(schema),
        )
        .unwrap();
        assert!(d.message.contains("/x~1y"), "{}", d.message);
        assert!(
            compare_schema("[]", Some(b"{}"))
                .unwrap()
                .message
                .contains("at /")
        );
        assert!(
            compare_schema("{}", None)
                .unwrap()
                .message
                .contains("no schema.json")
        );
        assert!(
            compare_schema("{", Some(b"{}"))
                .unwrap()
                .message
                .contains("describe()")
        );
        assert!(
            compare_schema("{}", Some(b"{"))
                .unwrap()
                .message
                .contains("schema.json isn't")
        );
    }
}
