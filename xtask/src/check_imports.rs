//! `cargo xtask check-imports [path]` (01 §1.2, phase 06 task 3):
//! render-core.wasm imports nothing (no WASI, no host functions), so the
//! component itself and every core module nested in it must have no import
//! (.claude/rules/module-host-wasm.md).
//!
//! Nested components are another matter: wit-component wraps each exported
//! interface in a small component whose imports (`import-type-*`,
//! `import-func-*`) only give the exports their WIT types, and the outer
//! component satisfies them when it instantiates the wrapper. Their imports
//! can only be met from inside, so they don't count.
//!
//! A top-level export of a core module or a component (rather than of an
//! instance) counts too: a host could instantiate it with imports of its own
//! choosing (security review finding 8). wit-component exports instances.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use wasmparser::{ComponentExternalKind, Encoding, Parser, Payload};

/// Every import in `bytes`, which must be a component: those of the
/// top-level component, as `component: <name>`, and those of every core
/// module at any depth, as `core: <module>::<name>`.
pub fn list_imports(bytes: &[u8]) -> Result<Vec<String>, String> {
    let invalid = |e: wasmparser::BinaryReaderError| format!("not a valid wasm binary: {e}");
    // How many modules or components enclose the payload; 1 is the top level.
    let mut depth = 0usize;
    let mut seen_header = false;
    let mut imports = Vec::new();
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(invalid)? {
            Payload::Version { encoding, .. } => {
                if !seen_header && encoding != Encoding::Component {
                    return Err("not a component (a core module?)".to_owned());
                }
                seen_header = true;
                depth += 1;
            }
            Payload::End(_) => depth = depth.saturating_sub(1),
            Payload::ComponentImportSection(reader) if depth == 1 => {
                for import in reader {
                    let import = import.map_err(invalid)?;
                    imports.push(format!("component: {}", import.name.name));
                }
            }
            Payload::ComponentExportSection(reader) if depth == 1 => {
                for export in reader {
                    let export = export.map_err(invalid)?;
                    let what = match export.kind {
                        ComponentExternalKind::Module => "core module",
                        ComponentExternalKind::Component => "component",
                        _ => continue,
                    };
                    imports.push(format!(
                        "exported {what} (instantiable with any imports): {}",
                        export.name.name
                    ));
                }
            }
            Payload::ImportSection(reader) => {
                for import in reader.into_imports() {
                    let import = import.map_err(invalid)?;
                    imports.push(format!("core: {}::{}", import.module, import.name));
                }
            }
            _ => {}
        }
    }
    if !seen_header {
        return Err("not a component (no wasm header)".to_owned());
    }
    Ok(imports)
}

