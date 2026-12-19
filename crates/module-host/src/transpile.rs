//! Browser glue for the preview worker (01 §1.3, §3.5; DEC-10, DEC-14 D1;
//! spike S05; phase 15 decisions B and D).
//!
//! [`transpile`] turns a component's bytes into what the worker runs: one
//! JavaScript file of jco glue and the component's core wasm modules, each
//! a separate file. It runs `js-component-bindgen` ([`TRANSPILER`]) as a
//! library, with the options of the jco command line S05 used
//! (`--instantiation sync --no-wasi-shim --no-typescript`), spelled out
//! field by field in [`options`]:
//!
//! - **sync instantiation:** the glue exports `instantiate(getCoreModule,
//!   imports)`, which takes compiled `WebAssembly.Module`s and the import
//!   object from the worker, so it fetches and imports nothing itself;
//! - **no WASI shim:** no import is mapped to a JavaScript package, and a
//!   component that imports WASI, or anything outside `site:module`, is
//!   refused before the transpiler runs (01 §4.2: no WASI, ever);
//! - no TypeScript declarations, no source maps, no Node.js compatibility
//!   code, and no core wasm inlined as base64.
//!
//! The result is checked as well: one `.js` file, which holds no `import`
//! or `export … from` statement, no dynamic `import(…)` and no
//! `import.meta` (S05), and core wasm files that are byte for byte the
//! modules the component embeds (S05 found jco copies them verbatim). A
//! module jco would rewrite (one that needs multi-memory) is refused, so
//! the browser always runs the bytes wasmtime runs (01 §7.5, DEC-14 D1).
//!
//! Nothing here touches the disk. The editor transpiles in memory from
//! bytes it has just hash-checked (04 M11; decision D), and
//! `cargo xtask transpile` writes files with this same function.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use bytes::Bytes;
use js_component_bindgen::{InstantiationMode, TranspileOpts};
use wasmparser::{
    ComponentAlias, CoreType, Encoding, ExternalKind, Instance, ModuleTypeDeclaration, Parser,
    Payload, TypeRef,
};

use crate::cache::sha256_hex;
use crate::install::WIT_PACKAGE;

/// The transpiler and its exact version (decision B). It is part of every
/// glue cache key, so glue made by another transpiler is never served.
/// A unit test keeps it equal to the pin in this crate's `Cargo.toml`.
pub const TRANSPILER: &str = "js-component-bindgen 2.11.0";

/// The base name of every file [`transpile`] produces: `component.js`,
/// `component.core.wasm`, `component.core2.wasm`, … The glue names its
/// core files, so a fixed name keeps the output a function of the
/// component's bytes alone (01 §3.6).
pub const GLUE_NAME: &str = "component";

/// One output file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlueFile {
    /// Its file name: one segment, no folders.
    pub name: String,
    /// Its bytes.
    pub bytes: Bytes,
    /// The lowercase hex sha256 of [`Self::bytes`].
    pub sha256: String,
}

impl GlueFile {
    fn new(name: String, bytes: Vec<u8>) -> Self {
        let sha256 = sha256_hex(&bytes);
        Self {
            name,
            bytes: Bytes::from(bytes),
            sha256,
        }
    }
}

/// The browser glue of one component (01 §3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glue {
    /// The lowercase hex sha256 of the component it was made from.
    pub component_sha256: String,
    /// The glue, `component.js` (`text/javascript`).
    pub js: GlueFile,
    /// The core wasm modules (`application/wasm`), by file name.
    pub core: BTreeMap<String, GlueFile>,
}

impl Glue {
    /// The output file with this name, if [`transpile`] produced one.
    pub fn file(&self, name: &str) -> Option<&GlueFile> {
        if self.js.name == name {
            Some(&self.js)
        } else {
            self.core.get(name)
        }
    }

    /// Every output file: the glue first, then the core modules by name.
    pub fn files(&self) -> impl Iterator<Item = &GlueFile> {
        std::iter::once(&self.js).chain(self.core.values())
    }
}

