//! `cargo xtask build-wasm [--verify-reproducible]` (01 §1.2, phase 06
//! task 3): builds `render-core-wasm` for `wasm32-unknown-unknown` with the
//! `wasm` profile, turns the core module into a component in-process with
//! `wit-component`, and writes `target/render-core.wasm`.
//!
//! Reproducibility and privacy: every absolute path rustc could embed (the
//! workspace, the target directory, the cargo home, the Rust sysroot) is
//! remapped to a fixed prefix, so the bytes don't depend on where this
//! machine keeps things. After each build the component is scanned for the
//! workspace root and the home directory, and the build fails if either is
//! there. Messages never print those paths.
//!
//! Windows (the determinism CI job builds there too, 01 §3.6 item 4b):
//! `canonicalize` returns verbatim paths (`\\?\D:\a\x`), so each path is
//! also remapped in its plain form (`D:\a\x`); rustc compares remap
//! prefixes component by component, so `\` and `/` and the drive letter's
//! case already match there. The scan can't rely on that: for a path with a
//! drive letter or a UNC prefix it treats `\` and `/` as equal and ignores
//! ASCII case, so `d:/a/x` in the component is found too.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use wit_component::ComponentEncoder;

/// The component's file name in the target directory.
pub const COMPONENT_FILE: &str = "render-core.wasm";
const PACKAGE: &str = "render-core-wasm";
/// The target every component is built for.
pub const TARGET: &str = "wasm32-unknown-unknown";
/// The cargo profile for components (root `Cargo.toml`, `[profile.wasm]`).
pub const PROFILE: &str = "wasm";
const CORE_MODULE_FILE: &str = "render_core_wasm.wasm";
/// Where `--verify-reproducible` builds, under the target directory.
const REPRO_DIR: &str = "wasm-repro";

/// What a build needs to know about this machine. Paths are absolute.
#[derive(Debug, Clone)]
pub struct Machine {
    /// The workspace root.
    pub root: PathBuf,
    /// The cargo to run.
    pub cargo: OsString,
    /// `$CARGO_HOME`, else `~/.cargo`.
    pub cargo_home: Option<PathBuf>,
    /// The home directory, from `HOME` and `USERPROFILE` (on Windows both
    /// may be set, in different forms), without repeats.
    pub homes: Vec<PathBuf>,
    /// The Rust sysroot, from `rustc --print sysroot`.
    pub sysroot: Option<PathBuf>,
}

impl Machine {
    /// The target directory: `CARGO_TARGET_DIR` when set, else
    /// `<root>/target` (phase 14 decision N).
    pub fn target_dir(&self) -> PathBuf {
        target_dir_from(&self.root, std::env::var_os("CARGO_TARGET_DIR"))
    }
}

/// The target directory for `root` and the value of `CARGO_TARGET_DIR`. A
/// relative value is read from the workspace root, as `crates/camilla/
/// build.rs` reads it, so both find `render-core.wasm` in the same place
/// (phase 14 decision N). An empty value counts as unset.
pub fn target_dir_from(root: &Path, var: Option<OsString>) -> PathBuf {
    match var {
        Some(t) if !t.is_empty() => root.join(t),
        _ => root.join("target"),
    }
}

/// The cargo arguments for one build into `target_dir` (M21: `--locked`).
pub fn cargo_args(target_dir: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "build",
        "-p",
        PACKAGE,
        "--target",
        TARGET,
        "--profile",
        PROFILE,
        "--locked",
        "--target-dir",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    args.push(target_dir.as_os_str().to_owned());
    args
}

/// Where cargo leaves the core module.
pub fn core_module_path(target_dir: &Path) -> PathBuf {
    target_dir.join(TARGET).join(PROFILE).join(CORE_MODULE_FILE)
}

