//! `cargo xtask test-modules [--build-only]` (phase 07 task 10): builds the
//! test modules in `tests/modules/*` and, without `--build-only`, runs the
//! module host's tests against them.
//!
//! Each test module is a `cdylib` crate. All are built in one cargo run for
//! `wasm32-unknown-unknown` with the `wasm` profile and the same path
//! remapping as `build-wasm`, and each core module is wrapped as a
//! component in-process with `wit-component`. A crate holds one manifest,
//! `module.toml`, or several in `manifests/*.toml` (the nine `t.deep-k`
//! modules share one renderer). For every manifest the task writes
//! `target/test-modules/<module id>/` with:
//!
//! - `renderer.wasm`: the component;
//! - `module.toml`: the manifest, its `[renderer] sha256` set to the
//!   component's hash (the source manifests hold a placeholder);
//! - `schema.json`: the crate's `schema.json`, which the renderer's
//!   `describe()` returns with `include_str!`.
//!
//! It prints each component's sha256 and its imports. Without
//! `--build-only` it then builds `target/render-core.wasm` and runs
//! `cargo test -p module-host --test modules --locked`. Tests that need
//! these artifacts fail with a message when they are missing, never skip
//! (phase 07 decision G).

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use model::Manifest;
use wasmparser::{Parser, Payload};

use crate::build_wasm::{self, Machine, PROFILE, TARGET};
use crate::check_imports;

/// Where the artifacts go, under the target directory.
pub const OUT_DIR: &str = "test-modules";
/// The test module crates, under the workspace root.
pub const MODULES_DIR: &str = "tests/modules";
/// The module host's test of the test modules (the phase lead's file).
pub const HOST_TEST: &str = "crates/module-host/tests/modules.rs";
/// The `[renderer] sha256` in the source manifests; the task replaces it.
pub const PLACEHOLDER_SHA256: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";
/// The component's file name in a package (01 §2.1).
pub const RENDERER_FILE: &str = "renderer.wasm";
/// The field schema's file name in a package (01 §2.1).
pub const SCHEMA_FILE: &str = "schema.json";
/// The interface every module exports (01 §4.1).
pub const RENDERER_EXPORT: &str = "site:module/renderer@0.1.0";

/// One test module crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestCrate {
    /// The cargo package name, e.g. `t-echo`.
    pub package: String,
    /// The crate's folder, relative to the workspace root.
    pub dir: PathBuf,
    /// Its manifests, relative to the workspace root, sorted.
    pub manifests: Vec<PathBuf>,
}

impl TestCrate {
    /// The core module cargo writes, e.g. `t_echo.wasm`.
    pub fn core_module_file(&self) -> String {
        format!("{}.wasm", self.package.replace('-', "_"))
    }
}

/// The `name` in the `[package]` table of a `Cargo.toml`.
pub fn package_name(cargo_toml: &str) -> Option<String> {
    let mut in_package = false;
    for line in cargo_toml.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package && let Some(value) = line.strip_prefix("name = \"") {
            return value.strip_suffix('"').map(str::to_owned);
        }
    }
    None
}

/// Every test module crate under `root/tests/modules`, sorted by folder.
pub fn discover(root: &Path) -> Result<Vec<TestCrate>, String> {
    let base = root.join(MODULES_DIR);
    let entries = fs::read_dir(&base).map_err(|e| format!("cannot read {MODULES_DIR}/: {e}"))?;
    let mut dirs = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot read {MODULES_DIR}/: {e}"))?
            .path();
        if path.join("Cargo.toml").is_file() {
            dirs.push(path);
        }
    }
    dirs.sort();
    let mut crates = Vec::new();
    for path in dirs {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dir = Path::new(MODULES_DIR).join(&name);
        let cargo_toml = fs::read_to_string(path.join("Cargo.toml"))
            .map_err(|e| format!("cannot read {}/Cargo.toml: {e}", dir.display()))?;
        let package = package_name(&cargo_toml)
            .ok_or_else(|| format!("{}/Cargo.toml has no [package] name", dir.display()))?;
        let mut manifests = Vec::new();
        if path.join("module.toml").is_file() {
            manifests.push(dir.join("module.toml"));
        }
        if let Ok(entries) = fs::read_dir(path.join("manifests")) {
            let mut more: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "toml"))
                .filter_map(|p| p.file_name().map(|n| dir.join("manifests").join(n)))
                .collect();
            more.sort();
            manifests.extend(more);
        }
        if manifests.is_empty() {
            return Err(format!(
                "{} has neither module.toml nor manifests/*.toml",
                dir.display()
            ));
        }
        crates.push(TestCrate {
            package,
            dir,
            manifests,
        });
    }
    if crates.is_empty() {
        return Err(format!("no test module crates in {MODULES_DIR}/"));
    }
    Ok(crates)
}

