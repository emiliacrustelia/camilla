//! Packages, install, registry, parent chains, uninstall and the site lock
//! (01 §2.1, §2.2, §2.4, §2.5; 04 M8, M11, T4.2, T4.8, T12.4; D8, 05 B20,
//! DEC-20 D9; phase 07 decisions C and D).
//!
//! Every package here is component-free or uses the empty component, so
//! the file runs without the test modules (those tests are in
//! `install_components.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::io::{Cursor, Write};

use model::{
    Diagnostic, EntryId, EntryLocation, EntryPath, LockSource, Manifest, ModuleId, ModuleSource,
    ModulesLock, SafePath, Severity,
};
use module_host::HostEngine;
use module_host::cache::sha256_hex;
use module_host::codes::{
    E_MODULE_CHAIN, E_MODULE_HASH, E_MODULE_IN_USE, E_MODULE_LOCK, E_MODULE_SCHEMA, E_PACKAGE,
};
use module_host::engine::EDITOR_VERSION;
use module_host::install::{InstallOutcome, Installed, install};
use module_host::limits::{PACKAGE_MAX_FILE_BYTES, PACKAGE_MAX_FILES, PACKAGE_MAX_TOTAL_BYTES};
use module_host::package::{PackageLimits, pack, read_manifest, read_package, read_package_with};
use module_host::registry::{ModuleError, Registry, package_key};
use module_host::sitelock::{self, LOCK_KEY};
use semver::Version;
use store::{Key, LocalFs, Precondition, Store};
use wasmtime::component::Component;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

/// The empty component: compiles, imports nothing, exports nothing.
const EMPTY_COMPONENT: &[u8] = &[0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];
/// What the stub `describe` returns, and the packages' `schema.json`.
const SCHEMA: &str = r#"{"fields":[]}"#;

// ---------------------------------------------------------------- helpers

/// A package under construction.
#[derive(Clone)]
struct Pkg {
    id: String,
    version: String,
    parent: Option<(String, String)>,
    renderer: Option<Vec<u8>>,
    schema: Option<String>,
    extra_toml: String,
    files: Vec<(String, Vec<u8>)>,
}

impl Pkg {
    /// A root module with the empty component and a matching schema.
    fn root(id: &str, version: &str) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            parent: None,
            renderer: Some(EMPTY_COMPONENT.to_vec()),
            schema: Some(SCHEMA.into()),
            extra_toml: String::new(),
            files: Vec::new(),
        }
    }

    /// A child that inherits its parent's renderer.
    fn child(id: &str, version: &str, parent: &str, range: &str) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            parent: Some((parent.into(), range.into())),
            renderer: None,
            schema: None,
            extra_toml: String::new(),
            files: Vec::new(),
        }
    }

    fn toml(&self, extra: &str) -> Self {
        let mut p = self.clone();
        p.extra_toml.push_str(extra);
        p
    }

    fn file(&self, name: &str, data: &[u8]) -> Self {
        let mut p = self.clone();
        p.files.push((name.into(), data.to_vec()));
        p
    }

    fn manifest(&self) -> String {
        let mut m = format!(
            "[module]\nid = \"{}\"\nversion = \"{}\"\nhost-api = \"^0.1\"\nformat = \"test/1\"\n",
            self.id, self.version
        );
        if let Some((id, range)) = &self.parent {
            m.push_str(&format!(
                "parent = {{ id = \"{id}\", version = \"{range}\" }}\n"
            ));
        }
        if let Some(wasm) = &self.renderer {
            m.push_str(&format!(
                "\n[renderer]\nwasm = \"renderer.wasm\"\nsha256 = \"{}\"\n",
                sha256_hex(wasm)
            ));
        }
        m.push_str(&self.extra_toml);
        m
    }

    fn files(&self) -> BTreeMap<SafePath, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut add = |name: &str, data: Vec<u8>| {
            files.insert(SafePath::parse(name).unwrap(), data);
        };
        add("module.toml", self.manifest().into_bytes());
        if let Some(wasm) = &self.renderer {
            add("renderer.wasm", wasm.clone());
        }
        if let Some(schema) = &self.schema {
            add("schema.json", schema.clone().into_bytes());
        }
        for (name, data) in &self.files {
            add(name, data.clone());
        }
        files
    }

    fn bytes(&self) -> Vec<u8> {
        pack(&self.files()).unwrap()
    }
}

/// One raw zip entry: name, data, compression, external attributes, or a
/// folder.
struct Raw<'a> {
    name: &'a str,
    data: &'a [u8],
    attrs: Option<u32>,
    dir: bool,
}

fn file<'a>(name: &'a str, data: &'a [u8]) -> Raw<'a> {
    Raw {
        name,
        data,
        attrs: None,
        dir: false,
    }
}

/// Writes entries verbatim (no name checks) with `method`.
fn raw_zip(entries: &[Raw<'_>], method: CompressionMethod) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for e in entries {
        let mut o = SimpleFileOptions::default()
            .compression_method(method)
            .last_modified_time(DateTime::default());
        if let Some(attrs) = e.attrs {
            o = o.external_attributes(attrs);
        }
        if e.dir {
            w.add_directory(e.name, o).unwrap();
        } else {
            w.start_file(e.name, o).unwrap();
            w.write_all(e.data).unwrap();
        }
    }
    w.finish().unwrap().into_inner()
}

/// A valid root package's entries plus `extra`.
fn root_with(extra: Vec<Raw<'_>>) -> Vec<u8> {
    let manifest = Pkg::root("me.trav", "1.0.0").manifest();
    let mut entries = vec![
        file("module.toml", manifest.as_bytes()),
        file("renderer.wasm", EMPTY_COMPONENT),
        file("schema.json", SCHEMA.as_bytes()),
    ];
    entries.extend(extra);
    raw_zip(&entries, CompressionMethod::Stored)
}

fn replace_all(bytes: &mut [u8], from: &[u8], to: &[u8]) -> usize {
    assert_eq!(from.len(), to.len());
    let mut n = 0;
    let mut i = 0;
    while i + from.len() <= bytes.len() {
        if &bytes[i..i + from.len()] == from {
            bytes[i..i + from.len()].copy_from_slice(to);
            n += 1;
            i += from.len();
        } else {
            i += 1;
        }
    }
    n
}

