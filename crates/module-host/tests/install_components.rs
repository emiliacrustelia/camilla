//! Install with real module components: imports ⊆ `capabilities.imports`
//! (01 §4.2, 04 T4.7) and a parent chain of real modules (01 §2.4).
//!
//! Needs the test modules from `cargo xtask test-modules --build-only`
//! (`target/test-modules/<id>/renderer.wasm`). A missing file fails the
//! test with that command; tests never skip (phase 07 decision G).
//!
//! `describe` is a stub that returns the package's `schema.json`; the
//! `describe() == schema.json` rule itself is tested in `packages.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use model::manifest::Capability;
use model::{Manifest, ModuleId, ModuleSource, SafePath};
use module_host::HostEngine;
use module_host::cache::{load_component, sha256_hex};
use module_host::codes::E_MODULE_IMPORTS;
use module_host::install::{ImportKind, InstallOutcome, capability_name, classify_import, install};
use module_host::linker::ModuleHost;
use module_host::package::pack;
use module_host::registry::{ModuleError, Registry};
use semver::Version;
use store::LocalFs;
use wasmtime::component::Component;

/// The test modules' schema (every one describes no fields yet).
const SCHEMA: &str = r#"{"fields":[]}"#;

/// `target/test-modules/<id>/renderer.wasm`, or a failure that says how
/// to build it (decision G).
fn test_module(id: &str) -> Vec<u8> {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "..",
        "..",
        "target",
        "test-modules",
        id,
        "renderer.wasm",
    ]
    .iter()
    .collect();
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{} is missing ({e}): run `cargo xtask test-modules --build-only` first \
             (phase 07 decision G: these tests never skip)",
            path.display()
        )
    })
}

struct Env {
    _dir: tempfile::TempDir,
    store: LocalFs,
    engine: HostEngine,
    registry: Registry,
    /// Runs the real `describe()` (render-core.wasm, decision G).
    host: ModuleHost,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalFs::open(dir.path()).unwrap();
    let engine = HostEngine::new().unwrap();
    let host = ModuleHost::new(&engine, common::render_core(&engine));
    Env {
        _dir: dir,
        store,
        engine,
        registry: Registry::new(),
        host,
    }
}

impl Env {
    /// The capabilities a component actually imports, and its forbidden
    /// imports.
    async fn imports(&self, wasm: &[u8]) -> (BTreeSet<Capability>, Vec<String>) {
        let (component, _) = load_component(&self.engine, &self.store, wasm)
            .await
            .unwrap();
        let ty = component.component_type();
        let mut caps = BTreeSet::new();
        let mut forbidden = Vec::new();
        for (name, _) in ty.imports(self.engine.engine()) {
            match classify_import(name) {
                ImportKind::Types => {}
                ImportKind::Capability(c) => {
                    caps.insert(c);
                }
                ImportKind::Forbidden(_) => forbidden.push(name.to_owned()),
            }
        }
        (caps, forbidden)
    }

    async fn install(
        &mut self,
        id: &str,
        parent: Option<&str>,
        wasm: &[u8],
        caps: &BTreeSet<Capability>,
    ) -> Result<InstallOutcome, ModuleError> {
        let bytes = package(id, parent, wasm, caps);
        let host = &self.host;
        install(
            &self.engine,
            &self.store,
            &mut self.registry,
            bytes.into(),
            ModuleSource::Package,
            &|c: &Component, m: &Manifest| host.describe_package(c, m),
        )
        .await
        .map(|i| i.outcome)
    }
}

fn package(id: &str, parent: Option<&str>, wasm: &[u8], caps: &BTreeSet<Capability>) -> Vec<u8> {
    let mut manifest = format!(
        "[module]\nid = \"{id}\"\nversion = \"0.1.0\"\nhost-api = \"^0.1\"\nformat = \"test/1\"\n"
    );
    if let Some(parent) = parent {
        manifest.push_str(&format!(
            "parent = {{ id = \"{parent}\", version = \"^0.1\" }}\n"
        ));
    }
    let imports: Vec<String> = caps
        .iter()
        .map(|c| format!("\"{}\"", capability_name(*c)))
        .collect();
    manifest.push_str(&format!(
        "\n[renderer]\nwasm = \"renderer.wasm\"\nsha256 = \"{}\"\n\n[capabilities]\nimports = [{}]\n",
        sha256_hex(wasm),
        imports.join(", ")
    ));
    let mut files = BTreeMap::new();
    files.insert(
        SafePath::parse("module.toml").unwrap(),
        manifest.into_bytes(),
    );
    files.insert(SafePath::parse("renderer.wasm").unwrap(), wasm.to_vec());
    files.insert(
        SafePath::parse("schema.json").unwrap(),
        SCHEMA.as_bytes().to_vec(),
    );
    pack(&files).unwrap()
}