/// The cargo arguments that build every crate in `crates` (M21:
/// `--locked`).
pub fn cargo_args(crates: &[TestCrate], target_dir: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["build".into()];
    for c in crates {
        args.push("-p".into());
        args.push(c.package.clone().into());
    }
    for a in [
        "--target",
        TARGET,
        "--profile",
        PROFILE,
        "--locked",
        "--target-dir",
    ] {
        args.push(a.into());
    }
    args.push(target_dir.as_os_str().to_owned());
    args
}

/// `manifest` with its one `sha256 = "…"` line, which must hold
/// [`PLACEHOLDER_SHA256`], set to `sha256`. The placeholder keeps a real
/// (and soon stale) hash out of the source manifests.
pub fn fill_sha256(manifest: &str, sha256: &str) -> Result<String, String> {
    let placeholder = format!("sha256 = \"{PLACEHOLDER_SHA256}\"");
    let mut found = 0;
    let mut out = String::with_capacity(manifest.len());
    for line in manifest.split_inclusive('\n') {
        let code = line.trim();
        if code.starts_with("sha256") {
            if code != placeholder {
                return Err(format!(
                    "[renderer] must hold `{placeholder}`; the task fills it in"
                ));
            }
            found += 1;
            let ending = if line.ends_with('\n') { "\n" } else { "" };
            out.push_str(&format!("sha256 = \"{sha256}\"{ending}"));
        } else {
            out.push_str(line);
        }
    }
    match found {
        1 => Ok(out),
        n => Err(format!("expected one sha256 line in [renderer], found {n}")),
    }
}

/// The top-level imports of a component: the interfaces a host must link
/// (01 §4.2). Imports inside it, which it satisfies itself, are left out.
pub fn component_imports(bytes: &[u8]) -> Result<Vec<String>, String> {
    Ok(check_imports::list_imports(bytes)?
        .into_iter()
        .filter_map(|i| i.strip_prefix("component: ").map(str::to_owned))
        .collect())
}

/// The top-level exports of a component.
pub fn component_exports(bytes: &[u8]) -> Result<Vec<String>, String> {
    let invalid = |e: wasmparser::BinaryReaderError| format!("not a valid wasm binary: {e}");
    // How many modules or components enclose the payload; 1 is the top level.
    let mut depth = 0usize;
    let mut exports = Vec::new();
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(invalid)? {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth = depth.saturating_sub(1),
            Payload::ComponentExportSection(reader) if depth == 1 => {
                for export in reader {
                    exports.push(export.map_err(invalid)?.name.name.to_owned());
                }
            }
            _ => {}
        }
    }
    Ok(exports)
}

/// A built component.
struct Built {
    bytes: Vec<u8>,
    sha256: String,
    imports: Vec<String>,
    exports: Vec<String>,
}