/// Why a component has no glue. Install reports it as
/// [`crate::codes::E_MODULE_TRANSPILE`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TranspileError {
    /// The bytes aren't a component: a core module, or not wasm at all.
    #[error("the input isn't a WebAssembly component: {0}")]
    NotAComponent(String),
    /// The component imports WASI or another interface outside
    /// `site:module`, which the browser never provides (01 §4.2).
    #[error("the component imports {0:?}; {1}")]
    Import(String, &'static str),
    /// A core module defines a memory it doesn't export: the preview
    /// worker measures memories through their exports, so it couldn't hold
    /// this one to the memory budget (04 M9).
    #[error(
        "a core module defines memory {0} without exporting it, so the preview can't check its size"
    )]
    HiddenMemory(u32),
    /// A core name (an import, an export, a core instance's argument or
    /// export, or a name in a core module type) holds a character that
    /// would end or escape a JavaScript string. js-component-bindgen 2.11.0
    /// writes core names into the glue as `'{name}'` with no escaping, so
    /// such a name could put code into it (04 M4, M11; T12.3).
    #[error(
        "a core name ({0:?}) holds a quote, a backslash or a control character, which the preview's glue can't carry"
    )]
    UnquotableName(String),
    /// The transpiler refused the component.
    #[error("jco can't transpile the component: {0}")]
    Refused(String),
    /// The transpiler panicked (a bug in it, contained here).
    #[error("jco failed on the component (the transpiler panicked)")]
    Panicked,
    /// The transpiler's output isn't what the worker can load.
    #[error("unexpected transpiler output: {0}")]
    Output(String),
}

/// The transpiler options (S05's command line, decision D). Every field is
/// written out, so a version with new options fails to compile here until
/// someone decides on them.
fn options() -> TranspileOpts {
    TranspileOpts {
        name: GLUE_NAME.to_owned(),
        // `--no-typescript`.
        no_typescript: true,
        // `--instantiation sync`: `instantiate(getCoreModule, imports)`.
        instantiation_mode: Some(InstantiationMode::Sync),
        // Not read by 2.11.0; `None` is the default JavaScript bindings.
        import_bindings: None,
        // `--no-wasi-shim`: no import is mapped to a JavaScript package.
        map: None,
        // No `node:fs` fallback in the glue.
        nodejs_compat_disabled: true,
        // No core wasm inlined as base64 (instantiation mode never inlines;
        // 0 says so either way).
        base64_cutoff: 0,
        tla_compat: false,
        // Keep the glue's checks of values lifted from the guest.
        valid_lifting_optimization: false,
        tracing: false,
        no_component_error_wrapping: false,
        no_namespaced_exports: false,
        // jco's default: a module that needs multi-memory would be
        // rewritten; ours validate without it, so they stay verbatim (S05).
        multi_memory: false,
        guest: false,
        // Sync calls only: no JSPI (01 §7.3).
        async_mode: None,
        strict: false,
        flags_as_bigint: false,
        variants_inline_cases: false,
        use_namespace_objects: false,
        enum_values_screaming_snake_case: false,
        asmjs: false,
        // Exception handling stays masked off, so adapters use no
        // `try_table`, which today's engines run only behind a flag.
        supports_wasm_exnref: false,
    }
}

/// Transpiles `component` to sync jco glue plus its core wasm files (see
/// the module docs). Blocks while the transpiler runs: about 75 ms for the
/// 9 MB render-core.wasm and 3 ms for a test module in a release build on
/// Apple silicon (`timing_transpile`, an ignored test). On an async
/// runtime, call it where blocking is allowed.
pub fn transpile(component: &[u8]) -> Result<Glue, TranspileError> {
    let embedded = check_input(component)?;
    let out = catch_unwind(AssertUnwindSafe(|| {
        js_component_bindgen::transpile(component, options())
    }))
    .map_err(|_| TranspileError::Panicked)?
    .map_err(|e| TranspileError::Refused(format!("{e:#}")))?;

    let js_name = format!("{GLUE_NAME}.js");
    let mut js = None;
    let mut core = BTreeMap::new();
    for (name, bytes) in out.files {
        if name == js_name {
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| TranspileError::Output(format!("{name} isn't UTF-8")))?;
            let text = runner_apart(&decode_like_wasmtime(text)?)?;
            if let Some(line) = module_import(&text) {
                return Err(TranspileError::Output(format!(
                    "{name} would load code itself: {line:?}"
                )));
            }
            js = Some(GlueFile::new(name, text.into_bytes()));
        } else if is_core_file_name(&name) {
            if !embedded.contains(&bytes.as_slice()) {
                return Err(TranspileError::Output(format!(
                    "{name} isn't a module the component embeds"
                )));
            }
            core.insert(name.clone(), GlueFile::new(name, bytes));
        } else {
            return Err(TranspileError::Output(format!(
                "an unexpected file {name:?}"
            )));
        }
    }
    let js = js.ok_or_else(|| TranspileError::Output(format!("no {js_name}")))?;
    Ok(Glue {
        component_sha256: sha256_hex(component),
        js,
        core,
    })
}