/// Sets the uncompressed size of every entry in the local headers and the
/// central directory (a header that lies, decision C).
fn set_declared_size(bytes: &mut [u8], size: u32) {
    let le = size.to_le_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        match &bytes[i..i + 4] {
            [0x50, 0x4b, 0x03, 0x04] => bytes[i + 22..i + 26].copy_from_slice(&le),
            [0x50, 0x4b, 0x01, 0x02] => bytes[i + 24..i + 28].copy_from_slice(&le),
            _ => {}
        }
        i += 1;
    }
}

fn codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn refused(r: Result<impl std::fmt::Debug, ModuleError>) -> Vec<Diagnostic> {
    match r {
        Err(ModuleError::Refused(diags)) => diags,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn assert_one(diags: &[Diagnostic], code: &str, needle: &str) {
    assert!(
        diags
            .iter()
            .any(|d| d.code == code && d.message.contains(needle)),
        "no {code} containing {needle:?} in {diags:#?}"
    );
}

fn id(s: &str) -> ModuleId {
    ModuleId::parse(s).unwrap()
}

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

/// A component that imports one empty instance under each name:
/// `(component (type (instance)) (import "<name>" (instance (type 0))) …)`.
fn component_importing(names: &[&str]) -> Vec<u8> {
    let mut out = vec![0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];
    out.extend([0x07, 0x03, 0x01, 0x42, 0x00]); // type section: one empty instance type
    let mut body = vec![u8::try_from(names.len()).unwrap()];
    for name in names {
        body.push(0x00); // plain name
        body.push(u8::try_from(name.len()).unwrap());
        body.extend(name.bytes());
        body.extend([0x05, 0x00]); // an instance of type 0
    }
    assert!(body.len() < 128, "one-byte LEB128 section size");
    out.push(0x0a); // import section
    out.push(u8::try_from(body.len()).unwrap());
    out.extend(body);
    out
}

fn describe_ok(_: &Component, _: &Manifest) -> Result<String, Vec<Diagnostic>> {
    Ok(SCHEMA.into())
}

struct Env {
    _dir: tempfile::TempDir,
    store: LocalFs,
    engine: HostEngine,
    registry: Registry,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalFs::open(dir.path()).unwrap();
    Env {
        _dir: dir,
        store,
        engine: HostEngine::new().unwrap(),
        registry: Registry::new(),
    }
}

impl Env {
    async fn install(&mut self, p: &Pkg) -> Result<Installed, ModuleError> {
        self.install_bytes(p.bytes(), ModuleSource::Package).await
    }

    async fn install_bytes(
        &mut self,
        bytes: Vec<u8>,
        source: ModuleSource,
    ) -> Result<Installed, ModuleError> {
        install(
            &self.engine,
            &self.store,
            &mut self.registry,
            bytes.into(),
            source,
            &describe_ok,
        )
        .await
    }

    /// Puts a package straight into the Store, bypassing install.
    async fn put_raw(&self, p: &Pkg) {
        let key = package_key(&id(&p.id), &v(&p.version)).unwrap();
        self.store
            .put(&key, p.bytes().into(), Precondition::None)
            .await
            .unwrap();
    }

    async fn rescan(&mut self) -> Vec<Diagnostic> {
        let (registry, diags) = Registry::scan(&self.store).await.unwrap();
        self.registry = registry;
        diags
    }
}

// ------------------------------------------------- .sitemod reading (M8)

/// 04 M8, T4.2: the traversal corpus. Each name is added to an otherwise
/// valid package, and the package is refused with `E-PACKAGE`.
#[test]
fn m8_t4_2_traversal_corpus_is_refused() {
    let nfd = "assets/e\u{301}.png";
    let names = [
        ("../x", "'..'"),
        ("assets/../x", "'..'"),
        ("/abs", "absolute"),
        ("/etc/passwd", "absolute"),
        ("a\\b", "backslash"),
        ("assets\\..\\x", "backslash"),
        ("C:x", "':'"),
        ("assets/x:stream", "':'"),
        (".git/config", "git"),
        ("assets/.GIT/config", "git"),
        (nfd, "NFC"),
        ("assets/con.txt", "reserved"),
        ("assets/x.", "ends with a dot"),
        ("assets//x", "empty segment"),
        ("src/lib.rs", "outside the package layout"),
        ("README.md", "outside the package layout"),
        ("Module.toml", "outside the package layout"),
        ("module.toml/x", "outside the package layout"),
        ("browser/glue.js", "generated at install"),
    ];
    for (name, why) in names {
        let diags = read_package(&root_with(vec![file(name, b"x")])).unwrap_err();
        assert_eq!(codes(&diags), [E_PACKAGE], "{name:?}: {diags:#?}");
        assert!(
            diags[0].message.contains(&format!("{name:?}")),
            "{name:?}: {diags:#?}"
        );
        assert!(diags[0].message.contains(why), "{name:?}: {diags:#?}");
    }
    // A `browser/` folder entry on its own is refused too.
    let diags = read_package(&root_with(vec![Raw {
        name: "browser/",
        data: b"",
        attrs: None,
        dir: true,
    }]))
    .unwrap_err();
    assert_one(&diags, E_PACKAGE, "generated at install");
}

/// 04 M8, T4.2: a symbolic link entry (unix mode in the external
/// attributes) is refused, whatever it points to.
#[test]
fn m8_t4_2_symlink_entry_is_refused() {
    let link = Raw {
        name: "assets/link",
        data: b"../../.ssh/id_ed25519",
        attrs: Some(0o120_777 << 16),
        dir: false,
    };
    let diags = read_package(&root_with(vec![link])).unwrap_err();
    assert_one(&diags, E_PACKAGE, "symbolic link");
    let fifo = Raw {
        name: "assets/fifo",
        data: b"",
        attrs: Some(0o010_644 << 16),
        dir: false,
    };
    assert_one(
        &read_package(&root_with(vec![fifo])).unwrap_err(),
        E_PACKAGE,
        "special file",
    );
}

/// 04 M8 (T5.3, D3, D4): exact duplicates, case twins, fold twins and a
/// file used as a folder are refused.
#[test]
fn m8_duplicates_and_case_duplicates_are_refused() {
    let mut dup = root_with(vec![file("assets/a1", b"1"), file("assets/a2", b"2")]);
    assert_eq!(replace_all(&mut dup, b"assets/a2", b"assets/a1"), 2);
    assert_one(&read_package(&dup).unwrap_err(), E_PACKAGE, "same name");

    for (a, b) in [
        ("assets/A.png", "assets/a.png"),
        ("assets/stra\u{df}e", "assets/STRASSE"),
        // Folder twins, though only the files are entries.
        ("assets/Icons/x.svg", "assets/icons/y.svg"),
        ("editor/UI/x.js", "editor/ui/y.js"),
    ] {
        let diags = read_package(&root_with(vec![file(a, b"1"), file(b, b"2")])).unwrap_err();
        assert_one(&diags, E_PACKAGE, "differ only in case or Unicode form");
    }

    let diags = read_package(&root_with(vec![
        file("assets/x", b"1"),
        file("assets/x/y", b"2"),
    ]))
    .unwrap_err();
    assert_one(&diags, E_PACKAGE, "which is a file");
    let diags = read_package(&root_with(vec![
        file("assets/X", b"1"),
        file("assets/x/y", b"2"),
    ]))
    .unwrap_err();
    assert_one(&diags, E_PACKAGE, "which is a file");
}

/// 04 M8: only stored and deflate; no encryption.
#[test]
fn m8_compression_methods_and_encryption() {
    let deflated = {
        let manifest = Pkg::root("me.trav", "1.0.0").manifest();
        raw_zip(
            &[
                file("module.toml", manifest.as_bytes()),
                file("renderer.wasm", EMPTY_COMPONENT),
                file("schema.json", SCHEMA.as_bytes()),
            ],
            CompressionMethod::Deflated,
        )
    };
    assert!(read_package(&deflated).is_ok());

    // Flag bit 0 (encrypted) in the local header and the central directory.
    let mut encrypted = root_with(vec![file("assets/a", b"secret")]);
    let mut i = 0;
    while i + 4 <= encrypted.len() {
        match &encrypted[i..i + 4] {
            [0x50, 0x4b, 0x03, 0x04] => encrypted[i + 6] |= 1,
            [0x50, 0x4b, 0x01, 0x02] => encrypted[i + 8] |= 1,
            _ => {}
        }
        i += 1;
    }
    let diags = read_package(&encrypted).unwrap_err();
    assert!(codes(&diags).iter().all(|c| *c == E_PACKAGE), "{diags:#?}");
    assert_one(&diags, E_PACKAGE, "\"assets/a\" is encrypted");

    // Method 12 (bzip2) is refused from the central directory.
    let mut bzip = root_with(vec![file("assets/a", b"x")]);
    let mut i = 0;
    while i + 4 <= bzip.len() {
        match &bzip[i..i + 4] {
            [0x50, 0x4b, 0x03, 0x04] => bzip[i + 8] = 12,
            [0x50, 0x4b, 0x01, 0x02] => bzip[i + 10] = 12,
            _ => {}
        }
        i += 1;
    }
    let diags = read_package(&bzip).unwrap_err();
    assert!(codes(&diags).iter().all(|c| *c == E_PACKAGE), "{diags:#?}");
    assert_one(&diags, E_PACKAGE, "only stored and deflate are allowed");
}

#[test]
fn m8_not_a_zip_and_missing_manifest() {
    assert_one(&read_package(b"not a zip").unwrap_err(), E_PACKAGE, "zip");
    let no_manifest = raw_zip(&[file("schema.json", b"{}")], CompressionMethod::Stored);
    assert_one(
        &read_package(&no_manifest).unwrap_err(),
        E_PACKAGE,
        "no module.toml",
    );
    let bad_toml = raw_zip(
        &[file("module.toml", b"[module")],
        CompressionMethod::Stored,
    );
    assert_eq!(
        codes(&read_package(&bad_toml).unwrap_err()),
        ["E-MANIFEST-SYNTAX"]
    );
}

/// Decision C: more than 4,096 entries.
#[test]
fn decision_c_too_many_entries() {
    let names: Vec<String> = (0..PACKAGE_MAX_FILES)
        .map(|i| format!("assets/{i}"))
        .collect();
    let mut entries: Vec<Raw<'_>> = names.iter().map(|n| file(n, b"")).collect();
    let manifest = Pkg::root("me.trav", "1.0.0").manifest();
    entries.push(file("module.toml", manifest.as_bytes()));
    let diags = read_package(&raw_zip(&entries, CompressionMethod::Stored)).unwrap_err();
    assert_one(
        &diags,
        E_PACKAGE,
        &format!("{} entries", PACKAGE_MAX_FILES + 1),
    );
    assert_one(&diags, E_PACKAGE, &format!("at most {PACKAGE_MAX_FILES}"));
}

/// Decision C: one file at the cap is read; one byte more is refused.
#[test]
fn decision_c_one_file_just_over_the_cap() {
    let cap = usize::try_from(PACKAGE_MAX_FILE_BYTES).unwrap();
    let at_cap = vec![0u8; cap];
    let pkg = read_package(&root_with(vec![file("assets/big.bin", &at_cap)])).unwrap();
    assert_eq!(pkg.file("assets/big.bin").unwrap().len(), cap);

    let over = vec![0u8; cap + 1];
    let diags = read_package(&root_with(vec![file("assets/big.bin", &over)])).unwrap_err();
    assert_eq!(codes(&diags), [E_PACKAGE]);
    assert!(
        diags[0]
            .message
            .contains("\"assets/big.bin\" is larger than 32 MiB"),
        "{diags:#?}"
    );
}

/// Decision C: a deflate bomb whose headers lie. Claiming a small size
/// stops at that size; claiming a huge one stops at the 32 MiB cap,
/// counted while decompressing.
#[test]
fn decision_c_deflate_bomb_that_lies_in_its_header() {
    let zeros = vec![0u8; usize::try_from(PACKAGE_MAX_FILE_BYTES).unwrap() + (8 << 20)];
    let manifest = Pkg::root("me.bomb", "1.0.0").manifest();
    let honest = raw_zip(
        &[
            file("module.toml", manifest.as_bytes()),
            file("renderer.wasm", EMPTY_COMPONENT),
            file("schema.json", SCHEMA.as_bytes()),
            file("assets/bomb.bin", &zeros),
        ],
        CompressionMethod::Deflated,
    );
    drop(zeros);
    assert!(
        honest.len() < 1 << 20,
        "the bomb is small: {}",
        honest.len()
    );

    // Every entry claims 1 KiB: module.toml etc. are below that, the bomb
    // is refused once it passes the declared size.
    let mut small = honest.clone();
    set_declared_size(&mut small, 1024);
    let diags = read_package(&small).unwrap_err();
    assert_eq!(codes(&diags), [E_PACKAGE], "{diags:#?}");

    // Every entry claims ~4 GiB (not the zip64 marker): only the counting
    // cap stops it.
    let mut huge = honest;
    set_declared_size(&mut huge, 0xFFFF_FF00);
    let diags = read_package(&huge).unwrap_err();
    assert_eq!(codes(&diags), [E_PACKAGE], "{diags:#?}");
    assert!(
        diags[0].message.contains("larger than 32 MiB"),
        "{diags:#?}"
    );
}

/// Decision C: the total cap, with small limits (the real one is 128 MiB).
#[test]
fn decision_c_total_cap_is_counted_across_files() {
    let limits = PackageLimits {
        max_files: 16,
        max_file_bytes: 600,
        max_total_bytes: 1000,
    };
    let manifest = Pkg::root("me.total", "1.0.0").manifest();
    assert!(manifest.len() < 400);
    let bytes = raw_zip(
        &[
            file("module.toml", manifest.as_bytes()),
            file("renderer.wasm", EMPTY_COMPONENT),
            file("schema.json", SCHEMA.as_bytes()),
            file("assets/a", &[1; 450]),
            file("assets/b", &[2; 450]),
        ],
        CompressionMethod::Deflated,
    );
    let diags = read_package_with(&bytes, &limits).unwrap_err();
    assert_one(&diags, E_PACKAGE, "the package is larger than 1000 bytes");
    assert_eq!(
        PackageLimits::DEFAULT.max_total_bytes,
        PACKAGE_MAX_TOTAL_BYTES
    );
}

/// Decision D and 04 M11: the package hash is the file's; the renderer's
/// hash must match the manifest.
#[test]
fn m11_renderer_hash_is_checked_and_package_hash_is_the_files() {
    let p = Pkg::root("me.hash", "1.0.0");
    let bytes = p.bytes();
    let pkg = read_package(&bytes).unwrap();
    assert_eq!(pkg.sha256(), sha256_hex(&bytes));
    assert_eq!(pkg.renderer(), Some(EMPTY_COMPONENT));
    let (sha, manifest) = read_manifest(&bytes).unwrap();
    assert_eq!(sha, pkg.sha256());
    assert_eq!(&manifest, pkg.manifest());

    // Another renderer.wasm than the manifest's hash.
    let mut files = p.files();
    files.insert(
        SafePath::parse("renderer.wasm").unwrap(),
        b"\0asm tampered".to_vec(),
    );
    let diags = read_package(&pack(&files).unwrap()).unwrap_err();
    assert_eq!(codes(&diags), [E_MODULE_HASH]);
    assert_eq!(diags[0].field.as_deref(), Some("renderer.sha256"));

    // `[renderer]` names a file the package lacks.
    files.remove(&SafePath::parse("renderer.wasm").unwrap());
    let diags = read_package(&pack(&files).unwrap()).unwrap_err();
    assert_one(&diags, E_PACKAGE, "isn't in the package");
}

#[test]
fn m8_files_the_manifest_names_must_exist() {
    let p = Pkg::root("me.files", "1.0.0").toml(
        "\n[editor]\nmode = \"custom\"\nscript = \"editor/x.js\"\neditor-api = 1\n\
         \n[[libraries]]\nname = \"l\"\nscript = \"lib/l.js\"\ncss = [\"lib/l.css\"]\n",
    );
    let diags = read_package(&p.bytes()).unwrap_err();
    let fields: Vec<_> = diags.iter().map(|d| d.field.as_deref().unwrap()).collect();
    assert_eq!(
        fields,
        [
            "editor.script",
            "libraries[0].script",
            "libraries[0].css[0]"
        ]
    );
    let full = p
        .file("editor/x.js", b"")
        .file("lib/l.js", b"")
        .file("lib/l.css", b"");
    assert!(read_package(&full.bytes()).is_ok());
}

/// 01 §2.8: `pack` is deterministic and round-trips.
#[test]
fn pack_is_deterministic_and_round_trips() {
    let p = Pkg::root("me.pack", "1.0.0")
        .file("assets/b.svg", b"<svg/>")
        .file("assets/a.png", &[7; 1000])
        .file("checks/probe.js", b"export default 1");
    let a = p.bytes();
    let b = p.bytes();
    assert_eq!(a, b);
    let pkg = read_package(&a).unwrap();
    assert_eq!(pkg.files(), &p.files());
    assert_eq!(pkg.probes().into_iter().collect::<Vec<_>>(), ["probe"]);
}

// --------------------------------------------------------------- install

/// Decision D: install stores the unchanged `.sitemod`; reinstalling the
/// same bytes is a no-op; other bytes for the same version are refused.
#[tokio::test]
async fn decision_d_install_stores_the_unchanged_package_once() {
    let mut e = env();
    let p = Pkg::root("me.recipe", "1.2.0");
    let first = e.install(&p).await.unwrap();
    assert_eq!(first.outcome, InstallOutcome::Installed);
    assert_eq!(first.entry.sha256, sha256_hex(&p.bytes()));
    assert_eq!(first.entry.source, ModuleSource::Package);
    let key = Key::parse("modules/me.recipe/1.2.0/package.sitemod").unwrap();
    let stored = e.store.get(&key).await.unwrap().unwrap();
    assert_eq!(&stored.body[..], &p.bytes()[..]);

    let again = e.install(&p).await.unwrap();
    assert_eq!(again.outcome, InstallOutcome::AlreadyInstalled);
    assert_eq!(again.entry, first.entry);

    // Same version, other bytes.
    let diags = refused(e.install(&p.file("assets/x.svg", b"<svg/>")).await);
    assert_eq!(codes(&diags), [E_MODULE_HASH]);
    assert!(diags[0].message.contains(&first.entry.sha256), "{diags:#?}");
    let after = e.store.get(&key).await.unwrap().unwrap();
    assert_eq!(after.body, stored.body);

    // A stale registry (rescan of an empty one) still finds the file:
    // identical bytes are a no-op, other bytes are refused.
    e.registry = Registry::new();
    let again = e.install(&p).await.unwrap();
    assert_eq!(again.outcome, InstallOutcome::AlreadyInstalled);
    e.registry = Registry::new();
    let diags = refused(e.install(&p.file("assets/y.svg", b"<svg/>")).await);
    assert_eq!(codes(&diags), [E_MODULE_HASH]);
}

/// 01 §2.3: several versions of one id side by side.
#[tokio::test]
async fn side_by_side_versions() {
    let mut e = env();
    e.install(&Pkg::root("me.recipe", "1.0.0")).await.unwrap();
    e.install(&Pkg::root("me.recipe", "1.1.0")).await.unwrap();
    e.install(&Pkg::root("me.recipe", "2.0.0")).await.unwrap();
    let versions: Vec<String> = e
        .registry
        .versions(&id("me.recipe"))
        .map(|x| x.version.to_string())
        .collect();
    assert_eq!(versions, ["1.0.0", "1.1.0", "2.0.0"]);
    assert!(e.rescan().await.is_empty());
    assert_eq!(e.registry.versions(&id("me.recipe")).count(), 3);
}

/// 04 M11, T4.8: a package can't claim a `core.*` id; only built-ins can.
#[tokio::test]
async fn m11_core_ids_are_refused_from_packages() {
    let mut e = env();
    let diags = refused(e.install(&Pkg::root("core.blog", "1.0.0")).await);
    assert_eq!(codes(&diags), ["E-MANIFEST-CORE-RESERVED"]);
    assert!(
        e.store
            .list(&Key::parse("modules").unwrap())
            .await
            .unwrap()
            .is_empty()
    );

    // A core package dropped into modules/ by hand is left out at scan.
    e.put_raw(&Pkg::root("core.blog", "1.0.0")).await;
    let diags = e.rescan().await;
    assert_eq!(codes(&diags), ["E-MANIFEST-CORE-RESERVED"]);
    assert_eq!(e.registry.entries().count(), 0);

    // Built-ins must be core.*, and are never stored.
    let builtin = e
        .install_bytes(
            Pkg::root("core.blog", "1.0.0").bytes(),
            ModuleSource::Builtin,
        )
        .await
        .unwrap();
    assert_eq!(builtin.entry.source, ModuleSource::Builtin);
    let diags = refused(
        e.install_bytes(Pkg::root("me.blog", "1.0.0").bytes(), ModuleSource::Builtin)
            .await,
    );
    assert_one(&diags, E_PACKAGE, "core.* id");
    let (entry, warnings) = e
        .registry
        .register_builtin(Pkg::root("core.feed", "1.0.0").bytes().into())
        .unwrap();
    assert!(warnings.is_empty());
    assert_eq!(entry.source, ModuleSource::Builtin);
    assert!(
        e.registry
            .register_builtin(Pkg::root("me.feed", "1.0.0").bytes().into())
            .is_err()
    );
    // Dev links are not packages.
    let diags = refused(
        e.install_bytes(Pkg::root("me.dev", "1.0.0").bytes(), ModuleSource::DevLink)
            .await,
    );
    assert_one(&diags, E_PACKAGE, "dev links");
}

/// 01 §2.1: the manifest checks run with the chain as context, and a root
/// module without a renderer is refused.
#[tokio::test]
async fn install_validates_the_manifest_with_the_chain() {
    let mut e = env();
    let mut no_renderer = Pkg::root("me.bare", "1.0.0");
    no_renderer.renderer = None;
    let diags = refused(e.install(&no_renderer).await);
    assert_eq!(codes(&diags), ["E-MANIFEST-RENDERER-MISSING"]);

    e.install(
        &Pkg::root("me.base", "1.0.0")
            .toml("\n[checks]\nadd = [\"base-check\"]\n")
            .file("checks/base-check.js", b""),
    )
    .await
    .unwrap();
    // Ancestor namespace and the ancestor's added check are known.
    let child = Pkg::child("me.kid", "1.0.0", "me.base", "^1").toml(
        "\n[header]\n\"base.x\" = { type = \"string\" }\n\n[checks]\nadd = [\"base-check\"]\n",
    );
    let diags = refused(e.install(&child.file("checks/base-check.js", b"")).await);
    assert_eq!(
        codes(&diags),
        ["E-MANIFEST-CHECK-DUPLICATE", "E-MANIFEST-HEADER-ANCESTOR"]
    );
    // Probes come from checks/.
    let probe =
        Pkg::child("me.kid", "1.0.0", "me.base", "^1").toml("\n[checks]\nadd = [\"kid-check\"]\n");
    let diags = refused(e.install(&probe).await);
    assert_eq!(codes(&diags), ["E-MANIFEST-CHECK-PROBE"]);
    let ok = e
        .install(&probe.file("checks/kid-check.js", b""))
        .await
        .unwrap();
    assert!(ok.warnings.is_empty());
}

/// 01 §2.1: `describe()` must equal `schema.json`.
#[tokio::test]
async fn describe_must_equal_schema_json() {
    let mut e = env();
    let p = Pkg::root("me.schema", "1.0.0");
    let other =
        |_: &Component, _: &Manifest| Ok::<_, Vec<Diagnostic>>(r#"{"fields":[1]}"#.to_owned());
    let r = install(
        &e.engine,
        &e.store,
        &mut e.registry,
        p.bytes().into(),
        ModuleSource::Package,
        &other,
    )
    .await;
    assert_one(&refused(r), E_MODULE_SCHEMA, "/fields/0");

    let failing = |_: &Component, _: &Manifest| {
        Err::<String, _>(vec![Diagnostic::error("E-MODULE-TRAP", "boom")])
    };
    let r = install(
        &e.engine,
        &e.store,
        &mut e.registry,
        p.bytes().into(),
        ModuleSource::Package,
        &failing,
    )
    .await;
    assert_eq!(codes(&refused(r)), ["E-MODULE-TRAP"]);

    let mut no_schema = p.clone();
    no_schema.schema = None;
    assert_one(
        &refused(e.install(&no_schema).await),
        E_MODULE_SCHEMA,
        "no schema.json",
    );

    // Key order and whitespace don't matter.
    let mut spaced = p.clone();
    spaced.schema = Some("{ \"fields\" : [ ] }\n".into());
    e.install(&spaced).await.unwrap();
    assert!(
        e.store
            .list(&Key::parse("modules").unwrap())
            .await
            .unwrap()
            .len()
            == 1
    );
}

/// 01 §4.2, 04 T4.7: the compiled component's actual imports must be a
/// subset of `capabilities.imports`; render-core's own interfaces and
/// WASI are refused even when every capability is declared.
#[tokio::test]
async fn t4_7_component_imports_are_checked_at_install() {
    let mut e = env();
    let mut p = Pkg::root("me.imp", "1.0.0");
    p.renderer = Some(component_importing(&[
        "site:module/types@0.1.0",
        "site:module/content@0.1.0",
    ]));
    let diags = refused(e.install(&p).await);
    assert_eq!(codes(&diags), ["E-MODULE-IMPORTS"]);
    assert!(
        diags[0].message.contains("doesn't list \"content\""),
        "{diags:#?}"
    );
    let ok = e
        .install(&p.toml("\n[capabilities]\nimports = [\"content\"]\n"))
        .await
        .unwrap();
    assert_eq!(ok.outcome, InstallOutcome::Installed);

    let all = "\n[capabilities]\nimports = [\"content\", \"site\", \"assets\", \"transclusion\", \
               \"diagnostics\", \"parent\"]\n";
    for (name, why) in [
        ("site:module/snapshot@0.1.0", "render-core"),
        ("site:module/build@0.1.0", "render-core"),
        ("wasi:io/streams@0.2.0", "WASI"),
        ("site:module/content@0.2.0", "0.1.x"),
    ] {
        let mut bad = Pkg::root("me.bad", "1.0.0").toml(all);
        bad.renderer = Some(component_importing(&[name]));
        let diags = refused(e.install(&bad).await);
        assert_eq!(codes(&diags), ["E-MODULE-IMPORTS"], "{name}");
        assert!(diags[0].message.contains(why), "{name}: {diags:#?}");
    }
}

/// 01 §2.1: a renderer that isn't a component is refused at install.
#[tokio::test]
async fn invalid_component_is_refused() {
    let mut e = env();
    let mut p = Pkg::root("me.broken", "1.0.0");
    p.renderer = Some(b"\0asm\x01\0\0\0".to_vec()); // a core module
    assert_one(&refused(e.install(&p).await), E_PACKAGE, "component");
}

/// The install future can run on a multi-threaded runtime.
#[test]
fn install_future_is_send() {
    fn assert_send<T: Send>(_: &T) {}
    let mut e = env();
    let fut = install(
        &e.engine,
        &e.store,
        &mut e.registry,
        Vec::<u8>::new().into(),
        ModuleSource::Package,
        &describe_ok,
    );
    assert_send(&fut);
}

// ----------------------------------------------- registry, load (M11)

/// Decision D: the scan reads every `package.sitemod` and nothing else,
/// and reports packages in the wrong folder.
#[tokio::test]
async fn decision_d_scan_reads_packages_only() {
    let mut e = env();
    e.install(&Pkg::root("me.a", "1.0.0")).await.unwrap();
    e.install(&Pkg::root("me.b", "0.3.0")).await.unwrap();
    let glue = Key::parse("modules/me.a/1.0.0/browser/glue.js").unwrap();
    e.store
        .put(&glue, b"x".to_vec().into(), Precondition::None)
        .await
        .unwrap();
    // me.c's package stored under me.d's folder.
    let wrong = package_key(&id("me.d"), &v("1.0.0")).unwrap();
    e.store
        .put(
            &wrong,
            Pkg::root("me.c", "1.0.0").bytes().into(),
            Precondition::None,
        )
        .await
        .unwrap();
    let broken = package_key(&id("me.e"), &v("1.0.0")).unwrap();
    e.store
        .put(&broken, b"junk".to_vec().into(), Precondition::None)
        .await
        .unwrap();

    let diags = e.rescan().await;
    assert_eq!(codes(&diags), [E_PACKAGE, E_PACKAGE], "{diags:#?}");
    assert!(
        diags[0]
            .message
            .contains("holds me.c 1.0.0, not me.d 1.0.0"),
        "{diags:#?}"
    );
    assert!(
        diags[1]
            .message
            .starts_with("modules/me.e/1.0.0/package.sitemod: "),
        "{diags:#?}"
    );
    let ids: Vec<String> = e.registry.entries().map(|x| x.label()).collect();
    assert_eq!(ids, ["me.a 1.0.0", "me.b 0.3.0"]);
}

/// 04 M11: the sha256 is re-checked at every load; a tampered or missing
/// package is `E-MODULE-HASH` and isn't used.
#[tokio::test]
async fn m11_sha256_is_rechecked_at_every_load() {
    let mut e = env();
    let p = Pkg::root("me.tamper", "1.0.0");
    e.install(&p).await.unwrap();
    let loaded = e
        .registry
        .load(&e.store, &id("me.tamper"), &v("1.0.0"))
        .await
        .unwrap();
    assert_eq!(loaded.renderer(), Some(EMPTY_COMPONENT));
    assert_eq!(loaded.manifest().module.id, id("me.tamper"));

    // Rewrite the stored file with another valid package of the same id.
    let key = package_key(&id("me.tamper"), &v("1.0.0")).unwrap();
    let tampered = p.file("assets/evil.svg", b"<svg onload=x>").bytes();
    e.store
        .put(&key, tampered.into(), Precondition::None)
        .await
        .unwrap();
    let diags = refused(
        e.registry
            .load(&e.store, &id("me.tamper"), &v("1.0.0"))
            .await,
    );
    assert_eq!(codes(&diags), [E_MODULE_HASH]);
    assert!(
        diags[0].message.contains("changed since it was installed"),
        "{diags:#?}"
    );

    e.store.delete(&key, Precondition::None).await.unwrap();
    let diags = refused(
        e.registry
            .load(&e.store, &id("me.tamper"), &v("1.0.0"))
            .await,
    );
    assert_one(&diags, E_MODULE_HASH, "missing");

    // Built-ins are re-hashed too, and load from memory.
    e.install_bytes(Pkg::root("core.x", "1.0.0").bytes(), ModuleSource::Builtin)
        .await
        .unwrap();
    assert!(
        e.registry
            .load(&e.store, &id("core.x"), &v("1.0.0"))
            .await
            .is_ok()
    );
    let diags = refused(e.registry.load(&e.store, &id("me.none"), &v("1.0.0")).await);
    assert_eq!(codes(&diags), [E_MODULE_CHAIN]);
}

// ---------------------------------------------------- parent chain (§2.4)

/// 01 §2.4: the chain, the highest matching version, and the lock's
/// version when it has one.
#[tokio::test]
async fn chain_resolves_highest_match_or_the_locked_version() {
    let mut e = env();
    for ver in ["1.0.0", "1.4.0", "2.0.0"] {
        e.install(&Pkg::root("me.base", ver)).await.unwrap();
    }
    e.install(&Pkg::child("me.kid", "1.0.0", "me.base", "^1"))
        .await
        .unwrap();
    let chain = e
        .registry
        .resolve_chain(&id("me.kid"), &v("1.0.0"), None)
        .unwrap();
    let labels: Vec<String> = chain.iter().map(|x| x.label()).collect();
    assert_eq!(labels, ["me.kid 1.0.0", "me.base 1.4.0"]);

    let base_100 = e.registry.get(&id("me.base"), &v("1.0.0")).unwrap().clone();
    let lock = sitelock::record(&ModulesLock::empty(), [&base_100]).unwrap();
    let chain = e
        .registry
        .resolve_chain(&id("me.kid"), &v("1.0.0"), Some(&lock))
        .unwrap();
    assert_eq!(chain[1].version, v("1.0.0"));

    // The lock pins a version outside the range.
    let base_200 = e.registry.get(&id("me.base"), &v("2.0.0")).unwrap().clone();
    let lock = sitelock::record(&ModulesLock::empty(), [&base_200]).unwrap();
    let diags = e
        .registry
        .resolve_chain(&id("me.kid"), &v("1.0.0"), Some(&lock))
        .unwrap_err();
    assert_one(&diags, E_MODULE_CHAIN, "the site lock uses me.base 2.0.0");
}

/// 01 §2.4: a missing parent, an unmet range.
#[tokio::test]
async fn chain_missing_parent_and_unmet_range() {
    let mut e = env();
    let diags = refused(
        e.install(&Pkg::child("me.kid", "1.0.0", "me.base", "^1"))
            .await,
    );
    assert_eq!(codes(&diags), [E_MODULE_CHAIN]);
    assert!(
        diags[0]
            .message
            .contains("me.base ^1, which isn't installed"),
        "{diags:#?}"
    );

    e.install(&Pkg::root("me.base", "2.1.0")).await.unwrap();
    let diags = refused(
        e.install(&Pkg::child("me.kid", "1.0.0", "me.base", "^1"))
            .await,
    );
    assert_one(&diags, E_MODULE_CHAIN, "but only 2.1.0 is installed");

    // Installed while the parent existed, then the parent went away.
    e.install(&Pkg::child("me.kid", "2.0.0", "me.base", "^2"))
        .await
        .unwrap();
    e.registry
        .uninstall(&e.store, &id("me.base"), &v("2.1.0"), &[])
        .await
        .unwrap();
    let diags = e
        .registry
        .resolve_chain(&id("me.kid"), &v("2.0.0"), None)
        .unwrap_err();
    assert_one(&diags, E_MODULE_CHAIN, "which isn't installed");
    // A lock row naming a version that isn't installed.
    let lock = ModulesLock::parse(&format!(
        "version = 1\n\n[[module]]\nid = \"me.base\"\nversion = \"2.1.0\"\nsha256 = \"{}\"\nsource = \"package\"\n",
        "a".repeat(64)
    ))
    .unwrap();
    let diags = e
        .registry
        .resolve_chain(&id("me.kid"), &v("2.0.0"), Some(&lock))
        .unwrap_err();
    assert_one(
        &diags,
        E_MODULE_CHAIN,
        "(from the site lock), which isn't installed",
    );
}

/// 01 §2.4: a cycle (only possible by hand, since install needs the
/// parent first).
#[tokio::test]
async fn chain_cycle_is_refused() {
    let mut e = env();
    e.put_raw(&Pkg::child("me.a", "1.0.0", "me.b", "^1")).await;
    e.put_raw(&Pkg::child("me.b", "1.0.0", "me.c", "^1")).await;
    e.put_raw(&Pkg::child("me.c", "1.0.0", "me.a", "^1")).await;
    assert!(e.rescan().await.is_empty());
    let diags = e
        .registry
        .resolve_chain(&id("me.a"), &v("1.0.0"), None)
        .unwrap_err();
    assert_eq!(codes(&diags), [E_MODULE_CHAIN]);
    assert!(
        diags[0]
            .message
            .contains("cycle: me.a 1.0.0 → me.b 1.0.0 → me.c 1.0.0 → me.a"),
        "{diags:#?}"
    );
}

/// 01 §2.4, §4.4: at most 8 modules in a chain, the module included.
#[tokio::test]
async fn chain_depth_nine_is_refused() {
    let mut e = env();
    e.install(&Pkg::root("me.d1", "1.0.0")).await.unwrap();
    for n in 2..=8 {
        let parent = format!("me.d{}", n - 1);
        e.install(&Pkg::child(&format!("me.d{n}"), "1.0.0", &parent, "^1"))
            .await
            .unwrap();
    }
    let chain = e
        .registry
        .resolve_chain(&id("me.d8"), &v("1.0.0"), None)
        .unwrap();
    assert_eq!(chain.len(), 8);

    let d9 = Pkg::child("me.d9", "1.0.0", "me.d8", "^1");
    let diags = refused(e.install(&d9).await);
    assert_eq!(codes(&diags), [E_MODULE_CHAIN]);
    assert!(
        diags[0].message.contains("longer than 8 modules"),
        "{diags:#?}"
    );

    // Also when it got into modules/ some other way.
    e.put_raw(&d9).await;
    assert!(e.rescan().await.is_empty());
    let diags = e
        .registry
        .resolve_chain(&id("me.d9"), &v("1.0.0"), None)
        .unwrap_err();
    assert_one(&diags, E_MODULE_CHAIN, "longer than 8 modules");
}

// ------------------------------------------------------- uninstall (§2.5)

/// 01 §2.5: refused while entries use the module, and for built-ins.
#[tokio::test]
async fn uninstall_is_refused_while_in_use() {
    let mut e = env();
    e.install(&Pkg::root("me.recipe", "1.0.0")).await.unwrap();
    let glue = Key::parse("modules/me.recipe/1.0.0/browser/glue.js").unwrap();
    e.store
        .put(&glue, b"x".to_vec().into(), Precondition::None)
        .await
        .unwrap();
    let users: [EntryLocation; 3] = [
        EntryPath::parse("recipes/soup").unwrap().into(),
        EntryPath::root().into(),
        EntryLocation::draft(&EntryId::parse("d1").unwrap()),
    ];
    let diags = refused(
        e.registry
            .uninstall(&e.store, &id("me.recipe"), &v("1.0.0"), &users)
            .await,
    );
    assert_eq!(codes(&diags), [E_MODULE_IN_USE]);
    assert!(
        diags[0].message.contains(
            "3 entries use it (_source/recipes/soup.md, _source/index.md, \
                 _source/_drafts/d1/entry.md)"
        ),
        "{diags:#?}"
    );
    assert!(e.registry.get(&id("me.recipe"), &v("1.0.0")).is_some());

    assert!(
        e.registry
            .uninstall(&e.store, &id("me.recipe"), &v("1.0.0"), &[])
            .await
            .unwrap()
    );
    assert!(e.registry.get(&id("me.recipe"), &v("1.0.0")).is_none());
    assert!(
        e.store
            .list(&Key::parse("modules").unwrap())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        !e.registry
            .uninstall(&e.store, &id("me.recipe"), &v("1.0.0"), &[])
            .await
            .unwrap()
    );

    e.install_bytes(Pkg::root("core.x", "1.0.0").bytes(), ModuleSource::Builtin)
        .await
        .unwrap();
    let diags = refused(
        e.registry
            .uninstall(&e.store, &id("core.x"), &v("1.0.0"), &[])
            .await,
    );
    assert_one(&diags, E_MODULE_IN_USE, "built into the editor");
}

// ----------------------------------------------------- site lock (D8, D9)

/// D8, 05 B20: record a chain, write, read back; built-in rows carry the
/// editor version; writes are optimistic.
#[tokio::test]
async fn d8_lock_round_trip() {
    let mut e = env();
    e.install_bytes(
        Pkg::root("core.base", "1.0.0").bytes(),
        ModuleSource::Builtin,
    )
    .await
    .unwrap();
    e.install(&Pkg::child("me.kid", "0.2.0", "core.base", "^1"))
        .await
        .unwrap();
    let chain = e
        .registry
        .resolve_chain(&id("me.kid"), &v("0.2.0"), None)
        .unwrap();
    let lock = sitelock::record(&ModulesLock::empty(), chain.iter().copied()).unwrap();
    let rows = lock.modules();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].id.as_str(), rows[0].source),
        ("core.base", LockSource::Builtin)
    );
    assert_eq!(rows[0].editor, Some(v(EDITOR_VERSION)));
    assert_eq!(
        (rows[1].id.as_str(), rows[1].source),
        ("me.kid", LockSource::Package)
    );
    assert_eq!(rows[1].editor, None);
    assert_eq!(rows[1].sha256, chain[0].sha256);

    let empty = sitelock::read_lock(&e.store).await.unwrap();
    assert_eq!((empty.lock, empty.etag), (ModulesLock::empty(), None));
    let tag = sitelock::write_lock(&e.store, &lock, None).await.unwrap();
    let back = sitelock::read_lock(&e.store).await.unwrap();
    assert_eq!(back.lock, lock);
    assert_eq!(back.etag.as_ref(), Some(&tag));
    let raw = e
        .store
        .get(&Key::parse(LOCK_KEY).unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&raw.body[..], lock.to_toml_string().as_bytes());

    // A second writer that read before the first wrote loses.
    assert!(matches!(
        sitelock::write_lock(&e.store, &lock, None).await,
        Err(ModuleError::Host(module_host::HostError::Store(
            store::Error::PreconditionFailed { .. }
        )))
    ));
    let newer = sitelock::write_lock(&e.store, &ModulesLock::empty(), Some(&tag))
        .await
        .unwrap();
    assert!(
        sitelock::write_lock(&e.store, &lock, Some(&tag))
            .await
            .is_err()
    );
    assert_ne!(newer, tag);

    // Recording a new version replaces the row (one version per id).
    e.install(&Pkg::child("me.kid", "0.3.0", "core.base", "^1"))
        .await
        .unwrap();
    let kid3 = e.registry.get(&id("me.kid"), &v("0.3.0")).unwrap();
    let lock = sitelock::record(&lock, [kid3]).unwrap();
    assert_eq!(lock.get(&id("me.kid")).unwrap().version, v("0.3.0"));
    assert_eq!(lock.modules().len(), 2);
}