/// Builds every crate's component (one cargo run) and checks it for local
/// paths and for the `renderer` export.
fn build_components(machine: &Machine, crates: &[TestCrate]) -> Result<Vec<Built>, String> {
    let target_dir = machine.target_dir();
    let rustflags = build_wasm::encoded_rustflags(&build_wasm::remaps(machine, &target_dir))?;
    let mut err = io::stderr();
    let _ = writeln!(
        err,
        "xtask: [test-modules] cargo build ({} crates) --target {TARGET} --profile {PROFILE} --locked",
        crates.len()
    );
    let status = Command::new(&machine.cargo)
        .args(cargo_args(crates, &target_dir))
        .current_dir(&machine.root)
        // As in build-wasm: exactly these flags, whatever the environment.
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags)
        .env_remove("RUSTFLAGS")
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build failed ({status})"));
    }
    let mut local: Vec<&Path> = vec![machine.root.as_path()];
    local.extend(machine.homes.iter().map(PathBuf::as_path));
    let mut built = Vec::new();
    for c in crates {
        let file = c.core_module_file();
        let core = fs::read(target_dir.join(TARGET).join(PROFILE).join(&file))
            .map_err(|e| format!("cannot read the core module {file}: {e}"))?;
        let bytes = build_wasm::componentize(&core).map_err(|e| format!("{}: {e}", c.package))?;
        if build_wasm::contains_local_path(&bytes, &local) {
            return Err(format!(
                "{}: the component contains an absolute path from this machine",
                c.package
            ));
        }
        let sha256 = build_wasm::sha256_hex(&bytes);
        let imports = component_imports(&bytes).map_err(|e| format!("{}: {e}", c.package))?;
        let exports = component_exports(&bytes).map_err(|e| format!("{}: {e}", c.package))?;
        if !exports.iter().any(|e| e == RENDERER_EXPORT) {
            return Err(format!(
                "{}: the component doesn't export {RENDERER_EXPORT} (no export_module!?)",
                c.package
            ));
        }
        built.push(Built {
            bytes,
            sha256,
            imports,
            exports,
        });
    }
    Ok(built)
}

/// "a, b", or "none".
fn list(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_owned()
    } else {
        items.join(", ")
    }
}

/// Writes `target/test-modules/<id>/` for every manifest of `c`.
fn write_modules(
    root: &Path,
    out_dir: &Path,
    c: &TestCrate,
    built: &Built,
    ids: &mut BTreeSet<String>,
) -> Result<(), String> {
    let schema = fs::read(root.join(&c.dir).join(SCHEMA_FILE))
        .map_err(|e| format!("cannot read {}/{SCHEMA_FILE}: {e}", c.dir.display()))?;
    let mut written = Vec::new();
    for path in &c.manifests {
        let shown = path.display();
        let source =
            fs::read_to_string(root.join(path)).map_err(|e| format!("cannot read {shown}: {e}"))?;
        let filled = fill_sha256(&source, &built.sha256).map_err(|e| format!("{shown}: {e}"))?;
        let manifest = Manifest::parse(&filled).map_err(|d| format!("{shown}: {d}"))?;
        let renderer = manifest
            .renderer
            .as_ref()
            .ok_or_else(|| format!("{shown}: no [renderer]"))?;
        if renderer.wasm.as_str() != RENDERER_FILE || renderer.sha256 != built.sha256 {
            return Err(format!(
                "{shown}: [renderer] must name {RENDERER_FILE} with the filled sha256"
            ));
        }
        let id = manifest.module.id.to_string();
        if !ids.insert(id.clone()) {
            return Err(format!("{shown}: the module id {id} is used twice"));
        }
        let dir = out_dir.join(&id);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create target/{OUT_DIR}/{id}: {e}"))?;
        for (name, bytes) in [
            (RENDERER_FILE, built.bytes.as_slice()),
            ("module.toml", filled.as_bytes()),
            (SCHEMA_FILE, schema.as_slice()),
        ] {
            fs::write(dir.join(name), bytes)
                .map_err(|e| format!("cannot write target/{OUT_DIR}/{id}/{name}: {e}"))?;
        }
        written.push(id);
    }
    let _ = writeln!(io::stdout(), "  modules: {}", written.join(", "));
    Ok(())
}

