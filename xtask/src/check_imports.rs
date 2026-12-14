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
//!
//! The same run fails if any core module in the component holds a
//! relaxed-SIMD instruction (01 §3.6 item 4, §4.3 "Determinism"; DEC-16,
//! S05). Their results are implementation-defined and browsers can't be
//! made to agree on them, and the preview runs the same bytes through jco,
//! so render-core must not contain any.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use wasmparser::{ComponentExternalKind, Encoding, Operator, Parser, Payload};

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

// `relaxed_simd_name`: the instruction's `visit_*` name if `op` comes from
// the relaxed-SIMD proposal. wasmparser's own operator table decides which
// ones do, so a new relaxed instruction can't slip past a hand-kept list.
macro_rules! relaxed_simd_names {
    (@arm relaxed_simd $visit:ident) => {
        Some(stringify!($visit))
    };
    (@arm $other:ident $visit:ident) => {
        None
    };
    ($( @$proposal:ident $op:ident $({ $($arg:ident: $argty:ty),* })? => $visit:ident ($($ann:tt)*))*) => {
        fn relaxed_simd_name(op: &Operator<'_>) -> Option<&'static str> {
            match op {
                $( Operator::$op { .. } => relaxed_simd_names!(@arm $proposal $visit), )*
                _ => None,
            }
        }
    };
}
wasmparser::for_each_visit_simd_operator!(relaxed_simd_names);

/// The text-format name for a `visit_*` name: `visit_i8x16_relaxed_swizzle`
/// is `i8x16.relaxed_swizzle`.
fn text_name(visit: &str) -> String {
    let name = visit.strip_prefix("visit_").unwrap_or(visit);
    match name.split_once('_') {
        Some((shape, rest)) => format!("{shape}.{rest}"),
        None => name.to_owned(),
    }
}

/// Every relaxed-SIMD instruction in the code of every core module in
/// `bytes` (a component or a core module, at any nesting depth), counted
/// by name (01 §3.6 item 4; DEC-16, S05).
pub fn relaxed_simd(bytes: &[u8]) -> Result<BTreeMap<String, usize>, String> {
    let invalid = |e: wasmparser::BinaryReaderError| format!("not a valid wasm binary: {e}");
    let mut found = BTreeMap::new();
    let mut seen_header = false;
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(invalid)? {
            Payload::Version { .. } => seen_header = true,
            Payload::CodeSectionEntry(body) => {
                let mut ops = body.get_operators_reader().map_err(invalid)?;
                while !ops.eof() {
                    if let Some(visit) = relaxed_simd_name(&ops.read().map_err(invalid)?) {
                        *found.entry(text_name(visit)).or_insert(0) += 1;
                    }
                }
            }
            _ => {}
        }
    }
    if !seen_header {
        return Err("not a wasm binary (no wasm header)".to_owned());
    }
    Ok(found)
}