/// jco's string decoders, as js-component-bindgen 2.11.0 writes them
/// (UTF-8, and UTF-16 for components that use that string encoding), each
/// with the line the glue gets instead: the same decoder, keeping a
/// leading U+FEFF and throwing on invalid input.
const DECODERS: [(&str, &str); 2] = [
    (
        "const TEXT_DECODER_UTF8 = new TextDecoder();",
        "const TEXT_DECODER_UTF8 = new TextDecoder(\"utf-8\", { ignoreBOM: true, fatal: true });",
    ),
    (
        "const utf16Decoder = new TextDecoder('utf-16');",
        "const utf16Decoder = new TextDecoder(\"utf-16\", { ignoreBOM: true, fatal: true });",
    ),
];

/// The glue with its string decoders decoding as wasmtime does (01 §3.6
/// item 4c; user decisions 2026-12-18 on phase 15's CONFLICTs A and C):
///
/// - A default `TextDecoder` drops a byte-order mark at the start of every
///   string it decodes, so a title starting with U+FEFF would lose it in
///   the preview (A): `ignoreBOM: true` keeps it.
/// - It also replaces invalid input with U+FFFD, where wasmtime traps (C):
///   `fatal: true` makes it throw, and the worker turns that into
///   `E-MODULE-TRAP` for that render only. render-core and Rust modules
///   always send valid UTF-8. jco's UTF-16 transcoder, used only by
///   components with UTF-16 strings, still replaces lone surrogates.
///
/// Each of jco's decoder lines may appear at most once, and the glue may
/// hold no other `TextDecoder`, or the transpile fails: a transpiler that
/// writes them differently must be looked at, not passed through.
fn decode_like_wasmtime(js: &str) -> Result<String, TranspileError> {
    let decoders = js.matches("new TextDecoder(").count();
    let mut known = 0;
    let mut out = js.to_owned();
    for (jco, ours) in DECODERS {
        let n = js.matches(jco).count();
        if n > 1 {
            return Err(TranspileError::Output(format!(
                "the glue has {n} lines {jco:?}"
            )));
        }
        known += n;
        out = out.replacen(jco, ours, 1);
    }
    if decoders != known {
        return Err(TranspileError::Output(format!(
            "the glue decodes strings in a way the preview doesn't know ({decoders} TextDecoder, \
             {known} known)"
        )));
    }
    Ok(out)
}

/// The names js-component-bindgen 2.11.0's instantiation runner declares
/// in `instantiate`'s own scope (its `transpile_bindgen.rs`, sync
/// instantiation), without reserving them.
const RUNNER_NAMES: [&str; 7] = [
    "gen",
    "promise",
    "resolve",
    "reject",
    "normalizeInstantiationError",
    "runNext",
    "maybeSyncReturn",
];

/// The runner's first line, as 2.11.0 writes it: it opens the generator
/// that instantiates the core modules.
const RUNNER_HEAD: &str = "let gen = (function* _initGenerator () {";

/// The rest of the runner, after the generator, as 2.11.0 writes it, up
/// to `instantiate`'s closing brace. jco indents the whole runner like the
/// scope around it (by 0 or 2 spaces, depending on the component), so the
/// glue's lines are compared without their leading spaces.
const RUNNER_TAIL: &str = r#"let promise, resolve, reject;
function normalizeInstantiationError (e) {
  // Native JSPI rejects a suspending import called from a
  // core start function before entering its JS wrapper.
  // At component instantiation time that always means the
  // implicit synchronous task attempted to block.
  if (typeof WebAssembly.SuspendError === 'function' && e instanceof WebAssembly.SuspendError) {
    return new WebAssembly.RuntimeError('cannot block a synchronous task before returning');
  }
  return e;
}
function runNext (value) {
  try {
    let done;
    do {
      ({ value, done } = gen.next(value));
    } while (!(value instanceof Promise) && !done);
    if (done) {
      if (resolve) return resolve(value);
      else return value;
    }
    if (!promise) promise = new Promise((_resolve, _reject) => (resolve = _resolve, reject = _reject));
    value.then(nextVal => done ? resolve() : runNext(nextVal), e => reject(normalizeInstantiationError(e)));
  }
  catch (e) {
    e = normalizeInstantiationError(e);
    if (reject) reject(e);
    else throw e;
  }
}
const maybeSyncReturn = runNext(null);
return promise || maybeSyncReturn;"#;