/// The path remappings for a build into `target_dir`, ordered so that the
/// longest (most specific) prefix comes last: rustc applies the last
/// matching `--remap-path-prefix`. A path that has a different canonical
/// form is remapped in both forms.
pub fn remaps(machine: &Machine, target_dir: &Path) -> Vec<(PathBuf, &'static str)> {
    let mut out: Vec<(PathBuf, &'static str)> = Vec::new();
    let candidates = [
        (Some(machine.root.as_path()), "/camilla"),
        (Some(target_dir), "/target"),
        (machine.cargo_home.as_deref(), "/cargo"),
        (machine.sysroot.as_deref(), "/rust"),
    ];
    for (path, to) in candidates {
        let Some(path) = path else { continue };
        for form in path_forms(path) {
            if !out.iter().any(|(from, _)| *from == form) {
                out.push((form, to));
            }
        }
    }
    // Stable sort: equal lengths keep the order above.
    out.sort_by_key(|(from, _)| from.as_os_str().len());
    out
}

/// `path` as given and, if different, canonicalized, both also without a
/// Windows verbatim prefix. No form repeats.
fn path_forms(path: &Path) -> Vec<PathBuf> {
    let mut forms = vec![path.to_path_buf()];
    if let Ok(canonical) = path.canonicalize() {
        forms.push(canonical);
    }
    let plain: Vec<PathBuf> = forms.iter().filter_map(|p| strip_verbatim(p)).collect();
    forms.extend(plain);
    let mut unique: Vec<PathBuf> = Vec::with_capacity(forms.len());
    for form in forms {
        if !unique.contains(&form) {
            unique.push(form);
        }
    }
    unique
}

/// A Windows verbatim path in its plain form: `\\?\D:\a` is `D:\a`, and
/// `\\?\UNC\server\share` is `\\server\share`. `None` for any other path.
/// Plain string handling, so it behaves the same on every host.
pub fn strip_verbatim(path: &Path) -> Option<PathBuf> {
    let s = path.to_str()?;
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return Some(PathBuf::from(format!(r"\\{rest}")));
    }
    let rest = s.strip_prefix(r"\\?\")?;
    has_drive(rest.as_bytes()).then(|| PathBuf::from(rest))
}

/// Whether `s` starts with a drive letter and a colon (`D:`).
fn has_drive(s: &[u8]) -> bool {
    matches!(s, [letter, b':', ..] if letter.is_ascii_alphabetic())
}

/// Whether `s` is a Windows path: a drive letter, or a `\\` (UNC or
/// verbatim) prefix.
fn is_windows_path(s: &[u8]) -> bool {
    has_drive(s) || s.starts_with(br"\\")
}

/// Whether `path` names a filesystem root (`/`, `C:\`, `C:`) or nothing:
/// such a needle would match any path at all.
fn is_root(path: &[u8]) -> bool {
    let trimmed = match path.iter().rposition(|&b| b != b'/' && b != b'\\') {
        Some(last) => &path[..=last],
        None => return true,
    };
    matches!(trimmed, [letter, b':'] if letter.is_ascii_alphabetic())
}

/// One byte for comparing Windows paths: `\` is `/`, ASCII case ignored.
fn windows_fold(b: u8) -> u8 {
    if b == b'\\' {
        b'/'
    } else {
        b.to_ascii_lowercase()
    }
}

/// `CARGO_ENCODED_RUSTFLAGS` for `remaps`: one `--remap-path-prefix` per
/// entry, separated by 0x1f.
pub fn encoded_rustflags(remaps: &[(PathBuf, &'static str)]) -> Result<String, String> {
    let mut flags = Vec::with_capacity(remaps.len());
    for (from, to) in remaps {
        let from = from
            .to_str()
            .filter(|s| !s.contains('\x1f'))
            .ok_or("a path to remap is not plain UTF-8; cargo can't pass it to rustc")?;
        flags.push(format!("--remap-path-prefix={from}={to}"));
    }
    Ok(flags.join("\x1f"))
}

/// Turns a core module into a component with the WIT metadata wit-bindgen
/// embedded in it, validating the result.
pub fn componentize(core: &[u8]) -> Result<Vec<u8>, String> {
    ComponentEncoder::default()
        .module(core)
        .map_err(|e| format!("wit-component cannot read the core module: {e:#}"))?
        .validate(true)
        .encode()
        .map_err(|e| format!("wit-component cannot make the component: {e:#}"))
}

/// The sha256 of `bytes` in lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Whether `haystack` contains any of `paths` (in any of their forms) as
/// bytes. A Windows path (drive letter or `\\` prefix) matches with `\` and
/// `/` equal and ASCII case ignored; any other path matches exactly. The
/// filesystem root and empty paths are skipped: they would match any path
/// at all.
pub fn contains_local_path(haystack: &[u8], paths: &[&Path]) -> bool {
    paths.iter().flat_map(|p| path_forms(p)).any(|p| {
        let needle = p.as_os_str().as_encoded_bytes();
        if is_root(needle) {
            false
        } else if is_windows_path(needle) {
            contains_folded(haystack, needle)
        } else {
            contains_bytes(haystack, needle)
        }
    })
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn contains_folded(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack.windows(needle.len()).any(|w| {
            w.iter()
                .zip(needle)
                .all(|(&a, &b)| windows_fold(a) == windows_fold(b))
        })
}

/// One build into `target_dir`: cargo, then the component, then the path
/// scan. Returns the component bytes.
fn build_once(machine: &Machine, target_dir: &Path) -> Result<Vec<u8>, String> {
    let rustflags = encoded_rustflags(&remaps(machine, target_dir))?;
    let mut err = io::stderr();
    let _ = writeln!(
        err,
        "xtask: [build-wasm] cargo build -p {PACKAGE} --target {TARGET} --profile {PROFILE} --locked"
    );
    let status = Command::new(&machine.cargo)
        .args(cargo_args(target_dir))
        .current_dir(&machine.root)
        // Exactly these flags: CARGO_ENCODED_RUSTFLAGS wins over RUSTFLAGS
        // and build.rustflags, so the environment can't change the bytes.
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags)
        .env_remove("RUSTFLAGS")
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build failed ({status})"));
    }
    let core_path = core_module_path(target_dir);
    let core = fs::read(&core_path)
        .map_err(|e| format!("cannot read the core module {CORE_MODULE_FILE}: {e}"))?;
    let component = componentize(&core)?;
    let mut local: Vec<&Path> = vec![machine.root.as_path()];
    local.extend(machine.homes.iter().map(PathBuf::as_path));
    if contains_local_path(&component, &local) {
        return Err(
            "the component contains an absolute path from this machine; check the \
             --remap-path-prefix list in xtask/src/build_wasm.rs"
                .to_owned(),
        );
    }
    Ok(component)
}

/// Removes `dir` and everything in it, if it exists.
pub fn remove_dir(dir: &Path) -> Result<(), String> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot remove a build directory: {e}")),
    }
}