/// `cargo xtask test-modules [--build-only]`.
pub fn run(machine: &Machine, build_only: bool) -> Result<(), String> {
    let root = &machine.root;
    let crates = discover(root)?;
    let built = build_components(machine, &crates)?;
    let out_dir = machine.target_dir().join(OUT_DIR);
    build_wasm::remove_dir(&out_dir)?;
    let mut ids = BTreeSet::new();
    let mut out = io::stdout();
    for (c, b) in crates.iter().zip(&built) {
        let _ = writeln!(
            out,
            "{}: {} bytes, sha256 {}",
            c.package,
            b.bytes.len(),
            b.sha256
        );
        let _ = writeln!(out, "  imports: {}", list(&b.imports));
        let _ = writeln!(out, "  exports: {}", list(&b.exports));
        write_modules(root, &out_dir, c, b, &mut ids)?;
    }
    let _ = writeln!(
        io::stdout(),
        "target/{OUT_DIR}: {} modules from {} crates",
        ids.len(),
        crates.len()
    );
    if build_only {
        return Ok(());
    }
    if !root.join(HOST_TEST).is_file() {
        return Err(format!(
            "{HOST_TEST} doesn't exist yet, so there is nothing to run; the modules are \
             built (use --build-only to stop here)"
        ));
    }
    // The host tests load render-core.wasm too.
    build_wasm::run(machine, false)?;
    let mut err = io::stderr();
    let _ = writeln!(
        err,
        "xtask: [test-modules] cargo test -p module-host --test modules --locked"
    );
    let status = Command::new(&machine.cargo)
        .args(["test", "-p", "module-host", "--test", "modules", "--locked"])
        .current_dir(root)
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the module host's tests failed ({status})"))
    }
}

#[cfg(test)]
mod tests {
    use model::manifest::Capability;
    use model::{ModuleSource, ValidationContext, validate_manifest};

    use super::*;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    #[test]
    fn package_name_reads_the_package_table_only() {
        let toml = "[workspace]\nname = \"no\"\n\n[package]\nversion = \"1\"\nname = \"t-echo\"\n\n[lib]\nname = \"other\"\n";
        assert_eq!(package_name(toml).as_deref(), Some("t-echo"));
        assert_eq!(package_name("[lib]\nname = \"x\"\n"), None);
    }

    #[test]
    fn m21_cargo_build_is_locked_wasm_profile_for_every_crate() {
        let crates = [
            TestCrate {
                package: "t-a".into(),
                dir: PathBuf::from("tests/modules/t-a"),
                manifests: Vec::new(),
            },
            TestCrate {
                package: "t-b".into(),
                dir: PathBuf::from("tests/modules/t-b"),
                manifests: Vec::new(),
            },
        ];
        let args = cargo_args(&crates, Path::new("/t"));
        let args: Vec<&str> = args.iter().filter_map(|a| a.to_str()).collect();
        assert_eq!(
            args,
            [
                "build",
                "-p",
                "t-a",
                "-p",
                "t-b",
                "--target",
                "wasm32-unknown-unknown",
                "--profile",
                "wasm",
                "--locked",
                "--target-dir",
                "/t"
            ]
        );
        assert_eq!(crates[1].core_module_file(), "t_b.wasm");
    }

    #[test]
    fn m11_fill_sha256_replaces_the_one_placeholder_line() {
        let line = format!("sha256 = \"{PLACEHOLDER_SHA256}\"");
        let src = format!("[renderer]\nwasm = \"renderer.wasm\"\n{line}\n\n[capabilities]\n");
        assert_eq!(
            fill_sha256(&src, "abcd").unwrap(),
            "[renderer]\nwasm = \"renderer.wasm\"\nsha256 = \"abcd\"\n\n[capabilities]\n"
        );
        assert_eq!(fill_sha256(&line, "ab").unwrap(), "sha256 = \"ab\"");
        assert!(fill_sha256("[module]\n", "ab").is_err());
        assert!(fill_sha256(&format!("{line}\n{line}\n"), "ab").is_err());
        // A real hash in a source manifest goes stale: refused.
        assert!(fill_sha256("sha256 = \"abcd\"\n", "ab").is_err());
    }