/// Reads the component at `path`, prints `imports: <n>` and the imports,
/// and fails unless there are none. `shown` names the file in messages.
pub fn run(path: &Path, shown: &str) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let imports = list_imports(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    let mut out = io::stdout();
    // A failed write to stdout is not a reason to change the verdict.
    let _ = writeln!(out, "imports: {} ({shown})", imports.len());
    for import in &imports {
        let _ = writeln!(out, "  {import}");
    }
    if imports.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{shown} has {} import(s); render-core.wasm must import nothing (01 §1.2)",
            imports.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(component)`
    const EMPTY_COMPONENT: &[u8] = b"\0asm\x0d\0\x01\0";

    /// `(component (import "r" (type (sub resource))))`
    const COMPONENT_IMPORT: &[u8] = b"\0asm\x0d\0\x01\0\x0a\x06\x01\x00\x01r\x03\x01";

    /// `(component (core module (import "env" "f" (func))))`
    const NESTED_CORE_IMPORT: &[u8] = b"\0asm\x0d\0\x01\0\x01\x19\0asm\x01\0\0\0\
        \x01\x04\x01\x60\x00\x00\x02\x09\x01\x03env\x01f\x00\x00";

    /// `(component (core module) (component (import "r" (type (sub resource)))))`
    const NESTED_COMPONENT_IMPORT: &[u8] = b"\0asm\x0d\0\x01\0\x01\x08\0asm\x01\0\0\0\
        \x04\x10\0asm\x0d\0\x01\0\x0a\x06\x01\x00\x01r\x03\x01";

    /// `(module (import "env" "f" (func)))`
    const CORE_MODULE: &[u8] =
        b"\0asm\x01\0\0\0\x01\x04\x01\x60\x00\x00\x02\x09\x01\x03env\x01f\x00\x00";

    #[test]
    fn empty_component_has_no_imports() {
        assert_eq!(list_imports(EMPTY_COMPONENT), Ok(Vec::new()));
    }

    #[test]
    fn counts_component_imports() {
        assert_eq!(
            list_imports(COMPONENT_IMPORT),
            Ok(vec!["component: r".to_owned()])
        );
    }

    #[test]
    fn counts_imports_of_nested_core_modules() {
        assert_eq!(
            list_imports(NESTED_CORE_IMPORT),
            Ok(vec!["core: env::f".to_owned()])
        );
    }

    #[test]
    fn ignores_imports_of_nested_components() {
        // A nested component's imports can only be met by the outer one.
        assert_eq!(list_imports(NESTED_COMPONENT_IMPORT), Ok(Vec::new()));
    }

    #[test]
    fn counts_top_level_imports_after_a_nested_component() {
        // `(component (component) (import "r" (type (sub resource))))`
        let bytes = b"\0asm\x0d\0\x01\0\x04\x08\0asm\x0d\0\x01\0\
            \x0a\x06\x01\x00\x01r\x03\x01";
        assert_eq!(list_imports(bytes), Ok(vec!["component: r".to_owned()]));
    }

    /// `(component (core module $m) (export "m" (core module $m)))`
    const EXPORTS_A_MODULE: &[u8] =
        b"\0asm\x0d\0\x01\0\x01\x08\0asm\x01\0\0\0\x0b\x08\x01\x00\x01m\x00\x11\x00\x00";

    /// `(component (component $c) (export "c" (component $c)))`
    const EXPORTS_A_COMPONENT: &[u8] =
        b"\0asm\x0d\0\x01\0\x04\x08\0asm\x0d\0\x01\0\x0b\x07\x01\x00\x01c\x04\x00\x00";

    /// `(component (core module $m) (core instance (instantiate $m))
    /// (component $c) (instance $j (instantiate $c)) (export "j" (instance $j)))`
    const EXPORTS_AN_INSTANCE: &[u8] = b"\0asm\x0d\0\x01\0\x01\x08\0asm\x01\0\0\0\
        \x02\x04\x01\x00\x00\x00\x04\x08\0asm\x0d\0\x01\0\x05\x04\x01\x00\x00\x00\
        \x0b\x07\x01\x00\x01j\x05\x00\x00";

    /// Security review finding 8 (01 §1.2): an exported module or component
    /// could be instantiated with any imports, so it counts; an exported
    /// instance doesn't.
    #[test]
    fn counts_exports_of_uninstantiated_modules_and_components() {
        assert_eq!(
            list_imports(EXPORTS_A_MODULE),
            Ok(vec![
                "exported core module (instantiable with any imports): m".to_owned()
            ])
        );
        assert_eq!(
            list_imports(EXPORTS_A_COMPONENT),
            Ok(vec![
                "exported component (instantiable with any imports): c".to_owned()
            ])
        );
        assert_eq!(list_imports(EXPORTS_AN_INSTANCE), Ok(Vec::new()));
    }

    #[test]
    fn refuses_a_core_module() {
        let err = list_imports(CORE_MODULE).unwrap_err();
        assert!(err.contains("not a component"), "{err}");
    }

    #[test]
    fn refuses_garbage_and_empty_input() {
        assert!(list_imports(b"").is_err());
        assert!(list_imports(b"not wasm").is_err());
        assert!(list_imports(&EMPTY_COMPONENT[..6]).is_err());
    }

    #[test]
    fn componentized_module_without_imports_passes() {
        // The same encoder path build-wasm uses, on an empty core module.
        let component = crate::build_wasm::componentize(b"\0asm\x01\0\0\0").unwrap();
        assert_eq!(list_imports(&component), Ok(Vec::new()));
    }
}