/// The glue with its instantiation runner's names out of the imports' way
/// (01 §3.5; phase 15, found by `preview-e2e`):
///
/// js-component-bindgen 2.11.0 binds each function a component imports by
/// its own name in `instantiate`'s scope, as in
/// `const { resolve } = imports['site:module/assets'];`, and its runner
/// declares [`RUNNER_NAMES`] in that same scope. A module that imports a
/// function with one of those names gets glue that doesn't parse, so the
/// worker can't load it: `assets.resolve` (01 §4.1) is one. The runner's
/// names get a `$` in front. jco names an import binding after its WIT
/// name in camel case, and a WIT name holds no `$`; what guarantees no
/// binding has one of the new names, though, is the check below, which
/// refuses glue that holds any of them already.
///
/// The runner must appear once, exactly as 2.11.0 writes it but for each
/// line's leading spaces, and none of the new names may be in the glue
/// already, or the transpile fails: a transpiler that writes it
/// differently must be looked at, not passed through.
fn runner_apart(js: &str) -> Result<String, TranspileError> {
    let unknown = |why: String| {
        TranspileError::Output(format!(
            "the glue's instantiation runner isn't the one the preview knows: {why}"
        ))
    };
    let lines: Vec<&str> = js.split_inclusive('\n').collect();
    let is = |i: usize, want: &str| {
        lines
            .get(i)
            .is_some_and(|l| l.trim_start_matches(' ').trim_end_matches('\n') == want)
    };
    let tail: Vec<&str> = RUNNER_TAIL
        .lines()
        .map(|l| l.trim_start_matches(' '))
        .collect();
    let heads: Vec<usize> = (0..lines.len()).filter(|&i| is(i, RUNNER_HEAD)).collect();
    let tails: Vec<usize> = (0..lines.len())
        .filter(|&i| tail.iter().enumerate().all(|(k, want)| is(i + k, want)))
        .collect();
    let (head, first) = match (heads.as_slice(), tails.as_slice()) {
        (&[h], &[t]) if h < t => (h, t),
        ([_], [_]) => return Err(unknown("its ending comes first".to_owned())),
        _ => {
            return Err(unknown(format!(
                "{} first lines, {} endings",
                heads.len(),
                tails.len()
            )));
        }
    };
    if let Some(name) = RUNNER_NAMES.iter().find(|n| js.contains(&format!("${n}"))) {
        return Err(unknown(format!("the glue already holds ${name}")));
    }
    let runner = first..first + tail.len();
    let mut out = String::with_capacity(js.len() + 64);
    for (i, line) in lines.iter().enumerate() {
        if i == head || runner.contains(&i) {
            out.push_str(&dollar_runner_names(line));
        } else {
            out.push_str(line);
        }
    }
    Ok(out)
}