/// 01 §4.2: `t.echo` installs when it declares what it imports, and is
/// refused with `E-MODULE-IMPORTS` when a capability it imports is left
/// out.
#[tokio::test]
async fn t4_7_t_echo_installs_with_its_declared_imports_only() {
    let wasm = test_module("t.echo");
    let mut e = env();
    let (caps, forbidden) = e.imports(&wasm).await;
    assert!(forbidden.is_empty(), "t.echo imports {forbidden:?}");
    for left_out in &caps {
        let mut fewer = caps.clone();
        fewer.remove(left_out);
        let r = e.install("t.echo", None, &wasm, &fewer).await;
        let Err(ModuleError::Refused(diags)) = r else {
            panic!("expected E-MODULE-IMPORTS without {left_out:?}, got {r:?}");
        };
        assert!(
            diags.iter().all(|d| d.code == E_MODULE_IMPORTS),
            "{diags:#?}"
        );
        assert!(
            diags.iter().any(|d| d
                .message
                .contains(&format!("{:?}", capability_name(*left_out)))),
            "{diags:#?}"
        );
    }
    let outcome = e.install("t.echo", None, &wasm, &caps).await.unwrap();
    assert_eq!(outcome, InstallOutcome::Installed);
}

/// 01 §4.2, 04 T4.7: `t.badimport` imports an interface it doesn't
/// declare, so it is refused at install (the instantiation half is the
/// linker's test).
#[tokio::test]
async fn t4_7_t_badimport_is_refused_at_install() {
    let wasm = test_module("t.badimport");
    let mut e = env();
    let r = e
        .install("t.badimport", None, &wasm, &BTreeSet::new())
        .await;
    let Err(ModuleError::Refused(diags)) = r else {
        panic!("expected E-MODULE-IMPORTS, got {r:?}");
    };
    assert!(!diags.is_empty());
    assert!(
        diags.iter().all(|d| d.code == E_MODULE_IMPORTS),
        "{diags:#?}"
    );
    assert!(e.registry.entries().next().is_none());
}

/// 01 §2.4: `t.child` (parent `t.echo`) installs once its parent is
/// installed, and its chain resolves to the two modules.
#[tokio::test]
async fn t_child_installs_after_its_parent() {
    let echo = test_module("t.echo");
    let child = test_module("t.child");
    let mut e = env();
    let (echo_caps, _) = e.imports(&echo).await;
    let (child_caps, forbidden) = e.imports(&child).await;
    assert!(forbidden.is_empty(), "t.child imports {forbidden:?}");
    assert!(
        child_caps.contains(&Capability::Parent),
        "t.child delegates through parent::render"
    );

    let r = e
        .install("t.child", Some("t.echo"), &child, &child_caps)
        .await;
    let Err(ModuleError::Refused(diags)) = r else {
        panic!("expected E-MODULE-CHAIN, got {r:?}");
    };
    assert_eq!(diags[0].code, "E-MODULE-CHAIN", "{diags:#?}");

    e.install("t.echo", None, &echo, &echo_caps).await.unwrap();
    e.install("t.child", Some("t.echo"), &child, &child_caps)
        .await
        .unwrap();
    let chain = e
        .registry
        .resolve_chain(
            &ModuleId::parse("t.child").unwrap(),
            &Version::new(0, 1, 0),
            None,
        )
        .unwrap();
    let ids: Vec<&str> = chain.iter().map(|x| x.id.as_str()).collect();
    assert_eq!(ids, ["t.child", "t.echo"]);
}