    #[test]
    fn component_exports_lists_top_level_exports() {
        // `(component (core module $m) (core instance (instantiate $m))
        // (component $c) (instance $j (instantiate $c)) (export "j" (instance $j)))`
        let bytes = b"\0asm\x0d\0\x01\0\x01\x08\0asm\x01\0\0\0\
            \x02\x04\x01\x00\x00\x00\x04\x08\0asm\x0d\0\x01\0\x05\x04\x01\x00\x00\x00\
            \x0b\x07\x01\x00\x01j\x05\x00\x00";
        assert_eq!(component_exports(bytes), Ok(vec!["j".to_owned()]));
        assert_eq!(component_exports(b"\0asm\x0d\0\x01\0"), Ok(Vec::new()));
        assert!(component_exports(b"nope").is_err());
    }

    #[test]
    fn component_imports_lists_only_top_level_imports() {
        // `(component (import "r" (type (sub resource))))`
        let top = b"\0asm\x0d\0\x01\0\x0a\x06\x01\x00\x01r\x03\x01";
        assert_eq!(component_imports(top), Ok(vec!["r".to_owned()]));
        // `(component (core module (import "env" "f" (func))))`
        let nested = b"\0asm\x0d\0\x01\0\x01\x19\0asm\x01\0\0\0\
            \x01\x04\x01\x60\x00\x00\x02\x09\x01\x03env\x01f\x00\x00";
        assert_eq!(component_imports(nested), Ok(Vec::new()));
    }

    /// The source manifests parse and pass the pure install-time checks
    /// as packages (01 §2.1, DEC-20 D8); the failures the test modules
    /// exist for come later (imports, limits, aux names, chain depth).
    #[test]
    fn m4_test_manifests_are_valid_packages_with_the_expected_capabilities() {
        use Capability::{Diagnostics, Parent, Site};
        let crates = discover(&root()).unwrap();
        let mut seen = Vec::new();
        for c in &crates {
            assert!(
                root().join(&c.dir).join(SCHEMA_FILE).is_file(),
                "{}",
                c.dir.display()
            );
            for path in &c.manifests {
                let src = fs::read_to_string(root().join(path)).unwrap();
                let m = Manifest::parse(&src).unwrap();
                let diags = validate_manifest(&m, &ValidationContext::new(ModuleSource::Package));
                assert!(diags.is_empty(), "{}: {diags:?}", path.display());
                let r = m.renderer.as_ref().unwrap();
                assert_eq!(r.wasm.as_str(), RENDERER_FILE);
                assert_eq!(r.sha256, PLACEHOLDER_SHA256);
                let parent = m.module.parent.as_ref().map(|p| p.id.to_string());
                seen.push((
                    c.package.clone(),
                    m.module.id.to_string(),
                    parent,
                    m.capabilities.imports.clone(),
                ));
            }
        }
        let mut expected: Vec<(String, String, Option<String>, Vec<Capability>)> = vec![
            ("t-alloc".into(), "t.alloc".into(), None, vec![]),
            ("t-badaux".into(), "t.badaux".into(), None, vec![]),
            (
                "t-badimport".into(),
                "t.badimport".into(),
                None,
                vec![Diagnostics],
            ),
            ("t-big".into(), "t.big".into(), None, vec![]),
            (
                "t-child".into(),
                "t.child".into(),
                Some("t.echo".into()),
                vec![Parent],
            ),
            ("t-contrib".into(), "t.contrib".into(), None, vec![]),
        ];
        for k in 1..=9 {
            let parent = (k > 1).then(|| format!("t.deep-{}", k - 1));
            expected.push(("t-deep".into(), format!("t.deep-{k}"), parent, vec![Parent]));
        }
        expected.extend([
            (
                "t-echo".into(),
                "t.echo".into(),
                None,
                vec![Site, Diagnostics],
            ),
            ("t-loop".into(), "t.loop".into(), None, vec![]),
            (
                "t-rcimport".into(),
                "t.rcimport".into(),
                None,
                vec![Diagnostics],
            ),
        ]);
        assert_eq!(seen, expected);
    }

    #[test]
    fn m9_t_loop_sets_a_short_deadline() {
        let src = fs::read_to_string(root().join("tests/modules/t-loop/module.toml")).unwrap();
        assert_eq!(Manifest::parse(&src).unwrap().limits.deadline_ms(), 500);
    }
}