/// 04 M11, T12.4: a lock that doesn't match the registry raises
/// `E-MODULE-LOCK` with the id, version, sha256 and source.
#[tokio::test]
async fn t12_4_lock_mismatch_shows_hash_and_source() {
    let mut e = env();
    e.install_bytes(
        Pkg::root("core.base", "1.0.0").bytes(),
        ModuleSource::Builtin,
    )
    .await
    .unwrap();
    e.install(&Pkg::root("me.recipe", "1.2.0")).await.unwrap();
    let all: Vec<_> = e.registry.entries().cloned().collect();
    let lock = sitelock::record(&ModulesLock::empty(), &all).unwrap();
    assert!(sitelock::check(&lock, &e.registry).is_empty());

    let other = "b".repeat(64);
    let text = lock
        .to_toml_string()
        .replace(&all[1].sha256, &other)
        .replace("1.0.0", "9.0.0");
    let changed = ModulesLock::parse(&format!(
        "{text}\n[[module]]\nid = \"me.gone\"\nversion = \"0.1.0\"\nsha256 = \"{}\"\nsource = \"package\"\n",
        "c".repeat(64)
    ))
    .unwrap();
    let diags = sitelock::check(&changed, &e.registry);
    assert_eq!(codes(&diags), [E_MODULE_LOCK, E_MODULE_LOCK, E_MODULE_LOCK]);
    assert!(diags.iter().all(|d| d.severity == Severity::Error));
    // core.base 9.0.0: not in this editor.
    assert!(
        diags[0]
            .message
            .contains("core.base 9.0.0 (builtin from editor"),
        "{diags:#?}"
    );
    assert!(diags[0].message.contains("doesn't include"), "{diags:#?}");
    // me.gone: missing, with its hash and source.
    assert!(
        diags[1].message.contains(&format!(
            "me.gone 0.1.0 (package, sha256 {})",
            "c".repeat(64)
        )),
        "{diags:#?}"
    );
    assert!(diags[1].message.contains("isn't installed"), "{diags:#?}");
    // me.recipe: installed with another hash; both hashes shown.
    assert!(
        diags[2]
            .message
            .contains(&format!("me.recipe 1.2.0 (package, sha256 {other})"))
    );
    assert!(
        diags[2]
            .message
            .contains(&format!("package with sha256 {}", all[1].sha256))
    );

    // A malformed lock file.
    e.store
        .put(
            &Key::parse(LOCK_KEY).unwrap(),
            b"version = 2\n".to_vec().into(),
            Precondition::None,
        )
        .await
        .unwrap();
    let diags = refused(sitelock::read_lock(&e.store).await);
    assert_eq!(codes(&diags), [E_MODULE_LOCK]);
}