/// Reads the component at `path` and prints `imports: <n>` with the
/// imports, then `relaxed-simd instructions: <n>` with a count per
/// instruction. Fails unless both are zero. `shown` names the file in
/// messages.
pub fn run(path: &Path, shown: &str) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let imports = list_imports(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    let relaxed = relaxed_simd(&bytes).map_err(|e| format!("{shown}: {e}"))?;
    let relaxed_total: usize = relaxed.values().sum();
    let mut out = io::stdout();
    // A failed write to stdout is not a reason to change the verdict.
    let _ = writeln!(out, "imports: {} ({shown})", imports.len());
    for import in &imports {
        let _ = writeln!(out, "  {import}");
    }
    let _ = writeln!(out, "relaxed-simd instructions: {relaxed_total} ({shown})");
    for (name, n) in &relaxed {
        let _ = writeln!(out, "  {name}: {n}");
    }
    let mut problems = Vec::new();
    if !imports.is_empty() {
        problems.push(format!(
            "{} import(s); render-core.wasm must import nothing (01 §1.2)",
            imports.len()
        ));
    }
    if relaxed_total > 0 {
        problems.push(format!(
            "{relaxed_total} relaxed-SIMD instruction(s); render-core.wasm must hold none, \
             or the browser preview can differ from the server (01 §3.6 item 4, DEC-16)"
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("{shown} has {}", problems.join(", and ")))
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
        assert_eq!(relaxed(&component), []);
    }

    /// `(module (func (param v128) (result v128)
    ///   local.get 0 local.get 0 i8x16.relaxed_swizzle))`;
    /// `i8x16.relaxed_swizzle` is `0xfd 0x100` (LEB128 `80 02`).
    const RELAXED_MODULE: &[u8] = b"\0asm\x01\0\0\0\
        \x01\x06\x01\x60\x01\x7b\x01\x7b\
        \x03\x02\x01\x00\
        \x0a\x0b\x01\x09\x00\x20\x00\x20\x00\xfd\x80\x02\x0b";

    /// The same with `i8x16.swizzle` (`0xfd 0x0e`): plain SIMD, whose
    /// result the spec fixes.
    const PLAIN_SIMD_MODULE: &[u8] = b"\0asm\x01\0\0\0\
        \x01\x06\x01\x60\x01\x7b\x01\x7b\
        \x03\x02\x01\x00\
        \x0a\x0a\x01\x08\x00\x20\x00\x20\x00\xfd\x0e\x0b";

    /// The module shape above with any `0xfd`-prefixed opcode, given as its
    /// LEB128 bytes.
    fn simd_op_module(leb: &[u8]) -> Vec<u8> {
        let mut body = vec![0x00, 0x20, 0x00, 0x20, 0x00, 0xfd];
        body.extend_from_slice(leb);
        body.push(0x0b);
        let mut m = b"\0asm\x01\0\0\0\x01\x06\x01\x60\x01\x7b\x01\x7b\x03\x02\x01\x00".to_vec();
        let body_len = u8::try_from(body.len()).unwrap();
        m.extend_from_slice(&[0x0a, body_len + 2, 0x01, body_len]);
        m.extend_from_slice(&body);
        m
    }

    /// `(component (core module ...))` around `module`.
    fn in_component(module: &[u8]) -> Vec<u8> {
        let mut c = b"\0asm\x0d\0\x01\0\x01".to_vec();
        c.push(u8::try_from(module.len()).unwrap());
        c.extend_from_slice(module);
        c
    }

    fn relaxed(bytes: &[u8]) -> Vec<(String, usize)> {
        relaxed_simd(bytes).unwrap().into_iter().collect()
    }

    /// DEC-16, S05 (01 §3.6 item 4): one relaxed-SIMD instruction is found
    /// and named, in a core module and in one nested in a component.
    #[test]
    fn dec16_finds_a_relaxed_simd_instruction() {
        wasmparser::Validator::new()
            .validate_all(RELAXED_MODULE)
            .unwrap();
        let want = vec![("i8x16.relaxed_swizzle".to_owned(), 1)];
        assert_eq!(relaxed(RELAXED_MODULE), want);
        assert_eq!(relaxed(&in_component(RELAXED_MODULE)), want);
    }

    /// Plain SIMD is deterministic and passes.
    #[test]
    fn dec16_plain_simd_is_not_relaxed() {
        wasmparser::Validator::new()
            .validate_all(PLAIN_SIMD_MODULE)
            .unwrap();
        assert_eq!(relaxed(PLAIN_SIMD_MODULE), []);
        assert_eq!(relaxed(&in_component(PLAIN_SIMD_MODULE)), []);
    }

    /// Every relaxed-SIMD opcode (`0xfd 0x100` to `0x113`) is counted:
    /// wasmparser's operator table decides, not a hand-kept list.
    #[test]
    fn dec16_every_relaxed_opcode_is_counted() {
        assert_eq!(simd_op_module(&[0x80, 0x02]), RELAXED_MODULE);
        assert_eq!(simd_op_module(&[0x0e]), PLAIN_SIMD_MODULE);
        let mut names = Vec::new();
        for opcode in 0x100u32..=0x113 {
            let leb = [
                u8::try_from(opcode & 0x7f).unwrap() | 0x80,
                u8::try_from(opcode >> 7).unwrap(),
            ];
            // Not every one takes two v128s; the scan reads operators
            // without validating the stack, so the shape doesn't matter.
            let found = relaxed(&simd_op_module(&leb));
            assert_eq!(found.len(), 1, "opcode {opcode:#x}: {found:?}");
            assert_eq!(found[0].1, 1, "opcode {opcode:#x}");
            names.push(found[0].0.clone());
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 20, "{names:?}");
        assert!(names.iter().all(|n| n.contains(".relaxed_")), "{names:?}");
    }

    #[test]
    fn dec16_relaxed_scan_refuses_garbage() {
        assert!(relaxed_simd(b"").is_err());
        assert!(relaxed_simd(b"not wasm").is_err());
    }

    #[test]
    fn dec16_text_names() {
        assert_eq!(text_name("visit_f32x4_relaxed_madd"), "f32x4.relaxed_madd");
        assert_eq!(
            text_name("visit_i32x4_relaxed_dot_i8x16_i7x16_add_s"),
            "i32x4.relaxed_dot_i8x16_i7x16_add_s"
        );
    }

    /// `check-imports` fails on a relaxed-SIMD instruction even when there
    /// is no import, and passes plain SIMD.
    #[test]
    fn dec16_run_fails_on_relaxed_simd() {
        let dir = std::env::temp_dir().join(format!("xtask-relaxed-simd-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("relaxed.wasm");
        let good = dir.join("plain.wasm");
        fs::write(&bad, in_component(RELAXED_MODULE)).unwrap();
        fs::write(&good, in_component(PLAIN_SIMD_MODULE)).unwrap();
        let err = run(&bad, "relaxed.wasm").unwrap_err();
        assert!(err.contains("1 relaxed-SIMD instruction"), "{err}");
        assert!(!err.contains("import(s)"), "{err}");
        assert_eq!(run(&good, "plain.wasm"), Ok(()));
        fs::remove_dir_all(&dir).unwrap();
    }
}
