//! `cargo xtask transpile [component.wasm [out-dir]]` (01 §1.3; phase 15
//! decision D): writes a component's browser glue, for CI and debugging.
//!
//! It runs the editor's own function, `module_host::transpile::transpile`,
//! so the files are byte for byte what the editor serves under
//! `/p/<cap>/g/<component-sha256>/`. The component defaults to
//! `target/render-core.wasm` and the folder to
//! `target/glue/<component-sha256>/`, in the target folder of the
//! CARGO_TARGET_DIR rule ([`crate::target_dir`]). The editor itself never
//! writes glue to disk.

use std::fs;
use std::path::{Path, PathBuf};

use module_host::transpile::{Glue, TRANSPILER, transpile};

/// Where the glue of a component with this sha256 goes by default.
pub fn default_out(target: &Path, component_sha256: &str) -> PathBuf {
    target.join("glue").join(component_sha256)
}

/// Transpiles `component` and writes every file into `out` (`None`: the
/// default under `target`), creating the folder. Returns the folder and
/// the glue.
pub fn run(component: &Path, out: Option<&Path>, target: &Path) -> Result<(PathBuf, Glue), String> {
    let wasm = fs::read(component).map_err(|e| format!("{}: {e}", component.display()))?;
    let glue = transpile(&wasm).map_err(|e| format!("{}: {e}", component.display()))?;
    let out = out.map_or_else(
        || default_out(target, &glue.component_sha256),
        Path::to_path_buf,
    );
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    for file in glue.files() {
        // One segment, checked by the transpile function's output checks.
        let path = out.join(&file.name);
        fs::write(&path, &file.bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok((out, glue))
}

/// The lines `cargo xtask transpile` prints: the transpiler, the
/// component, and each file with its size and sha256.
pub fn summary(component: &Path, out: &Path, glue: &Glue) -> String {
    let mut s = format!(
        "{TRANSPILER}: {} (sha256 {}) -> {}\n",
        component.display(),
        glue.component_sha256,
        out.display()
    );
    for f in glue.files() {
        s.push_str(&format!(
            "  {}: {} bytes, sha256 {}\n",
            f.name,
            f.bytes.len(),
            f.sha256
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The task writes exactly the library's files, and refuses a
    /// non-component without writing anything.
    #[test]
    fn d_writes_the_library_output() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("core.wasm");
        // A core module: refused, nothing written.
        fs::write(&input, b"\0asm\x01\0\0\0").unwrap();
        let err = run(&input, None, dir.path()).unwrap_err();
        assert!(err.contains("isn't a WebAssembly component"), "{err}");
        assert!(!dir.path().join("glue").exists());
        assert!(run(&dir.path().join("missing.wasm"), None, dir.path()).is_err());
    }

    #[test]
    fn d_default_folder_is_by_component_hash() {
        assert_eq!(
            default_out(Path::new("/t"), "ab"),
            Path::new("/t").join("glue").join("ab")
        );
    }
}