/// `cargo xtask build-wasm`. With `verify_reproducible`, builds twice into
/// fresh target directories and fails unless the components are identical
/// (phase 06 task 4); the first one is then written as the artifact.
pub fn run(machine: &Machine, verify_reproducible: bool) -> Result<(), String> {
    let target_dir = machine.target_dir();
    let mut out = io::stdout();
    let component = if verify_reproducible {
        let repro = target_dir.join(REPRO_DIR);
        remove_dir(&repro)?;
        let a = build_once(machine, &repro.join("a"))?;
        let b = build_once(machine, &repro.join("b"))?;
        let (hash_a, hash_b) = (sha256_hex(&a), sha256_hex(&b));
        let _ = writeln!(out, "build a: sha256 {hash_a} ({} bytes)", a.len());
        let _ = writeln!(out, "build b: sha256 {hash_b} ({} bytes)", b.len());
        if a != b {
            return Err(format!(
                "not reproducible: the two builds differ (kept in target/{REPRO_DIR}/a and b)"
            ));
        }
        let _ = writeln!(out, "reproducible: the two builds are identical");
        remove_dir(&repro)?;
        a
    } else {
        build_once(machine, &target_dir)?
    };
    fs::write(target_dir.join(COMPONENT_FILE), &component)
        .map_err(|e| format!("cannot write target/{COMPONENT_FILE}: {e}"))?;
    let _ = writeln!(
        out,
        "target/{COMPONENT_FILE}: {} bytes, sha256 {}",
        component.len(),
        sha256_hex(&component)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The non-comment lines of the TOML table `[header]`, up to the next table.
    fn table_lines<'a>(toml: &'a str, header: &str) -> Vec<&'a str> {
        let mut lines = toml.lines().map(str::trim);
        let mut out = Vec::new();
        if lines.any(|l| l == header) {
            for line in lines.take_while(|l| !l.starts_with('[')) {
                if !line.is_empty() && !line.starts_with('#') {
                    out.push(line);
                }
            }
        }
        out
    }

    /// render-core-wasm, module-host and module-sdk copy the workspace lint
    /// table because Cargo can't override one workspace lint; only
    /// `unsafe_code` may differ, and only to `deny` (.claude/rules/rust.md).
    #[test]
    fn rust_md_render_core_wasm_lints_match_the_workspace() {
        for krate in [
            "crates/render-core-wasm",
            "crates/module-host",
            "crates/module-sdk",
        ] {
            lints_match_the_workspace(krate);
        }
    }

    /// `dir` is the crate's folder, relative to the workspace root.
    pub(crate) fn lints_match_the_workspace(dir: &str) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let workspace = fs::read_to_string(root.join("Cargo.toml")).unwrap();
        let crate_toml = fs::read_to_string(root.join(dir).join("Cargo.toml")).unwrap();
        for (ws, own) in [
            ("[workspace.lints.rust]", "[lints.rust]"),
            ("[workspace.lints.clippy]", "[lints.clippy]"),
        ] {
            let expected: Vec<String> = table_lines(&workspace, ws)
                .into_iter()
                .map(|l| {
                    if l.starts_with("unsafe_code") {
                        "unsafe_code = \"deny\"".to_owned()
                    } else {
                        l.to_owned()
                    }
                })
                .collect();
            assert!(!expected.is_empty(), "{ws} is missing");
            assert_eq!(
                table_lines(&crate_toml, own),
                expected,
                "{dir}: {own} drifted from {ws}"
            );
        }
    }

    /// `unsafe_code = "deny"` would let a later `#[allow(unsafe_code)]`
    /// compile anywhere in the crate: there must be exactly one, on the
    /// wasm32-only module that holds wit-bindgen's `export!` (security
    /// review finding 9, .claude/rules/rust.md).
    #[test]
    fn rust_md_render_core_wasm_allows_unsafe_only_on_the_export_glue() {
        let found = unsafe_allows("crates/render-core-wasm");
        assert_eq!(found.len(), 1, "expected exactly one allow(unsafe_code)");
        let (path, i, lines) = &found[0];
        assert!(path.ends_with("src/lib.rs"), "{}", path.display());
        let at = |k: usize| lines.get(k).map(String::as_str).unwrap_or_default();
        assert_eq!(at(i - 1), "#[cfg(target_arch = \"wasm32\")]");
        assert_eq!(at(*i), "#[allow(unsafe_code)]");
        assert_eq!(at(i + 1), "mod component_exports {");
        let body: Vec<&str> = lines[i + 2..]
            .iter()
            .map(String::as_str)
            .take_while(|l| *l != "}")
            .filter(|l| !l.is_empty())
            .collect();
        assert_eq!(
            body,
            [
                "use super::Component;",
                "crate::export!(Component with_types_in crate);"
            ]
        );
    }

    /// Every `allow(unsafe_code)` in the `.rs` files anywhere in the crate
    /// folder `dir` (relative to the workspace root; `src`, `tests`,
    /// examples and build scripts alike, `target` skipped): (file, line
    /// index, trimmed lines), in file and line order.
    ///
    /// It also fails if a file overrides the lint in any other form than
    /// those exact lines: `expect`, `warn`, `cfg_attr`, a list with other
    /// lints, or other spacing (phase 07 security review, low 7). Each
    /// caller then pins where the exact lines sit.
    pub(crate) fn unsafe_allows(dir: &str) -> Vec<(PathBuf, usize, Vec<String>)> {
        let mut files = Vec::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(dir);
        // Only the crate's own build folder is skipped; a source folder
        // named `target` deeper down is scanned.
        let own_target = root.join("target");
        let mut dirs = vec![root];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if path != own_target {
                        dirs.push(path);
                    }
                } else if path.extension().is_some_and(|e| e == "rs") {
                    files.push(path);
                }
            }
        }
        files.sort();
        let mut found = Vec::new();
        for path in files {
            let text = fs::read_to_string(&path).unwrap();
            let lines: Vec<String> = text.lines().map(|l| l.trim().to_owned()).collect();
            let before = found.len();
            for (i, line) in lines.iter().enumerate() {
                if line.contains("allow(unsafe_code)") {
                    found.push((path.clone(), i, lines.clone()));
                }
            }
            assert_eq!(
                unsafe_overrides(&text),
                found.len() - before,
                "{}: unsafe_code is overridden other than by an exact \
                 `#[allow(unsafe_code)]` line",
                path.display()
            );
        }
        found
    }

    /// How many `allow(..)`, `expect(..)` or `warn(..)` lists in `text`
    /// name `unsafe_code`, whitespace ignored, so line breaks, other lints
    /// in the list and `cfg_attr` wrappers are all counted.
    pub(crate) fn unsafe_overrides(text: &str) -> usize {
        let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let mut n = 0;
        for level in ["allow(", "expect(", "warn("] {
            for (at, _) in flat.match_indices(level) {
                let args = &flat[at + level.len()..];
                let mut depth = 1usize;
                let end = args
                    .char_indices()
                    .find(|&(_, c)| {
                        match c {
                            '(' => depth += 1,
                            ')' => depth -= 1,
                            _ => {}
                        }
                        depth == 0
                    })
                    .map_or(args.len(), |(k, _)| k);
                if args[..end].split(',').any(|l| l == "unsafe_code") {
                    n += 1;
                }
            }
        }
        n
    }

    /// Low 7: the forms the exact-line scan alone would miss.
    #[test]
    fn rust_md_unsafe_overrides_counts_every_form() {
        for (text, n) in [
            ("#[allow(unsafe_code)]", 1),
            ("#![allow(unsafe_code)]", 1),
            ("#[expect(unsafe_code)]", 1),
            ("#[warn(unsafe_code)]", 1),
            ("#[allow(dead_code, unsafe_code)]", 1),
            ("#[allow(\n    unsafe_code,\n)]", 1),
            ("#[allow( unsafe_code )]", 1),
            ("#[cfg_attr(test, allow(unsafe_code))]", 1),
            ("#[deny(unsafe_code)]", 0),
            ("#[allow(unsafe_op_in_unsafe_fn)]", 0),
            ("/// `unsafe_code = \"deny\"`; it allows `unsafe_code`", 0),
        ] {
            assert_eq!(unsafe_overrides(text), n, "{text}");
        }
    }

    /// 04 M9, M14 (security review, low 6): module-host's test-only hatches
    /// (another `Config`, lower caps, a link without the import check) sit
    /// behind its `test-support` feature, which only its own tests turn on,
    /// through a dev-dependency on itself. No other manifest names it.
    #[test]
    fn m9_test_support_only_in_module_host_tests() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let manifests = cargo_manifests(&root);
        let host = root.join("crates/module-host/Cargo.toml");
        for path in &manifests {
            let text = fs::read_to_string(path).unwrap();
            if path != &host {
                assert!(!text.contains("test-support"), "{}", path.display());
                continue;
            }
            let mut table = "";
            let mut uses = Vec::new();
            for line in text.lines().map(str::trim) {
                if line.starts_with('[') {
                    table = line;
                } else if !line.starts_with('#') && line.contains("test-support") {
                    uses.push((table, line));
                }
            }
            assert_eq!(
                uses,
                [
                    ("[features]", "test-support = []"),
                    (
                        "[dev-dependencies]",
                        "module-host = { path = \".\", features = [\"test-support\"] }"
                    ),
                ]
            );
        }
    }

    /// Every `Cargo.toml` in the repository, outside hidden folders,
    /// `target` and `node_modules`.
    fn cargo_manifests(root: &Path) -> Vec<PathBuf> {
        let mut manifests = Vec::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if path.is_dir() {
                    if !(name.starts_with('.') || name == "target" || name == "node_modules") {
                        dirs.push(path);
                    }
                } else if name == "Cargo.toml" {
                    manifests.push(path);
                }
            }
        }
        assert!(manifests.len() > 10, "{manifests:?}");
        manifests
    }

    /// 04 T4.6 (phase 08 security review): render-core's `selfcheck`
    /// feature is turned on only by the fuzz crate, which the workspace
    /// excludes, so it never reaches render-core.wasm. Comments may name it.
    #[test]
    fn t4_6_selfcheck_only_in_the_fuzz_crate() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for path in cargo_manifests(&root) {
            let text = fs::read_to_string(&path).unwrap();
            let mut table = "";
            let mut uses = Vec::new();
            for line in text.lines().map(str::trim) {
                if line.starts_with('[') {
                    table = line;
                } else if !line.starts_with('#') && line.contains("selfcheck") {
                    uses.push((table, line));
                }
            }
            let rel = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let want: &[(&str, &str)] = match rel.as_str() {
                "crates/render-core/Cargo.toml" => &[("[features]", "selfcheck = []")],
                "fuzz/Cargo.toml" => &[(
                    "[dependencies]",
                    "render-core = { path = \"../crates/render-core\", features = [\"selfcheck\"] }",
                )],
                _ => &[],
            };
            assert_eq!(uses, want, "{rel}");
        }
        // The fuzz crate is its own workspace: its features never unify
        // with the workspace's, which doesn't list it.
        let fuzz = fs::read_to_string(root.join("fuzz/Cargo.toml")).unwrap();
        assert!(fuzz.lines().any(|l| l.trim() == "[workspace]"));
        let workspace = fs::read_to_string(root.join("Cargo.toml")).unwrap();
        let members = workspace
            .lines()
            .find(|l| l.starts_with("members"))
            .unwrap();
        assert!(
            !members.contains("fuzz") && !members.contains("\"*\""),
            "{members}"
        );
    }

    /// module-host's one `unsafe` is `Component::deserialize` of the
    /// editor's own `.cwasm` cache (01 §2.2, DEC-16, S15; 04 T4.9).
    #[test]
    fn rust_md_module_host_allows_unsafe_only_on_cache_deserialize() {
        let found = unsafe_allows("crates/module-host");
        assert_eq!(found.len(), 1, "expected exactly one allow(unsafe_code)");
        let (path, i, lines) = &found[0];
        assert!(path.ends_with("src/cache.rs"), "{}", path.display());
        let at = |k: usize| lines.get(k).map(String::as_str).unwrap_or_default();
        assert_eq!(at(*i), "#[allow(unsafe_code)]");
        assert!(
            at(i + 1).starts_with("pub(crate) fn deserialize_own_cache("),
            "{}",
            at(i + 1)
        );
        let body: Vec<&str> = lines[i + 2..]
            .iter()
            .map(String::as_str)
            .take_while(|l| *l != "}")
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .collect();
        assert_eq!(body, ["unsafe { Component::deserialize(engine, bytes) }"]);
    }

    /// The code lines of the block that opens on line `open`, up to its
    /// first line that is exactly `}`; blank lines and comments skipped.
    pub(crate) fn block_body(lines: &[String], open: usize) -> Vec<&str> {
        lines[open + 1..]
            .iter()
            .map(String::as_str)
            .take_while(|l| *l != "}")
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .collect()
    }

    /// module-sdk allows `unsafe_code` in two generated places only
    /// (01 §2.8, .claude/rules/rust.md): its own `bindings` module, which
    /// holds wit-bindgen's output, and the module `export_module!` emits in
    /// a module crate around wit-bindgen's `export!` glue (wasm32 only).
    #[test]
    fn rust_md_module_sdk_allows_unsafe_only_on_generated_code() {
        let found = unsafe_allows("crates/module-sdk");
        assert_eq!(found.len(), 2, "expected exactly two allow(unsafe_code)");
        for (path, _, _) in &found {
            assert!(path.ends_with("src/lib.rs"), "{}", path.display());
        }
        let at = |lines: &[String], k: usize| lines.get(k).cloned().unwrap_or_default();

        let (_, i, lines) = &found[0];
        assert_eq!(at(lines, i - 1), "#[doc(hidden)]");
        assert_eq!(at(lines, *i), "#[allow(unsafe_code)]");
        assert_eq!(at(lines, i + 1), "pub mod bindings {");
        assert_eq!(
            block_body(lines, i + 1),
            [
                "wit_bindgen::generate!({",
                "path: \"../../wit\",",
                "world: \"content-module\",",
                "pub_export_macro: true,",
                "additional_derives: [PartialEq],",
                "});"
            ]
        );

        let (_, i, lines) = &found[1];
        assert!(
            lines[..*i]
                .iter()
                .any(|l| l == "macro_rules! export_module {"),
            "the second allow must be in export_module!"
        );
        assert_eq!(at(lines, i - 2), "#[cfg(target_arch = \"wasm32\")]");
        assert_eq!(at(lines, i - 1), "#[doc(hidden)]");
        assert_eq!(at(lines, *i), "#[allow(unsafe_code)]");
        assert_eq!(at(lines, i + 1), "mod __module_sdk_export {");
        assert_eq!(
            block_body(lines, i + 1),
            [
                "use super::__ModuleSdkExport;",
                "$crate::bindings::export!(__ModuleSdkExport with_types_in $crate::bindings);"
            ]
        );
    }

    /// The test modules (phase 07 task 10) copy the same lint table. They
    /// allow nothing themselves, since `export_module!` does it for them,
    /// except `t-rcimport`: it uses wit-bindgen directly to import
    /// `snapshot`, and allows `unsafe_code` only on its wasm32-only
    /// `export!` glue, like render-core-wasm.
    #[test]
    fn rust_md_test_modules_lints_match_and_allow_only_rcimport_glue() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/modules");
        let mut crates: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.join("Cargo.toml").is_file())
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        crates.sort();
        assert!(crates.iter().any(|c| c == "t-rcimport"), "{crates:?}");
        assert!(crates.len() >= 8, "{crates:?}");
        for krate in &crates {
            lints_match_the_workspace(&format!("tests/modules/{krate}"));
            let found = unsafe_allows(&format!("tests/modules/{krate}"));
            if krate != "t-rcimport" {
                assert_eq!(found.len(), 0, "{krate} must not allow unsafe_code");
                continue;
            }
            assert_eq!(found.len(), 1, "{krate}: expected exactly one allow");
            let (path, i, lines) = &found[0];
            assert!(path.ends_with("src/lib.rs"), "{}", path.display());
            let at = |k: usize| lines.get(k).map(String::as_str).unwrap_or_default();
            assert_eq!(at(i - 1), "#[cfg(target_arch = \"wasm32\")]");
            assert_eq!(at(*i), "#[allow(unsafe_code)]");
            assert_eq!(at(i + 1), "mod component_exports {");
            assert_eq!(
                block_body(lines, i + 1),
                [
                    "use super::RcImport;",
                    "crate::export!(RcImport with_types_in crate);"
                ]
            );
        }
    }

    fn machine() -> Machine {
        Machine {
            root: PathBuf::from("/nonexistent/ws"),
            cargo: OsString::from("cargo"),
            cargo_home: Some(PathBuf::from("/nonexistent/home/.cargo")),
            homes: vec![PathBuf::from("/nonexistent/home")],
            sysroot: Some(PathBuf::from("/nonexistent/home/.rustup/toolchains/x")),
        }
    }

    /// The paths of a GitHub Windows runner, under names that don't exist
    /// (so `canonicalize` adds no form on any host). Built as strings:
    /// `Path::join` would add `/` on Unix.
    fn windows_machine() -> Machine {
        Machine {
            root: PathBuf::from(r"D:\nonexistent\camilla"),
            cargo: OsString::from("cargo"),
            cargo_home: Some(PathBuf::from(r"C:\Users\nonexistent\.cargo")),
            homes: vec![PathBuf::from(r"C:\Users\nonexistent")],
            sysroot: Some(PathBuf::from(
                r"C:\Users\nonexistent\.rustup\toolchains\1.100.1-x86_64-pc-windows-msvc",
            )),
        }
    }

    #[test]
    fn m21_cargo_build_is_locked_wasm_profile() {
        let args = cargo_args(Path::new("/t"));
        let args: Vec<&str> = args.iter().filter_map(|a| a.to_str()).collect();
        assert_eq!(
            args,
            [
                "build",
                "-p",
                "render-core-wasm",
                "--target",
                "wasm32-unknown-unknown",
                "--profile",
                "wasm",
                "--locked",
                "--target-dir",
                "/t"
            ]
        );
    }

    #[test]
    fn target_dir_follows_cargo_target_dir_from_the_root() {
        let root = Path::new("/ws");
        assert_eq!(target_dir_from(root, None), Path::new("/ws/target"));
        assert_eq!(
            target_dir_from(root, Some("".into())),
            Path::new("/ws/target")
        );
        assert_eq!(
            target_dir_from(root, Some("out/t".into())),
            Path::new("/ws/out/t")
        );
        assert_eq!(
            target_dir_from(root, Some("/cache/t".into())),
            Path::new("/cache/t")
        );
    }

    #[test]
    fn core_module_is_under_target_and_profile() {
        assert_eq!(
            core_module_path(Path::new("/t")),
            Path::new("/t/wasm32-unknown-unknown/wasm/render_core_wasm.wasm")
        );
    }

    #[test]
    fn remaps_cover_every_local_prefix_longest_last() {
        let m = machine();
        let r = remaps(&m, &m.target_dir());
        assert_eq!(
            r,
            [
                (PathBuf::from("/nonexistent/ws"), "/camilla"),
                (m.target_dir(), "/target"),
                (PathBuf::from("/nonexistent/home/.cargo"), "/cargo"),
                (
                    PathBuf::from("/nonexistent/home/.rustup/toolchains/x"),
                    "/rust"
                ),
            ]
        );
    }

    /// 01 §3.6 item 4b: on Windows the remaps carry the drive letter and
    /// backslashes as given; rustc matches them component by component.
    #[test]
    fn s3_6_4b_windows_remaps_keep_drive_letters_longest_last() {
        let m = windows_machine();
        let target = PathBuf::from(r"D:\nonexistent\camilla\target");
        let flags = encoded_rustflags(&remaps(&m, &target)).unwrap();
        assert_eq!(
            flags.split('\x1f').collect::<Vec<_>>(),
            [
                r"--remap-path-prefix=D:\nonexistent\camilla=/camilla",
                r"--remap-path-prefix=C:\Users\nonexistent\.cargo=/cargo",
                r"--remap-path-prefix=D:\nonexistent\camilla\target=/target",
                r"--remap-path-prefix=C:\Users\nonexistent\.rustup\toolchains\1.100.1-x86_64-pc-windows-msvc=/rust",
            ]
        );
    }

    /// `canonicalize` on Windows gives `\\?\` paths; their plain form is
    /// remapped and scanned too.
    #[test]
    fn s3_6_4b_strip_verbatim() {
        let s = |p: &str| strip_verbatim(Path::new(p)).map(|p| p.to_str().unwrap().to_owned());
        assert_eq!(s(r"\\?\D:\a\camilla").as_deref(), Some(r"D:\a\camilla"));
        assert_eq!(s(r"\\?\c:\x").as_deref(), Some(r"c:\x"));
        assert_eq!(
            s(r"\\?\UNC\server\share\x").as_deref(),
            Some(r"\\server\share\x")
        );
        for other in [
            r"D:\a",
            r"\\server\share",
            r"\\?\Volume{0}\x",
            "/home/x",
            "",
        ] {
            assert_eq!(s(other), None, "{other}");
        }
    }

    #[test]
    fn s3_6_4b_path_forms_add_the_plain_form_once() {
        let forms = path_forms(Path::new(r"\\?\D:\nonexistent\x"));
        assert_eq!(
            forms,
            [
                PathBuf::from(r"\\?\D:\nonexistent\x"),
                PathBuf::from(r"D:\nonexistent\x")
            ]
        );
        assert_eq!(
            path_forms(Path::new("/nonexistent/x")),
            [PathBuf::from("/nonexistent/x")]
        );
    }

    /// The scan finds a Windows path whatever its separators and ASCII
    /// case, and in the plain form of a verbatim path.
    #[test]
    fn s3_6_4b_path_scan_finds_windows_paths_in_any_form() {
        let root = Path::new(r"D:\nonexistent\camilla");
        for bytes in [
            &br"panicked at D:\nonexistent\camilla\crates\x.rs"[..],
            br"panicked at D:/nonexistent/camilla/crates/x.rs",
            br"panicked at d:\NONEXISTENT\Camilla\crates/x.rs",
            br"panicked at D:\nonexistent/camilla",
        ] {
            assert!(
                contains_local_path(bytes, &[root]),
                "{}",
                String::from_utf8_lossy(bytes)
            );
        }
        let home = Path::new(r"C:\Users\nonexistent");
        assert!(contains_local_path(
            br"C:\Users\nonexistent\.cargo\registry\src\x\lib.rs",
            &[home]
        ));
        assert!(contains_local_path(
            br"x D:\nonexistent\camilla\y",
            &[Path::new(r"\\?\D:\nonexistent\camilla")]
        ));
        assert!(contains_local_path(
            br"//server/share/home/x",
            &[Path::new(r"\\server\share\home")]
        ));
    }

    #[test]
    fn s3_6_4b_path_scan_passes_remapped_windows_bytes() {
        let m = windows_machine();
        let mut local: Vec<&Path> = vec![m.root.as_path()];
        local.extend(m.homes.iter().map(PathBuf::as_path));
        let bytes = br"/camilla\crates\x.rs /cargo\registry\src\x\lib.rs /rust\lib\rustlib";
        assert!(!contains_local_path(bytes, &local));
        assert!(!contains_local_path(br"D:\other\camilla", &local));
    }

    /// POSIX paths stay exact: case and separators count.
    #[test]
    fn path_scan_is_exact_for_posix_paths() {
        let home = Path::new("/nonexistent/home");
        assert!(!contains_local_path(b"/NONEXISTENT/home/x", &[home]));
        assert!(!contains_local_path(br"\nonexistent\home\x", &[home]));
    }

    #[test]
    fn s3_6_4b_path_scan_ignores_windows_roots() {
        let bytes = br"C:\ C:/x c: \\";
        for root in [r"C:\", "C:", "c:/", r"\\", "/", ""] {
            assert!(!contains_local_path(bytes, &[Path::new(root)]), "{root}");
        }
    }

    #[test]
    fn remaps_skip_missing_paths() {
        let m = Machine {
            cargo_home: None,
            sysroot: None,
            ..machine()
        };
        let r = remaps(&m, Path::new("/elsewhere/t"));
        let pairs: Vec<(&str, &str)> = r
            .iter()
            .map(|(from, to)| (from.to_str().unwrap(), *to))
            .collect();
        assert_eq!(
            pairs,
            [("/elsewhere/t", "/target"), ("/nonexistent/ws", "/camilla")]
        );
    }

    #[test]
    fn rustflags_are_0x1f_separated_remaps() {
        let flags =
            encoded_rustflags(&[(PathBuf::from("/a"), "/x"), (PathBuf::from("/a/b"), "/y")])
                .unwrap();
        assert_eq!(
            flags,
            "--remap-path-prefix=/a=/x\x1f--remap-path-prefix=/a/b=/y"
        );
        assert_eq!(encoded_rustflags(&[]).unwrap(), "");
    }

    #[test]
    fn rustflags_refuse_a_separator_in_a_path() {
        assert!(encoded_rustflags(&[(PathBuf::from("/a\x1fb"), "/x")]).is_err());
    }

    #[test]
    fn sha256_matches_the_fips_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn path_scan_finds_a_local_path() {
        let bytes = b"\0\x01panicked at /nonexistent/home/src/lib.rs:1\0";
        assert!(contains_local_path(
            bytes,
            &[Path::new("/nonexistent/home")]
        ));
        assert!(contains_local_path(
            bytes,
            &[Path::new("/nonexistent/ws"), Path::new("/nonexistent/home")]
        ));
    }

    #[test]
    fn path_scan_passes_remapped_bytes() {
        let bytes = b"panicked at /camilla/crates/x.rs and /cargo/registry/src";
        assert!(!contains_local_path(
            bytes,
            &[Path::new("/nonexistent/ws"), Path::new("/nonexistent/home")]
        ));
    }

    #[test]
    fn path_scan_ignores_the_root_and_empty_paths() {
        let bytes = b"/camilla/crates/x.rs";
        assert!(!contains_local_path(
            bytes,
            &[Path::new("/"), Path::new("")]
        ));
    }
}