/// `text` with a `$` before every whole identifier in [`RUNNER_NAMES`]:
/// `resolve` becomes `$resolve`, while `_resolve` and `Promise` stay.
fn dollar_runner_names(text: &str) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text;
    while let Some(start) = rest.find(word) {
        let (before, from) = rest.split_at(start);
        let (w, after) = from.split_at(from.find(|c: char| !word(c)).unwrap_or(from.len()));
        out.push_str(before);
        if RUNNER_NAMES.contains(&w) {
            out.push('$');
        }
        out.push_str(w);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Whether `name` is `component.core.wasm` or `component.core<N>.wasm`.
fn is_core_file_name(name: &str) -> bool {
    name.strip_prefix(GLUE_NAME)
        .and_then(|n| n.strip_prefix(".core"))
        .and_then(|n| n.strip_suffix(".wasm"))
        .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
}

/// The first line of `js` that would load code by itself: a static
/// `import`, an `export … from`, a dynamic `import(…)` or `import.meta`
/// (S05: the sync glue has none; the worker hands it everything).
///
/// This checks jco's own output, line by line, and is no defence against a
/// component that tries to put code into the glue: [`check_input`] keeps
/// that out by refusing core names jco can't quote ([`quotable`]). The
/// worker CSP is the containment either way (no eval; scripts only from
/// `/p/`).
pub fn module_import(js: &str) -> Option<&str> {
    js.lines().find(|line| {
        let t = line.trim_start();
        let static_import = t
            .strip_prefix("import")
            .and_then(|r| r.chars().next())
            .is_some_and(|c| c.is_whitespace() || matches!(c, '{' | '*' | '"' | '\''));
        let re_export = t.starts_with("export") && t.contains(" from ");
        static_import || re_export || t.contains("import(") || t.contains("import.meta")
    })
}

/// Checks that `bytes` are a component whose imports all come from
/// `site:module` (01 §4.2), and returns every core module it embeds, at
/// any depth, as byte ranges of `bytes`.
fn check_input(bytes: &[u8]) -> Result<Vec<&[u8]>, TranspileError> {
    let not_a_component = |e: &dyn std::fmt::Display| TranspileError::NotAComponent(e.to_string());
    let mut modules = Vec::new();
    let mut depth = 0usize;
    let mut header = false;
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(|e| not_a_component(&e))? {
            Payload::Version { encoding, .. } if depth == 0 => {
                if encoding != Encoding::Component {
                    return Err(not_a_component(&"it is a core module"));
                }
                header = true;
            }
            Payload::ComponentImportSection(reader) if depth == 0 => {
                for import in reader {
                    let name = import.map_err(|e| not_a_component(&e))?.name.name;
                    if let Some(why) = refused_import(name) {
                        return Err(TranspileError::Import(name.to_owned(), why));
                    }
                }
            }
            Payload::ModuleSection {
                unchecked_range, ..
            } => {
                let module = usize::try_from(unchecked_range.start)
                    .ok()
                    .zip(usize::try_from(unchecked_range.end).ok())
                    .and_then(|(start, end)| bytes.get(start..end))
                    .ok_or_else(|| not_a_component(&"a module section is out of bounds"))?;
                if let Some(index) = hidden_memory(module).map_err(|e| not_a_component(&e))? {
                    return Err(TranspileError::HiddenMemory(index));
                }
                modules.push(module);
                depth += 1;
            }
            Payload::ComponentSection { .. } => depth += 1,
            Payload::End(_) => depth = depth.saturating_sub(1),
            // Every core name, in nested modules too (`parse_all` walks into
            // them), must be one jco can write as `'{name}'`.
            Payload::ImportSection(reader) => {
                for import in reader.into_imports() {
                    let import = import.map_err(|e| not_a_component(&e))?;
                    quotable(import.module)?;
                    quotable(import.name)?;
                }
            }
            Payload::ExportSection(reader) => {
                for export in reader {
                    quotable(export.map_err(|e| not_a_component(&e))?.name)?;
                }
            }
            Payload::InstanceSection(reader) => {
                for instance in reader {
                    match instance.map_err(|e| not_a_component(&e))? {
                        Instance::Instantiate { args, .. } => {
                            for arg in &args {
                                quotable(arg.name)?;
                            }
                        }
                        Instance::FromExports(exports) => {
                            for export in &exports {
                                quotable(export.name)?;
                            }
                        }
                    }
                }
            }
            Payload::ComponentAliasSection(reader) => {
                for alias in reader {
                    if let ComponentAlias::CoreInstanceExport { name, .. } =
                        alias.map_err(|e| not_a_component(&e))?
                    {
                        quotable(name)?;
                    }
                }
            }
            Payload::CoreTypeSection(reader) => {
                for ty in reader {
                    if let CoreType::Module(decls) = ty.map_err(|e| not_a_component(&e))? {
                        for decl in &decls {
                            match decl {
                                ModuleTypeDeclaration::Import(import) => {
                                    quotable(import.module)?;
                                    quotable(import.name)?;
                                }
                                ModuleTypeDeclaration::Export { name, .. } => quotable(name)?,
                                _ => {}
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if !header {
        return Err(not_a_component(&"it is empty"));
    }
    Ok(modules)
}

/// The first memory `module` (a core module) defines but doesn't export
/// (04 M9; phase 15 security review finding 5). The preview worker checks
/// memory sizes after each call through the memories instances export,
/// while the server's `StoreLimits` sees every memory, so every memory a
/// module defines must be exported. A memory a module imports is defined,
/// and so exported, by another module of the component.
fn hidden_memory(module: &[u8]) -> wasmparser::Result<Option<u32>> {
    let mut imported = 0u32;
    let mut defined = 0u32;
    let mut exported = BTreeSet::new();
    for payload in Parser::new(0).parse_all(module) {
        match payload? {
            Payload::ImportSection(reader) => {
                for import in reader.into_imports() {
                    if matches!(import?.ty, TypeRef::Memory(_)) {
                        imported = imported.saturating_add(1);
                    }
                }
            }
            Payload::MemorySection(reader) => defined = defined.saturating_add(reader.count()),
            Payload::ExportSection(reader) => {
                for export in reader {
                    let export = export?;
                    if export.kind == ExternalKind::Memory {
                        exported.insert(export.index);
                    }
                }
            }
            _ => {}
        }
    }
    Ok((imported..imported.saturating_add(defined)).find(|i| !exported.contains(i)))
}

/// Refuses a core name that would end or escape the `'{name}'` jco writes
/// it as: a quote of any kind, a backslash, a control character, or a
/// line or paragraph separator (both end a line in JavaScript). It also
/// refuses `${` and `*/`, which would matter only if a later jco put names
/// in a template literal or a block comment. Compilers write names such as
/// `cabi_realloc`, `$root` or `[export]site:module/render@0.1.0`, which
/// pass (04 M4, M11; T12.3). Audited against [`TRANSPILER`]'s `names.rs`
/// (`maybe_quote_id`, `maybe_quote_member`).
fn quotable(name: &str) -> Result<(), TranspileError> {
    let bad =
        |c: char| matches!(c, '\'' | '"' | '`' | '\\' | '\u{2028}' | '\u{2029}') || c.is_control();
    if name.chars().any(bad) || name.contains("${") || name.contains("*/") {
        return Err(TranspileError::UnquotableName(
            name.chars().take(80).collect(),
        ));
    }
    Ok(())
}

/// Why the browser can't provide this import, or `None` for a
/// `site:module` interface (which ones a module may use is install's
/// check, 01 §4.2).
fn refused_import(name: &str) -> Option<&'static str> {
    if name.starts_with("wasi:") {
        return Some("WASI is never provided, in the browser or on the server");
    }
    let in_package = name
        .strip_prefix(WIT_PACKAGE)
        .is_some_and(|rest| rest.starts_with('/'));
    if in_package {
        None
    } else {
        Some("the preview worker provides site:module interfaces only")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn b_transpiler_matches_the_cargo_pin() {
        let manifest = include_str!("../Cargo.toml");
        let version = TRANSPILER.strip_prefix("js-component-bindgen ").unwrap();
        let pin = format!("js-component-bindgen = {{ version = \"={version}\"");
        assert!(manifest.contains(&pin), "{pin}");
    }

    #[test]
    fn s05_core_file_names() {
        for ok in [
            "component.core.wasm",
            "component.core2.wasm",
            "component.core12.wasm",
        ] {
            assert!(is_core_file_name(ok), "{ok}");
        }
        for bad in [
            "component.js",
            "component.core.wasm.map",
            "component.corex.wasm",
            "other.core.wasm",
            "component.core2.wat",
            "../component.core.wasm",
        ] {
            assert!(!is_core_file_name(bad), "{bad}");
        }
    }

    #[test]
    fn s05_module_import_finds_every_loading_form() {
        for js in [
            "import x from 'y';",
            "  import { a } from \"b\";",
            "import*as n from 'm';",
            "import 'side-effect';",
            "export { a } from './b.js';",
            "export * from './b.js';",
            "const m = await import('node:fs/promises');",
            "fetch(new URL('./x.wasm', import.meta.url));",
        ] {
            assert!(module_import(js).is_some(), "{js}");
        }
        for js in [
            "export function instantiate(getCoreModule, imports) {",
            "const { a } = imports['site:module/content@0.1.0'];",
            "let importedThing = 1;",
            "// imports are passed in",
            "export const x = 1;",
        ] {
            assert_eq!(module_import(js), None, "{js}");
        }
    }

    #[test]
    fn m4_imports_outside_site_module_are_refused() {
        assert_eq!(refused_import("site:module/content@0.1.0"), None);
        assert_eq!(refused_import("site:module/snapshot@0.1.0"), None);
        for name in [
            "wasi:io/streams@0.2.0",
            "wasi:cli/environment@0.2.0",
            "site:modulex/content@0.1.0",
            "site:other/x@0.1.0",
            "env",
            "",
        ] {
            assert!(refused_import(name).is_some(), "{name}");
        }
    }

    /// Phase 15 CONFLICTs A and C: the glue's decoders keep a leading
    /// U+FEFF and throw on invalid input, and a glue that decodes any other
    /// way is refused.
    #[test]
    fn dec10_glue_decodes_strings_like_wasmtime() {
        let [(utf8, utf8_kept), (utf16, utf16_kept)] = DECODERS;
        let glue = format!("  {utf16}\nlet a = 1;\n  {utf8}\nlet b = 2;\n");
        let kept = decode_like_wasmtime(&glue).unwrap();
        assert_eq!(
            kept,
            format!("  {utf16_kept}\nlet a = 1;\n  {utf8_kept}\nlet b = 2;\n")
        );
        assert_eq!(kept.matches("{ ignoreBOM: true, fatal: true }").count(), 2);
        assert_eq!(
            decode_like_wasmtime(utf8).unwrap(),
            utf8_kept,
            "one decoder alone"
        );
        assert_eq!(decode_like_wasmtime("no strings").unwrap(), "no strings");
        for bad in [
            format!("{utf8}\n{utf8}"),
            "const D = new TextDecoder('utf-16le');".to_owned(),
            format!("{utf8}\nconst E = new TextDecoder();"),
        ] {
            assert!(
                matches!(decode_like_wasmtime(&bad), Err(TranspileError::Output(_))),
                "{bad}"
            );
        }
    }

    /// The runner's names get a `$`, so a module can import `resolve`
    /// (`assets`, 01 §4.1) and its glue still parses, at either of jco's
    /// indentations; any other runner is refused (phase 15, `preview-e2e`).
    #[test]
    fn s05_runner_names_leave_room_for_imports() {
        let indent = |text: &str, by: &str| -> String {
            text.lines().map(|l| format!("{by}{l}\n")).collect()
        };
        for by in ["", "  "] {
            let import = format!("{by}const {{ resolve }} = imports['site:module/assets'];\n");
            // The generator's body calls the import, as jco's trampolines do.
            let body = format!("{by}  yield resolve(1);\n");
            let glue = format!(
                "export function instantiate(getCoreModule, imports) {{\n{import}{}{body}{by}}})();\n{}}};\n",
                indent(RUNNER_HEAD, by),
                indent(RUNNER_TAIL, by),
            );
            let out = runner_apart(&glue).unwrap();
            assert!(out.contains(&import), "the import keeps its name");
            assert!(out.contains(&body), "calls to the import keep its name");
            for line in [
                "let $gen = (function* _initGenerator () {\n",
                "let $promise, $resolve, $reject;\n",
                "function $normalizeInstantiationError (e) {\n",
                "      ({ value, done } = $gen.next(value));\n",
                "      if ($resolve) return $resolve(value);\n",
                "    if (!$promise) $promise = new Promise((_resolve, _reject) => ($resolve = \
                 _resolve, $reject = _reject));\n",
                "const $maybeSyncReturn = $runNext(null);\n",
                "return $promise || $maybeSyncReturn;\n",
            ] {
                assert!(out.contains(&format!("\n{by}{line}")), "{by:?} {line}");
            }
            // Only names changed, and none is left bare.
            assert_eq!(out.replace('$', ""), glue);
            let runner = out.replace(&import, "").replace(&body, "");
            assert_eq!(dollar_runner_names(&runner), runner, "a name is left bare");
            for bad in [
                glue.replace(&indent(RUNNER_HEAD, by), ""),
                glue.replace(&indent(RUNNER_HEAD, by), &indent(RUNNER_HEAD, by).repeat(2)),
                glue.replace(&indent(RUNNER_TAIL, by), ""),
                format!("{glue}{}", indent(RUNNER_TAIL, by)),
                format!("{}{}", indent(RUNNER_TAIL, by), indent(RUNNER_HEAD, by)),
                glue.replace("let promise, resolve", "let promise,  resolve"),
                glue.replace("return e;", "return e ;"),
                glue.replace(&import, "const { $resolve } = imports['x'];\n"),
            ] {
                assert!(
                    matches!(runner_apart(&bad), Err(TranspileError::Output(_))),
                    "{bad}"
                );
            }
        }
        assert!(!RUNNER_TAIL.contains('$'));
        assert_eq!(
            dollar_runner_names("_resolve Promise resolves"),
            "_resolve Promise resolves"
        );
    }

    /// A core module: the header, then sections given as (id, contents).
    fn core(sections: &[(u8, &[u8])]) -> Vec<u8> {
        let mut m = b"\0asm\x01\0\0\0".to_vec();
        for (id, body) in sections {
            m.push(*id);
            m.push(u8::try_from(body.len()).expect("a short test section"));
            m.extend_from_slice(body);
        }
        m
    }

    /// 04 M9 (security review finding 5): every memory a module defines is
    /// exported, so the worker's after-call check sees it.
    #[test]
    fn m9_a_memory_must_be_exported_to_be_measured() {
        const IMPORT_MEMORY: (u8, &[u8]) = (2, b"\x01\x01m\x01x\x02\x00\x01");
        const ONE_MEMORY: (u8, &[u8]) = (5, b"\x01\x00\x01");
        let export = |index: u8| -> Vec<u8> {
            let mut b = b"\x01\x06memory\x02".to_vec();
            b.push(index);
            b
        };
        let e0 = export(0);
        let e1 = export(1);
        let hidden = |sections: &[(u8, &[u8])]| hidden_memory(&core(sections)).expect("parses");
        assert_eq!(hidden(&[]), None);
        assert_eq!(hidden(&[ONE_MEMORY]), Some(0));
        assert_eq!(hidden(&[ONE_MEMORY, (7, &e0)]), None);
        assert_eq!(hidden(&[IMPORT_MEMORY]), None);
        assert_eq!(hidden(&[IMPORT_MEMORY, ONE_MEMORY, (7, &e0)]), Some(1));
        assert_eq!(hidden(&[IMPORT_MEMORY, ONE_MEMORY, (7, &e1)]), None);
    }

    /// A component around `sections`, given as (id, contents).
    fn component(sections: &[(u8, &[u8])]) -> Vec<u8> {
        let mut c = b"\0asm\x0d\0\x01\0".to_vec();
        for (id, body) in sections {
            c.push(*id);
            c.push(u8::try_from(body.len()).expect("a short test section"));
            c.extend_from_slice(body);
        }
        c
    }

    /// Security re-review (T12.3; 04 M4, M11): names that would end or
    /// escape jco's `'{name}'` are refused; compilers' own names pass.
    #[test]
    fn m11_core_names_must_be_quotable() {
        assert_eq!(
            TRANSPILER, "js-component-bindgen 2.11.0",
            "quotable(), DECODERS and the RUNNER_ constants were audited against 2.11.0's glue: \
             before an upgrade, re-read its names.rs (maybe_quote_id, maybe_quote_member), its \
             TextDecoder lines and its instantiation runner (transpile_bindgen.rs)"
        );
        for ok in [
            "cabi_realloc",
            "$root",
            "[export]site:module/render@0.1.0",
            "[resource-drop]entry",
            "wit-component:shim",
            "0",
            "été",
            "",
        ] {
            assert!(quotable(ok).is_ok(), "{ok:?}");
        }
        for bad in [
            "a'b",
            "a\"b",
            "a`b",
            "a\\b",
            "a\nb",
            "a\rb",
            "a\u{2028}b",
            "a\u{2029}b",
            "a\0b",
            "a\u{7f}b",
            "a\u{85}b",
            "a${b}",
            "a*/b",
        ] {
            assert!(
                matches!(quotable(bad), Err(TranspileError::UnquotableName(_))),
                "{bad:?}"
            );
        }
    }

    /// The same check, where `check_input` finds the names: a nested core
    /// module's imports and exports, a core instance's exports, an alias of
    /// a core instance's export, and a core module type's names.
    #[test]
    fn m11_check_input_refuses_unquotable_core_names() {
        const MEMORY: (u8, &[u8]) = (5, b"\x01\x00\x01");
        let module = |sections: &[(u8, &[u8])]| component(&[(1, &core(sections))]);
        let refused =
            |bytes: &[u8]| matches!(check_input(bytes), Err(TranspileError::UnquotableName(_)));

        // A memory exported as `m`, then as `m'`.
        assert!(check_input(&module(&[MEMORY, (7, b"\x01\x01m\x02\x00")])).is_ok());
        assert!(refused(&module(&[MEMORY, (7, b"\x01\x02m'\x02\x00")])));
        // A memory imported from `m'`.`x`, and from `m`.`x\n`.
        assert!(check_input(&module(&[(2, b"\x01\x01m\x01x\x02\x00\x01")])).is_ok());
        assert!(refused(&module(&[(2, b"\x01\x02m'\x01x\x02\x00\x01")])));
        assert!(refused(&module(&[(2, b"\x01\x01m\x02x\n\x02\x00\x01")])));
        // A module instantiated with an instance as argument `a`, then `a'`.
        assert!(check_input(&component(&[(2, b"\x01\x00\x00\x01\x01a\x12\x00")])).is_ok());
        assert!(refused(&component(&[(
            2,
            b"\x01\x00\x00\x01\x02a'\x12\x00"
        )])));
        // A core instance made from exports, one of them named `a\`.
        assert!(check_input(&component(&[(2, b"\x01\x01\x01\x01a\x02\x00")])).is_ok());
        assert!(refused(&component(&[(2, b"\x01\x01\x01\x02a\\\x02\x00")])));
        // An alias of core instance 0's memory export `a`, then `a'`.
        assert!(check_input(&component(&[(6, b"\x01\x00\x02\x01\x00\x01a")])).is_ok());
        assert!(refused(&component(&[(6, b"\x01\x00\x02\x01\x00\x02a'")])));
        // A core module type exporting a memory `m`, then `m'`, and one
        // importing it from `m"`.`x`.
        assert!(check_input(&component(&[(3, b"\x01\x50\x01\x03\x01m\x02\x00\x01")])).is_ok());
        assert!(refused(&component(&[(
            3,
            b"\x01\x50\x01\x03\x02m'\x02\x00\x01"
        )])));
        assert!(refused(&component(&[(
            3,
            b"\x01\x50\x01\x00\x02m\"\x01x\x02\x00\x01"
        )])));
        // A core module type importing a memory as `m`.`x`, then `m`.`x'`.
        assert!(
            check_input(&component(&[(
                3,
                b"\x01\x50\x01\x00\x01m\x01x\x02\x00\x01"
            )]))
            .is_ok()
        );
        assert!(refused(&component(&[(
            3,
            b"\x01\x50\x01\x00\x01m\x02x'\x02\x00\x01"
        )])));
    }

    #[test]
    fn m4_non_components_are_refused_not_panicked() {
        for bytes in [
            &b""[..],
            b"not wasm at all",
            b"\0asm\x01\0\0\0", // an empty core module
            b"\0asm\x0d\0\x01", // a component header cut short
        ] {
            let e = transpile(bytes).unwrap_err();
            assert!(matches!(e, TranspileError::NotAComponent(_)), "{e:?}");
        }
    }
}
