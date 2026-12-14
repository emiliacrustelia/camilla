//! `.sitemod` packages: reading with the 04 M8 path rules and the size caps
//! of decision C, and a deterministic writer (01 §2.1, §2.8; phase 07
//! decisions C and D, approved 2026-12-14).
//!
//! Reading never extracts anything to disk: every entry is checked from the
//! central directory first (names, layout, links, encryption, compression),
//! and only then decompressed into memory, counting bytes as they come out.
//! Header sizes are never trusted, so a zip bomb stops at the cap
//! (04 M8, T4.2). Every problem is a [`Diagnostic`] with origin host; the
//! reader never panics on package input.
//!
//! The package's identity is the sha256 of the `.sitemod` file's bytes
//! (decision D); `[renderer] sha256` is checked against `renderer.wasm`
//! (04 M11).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Seek, Write};

use model::{Diagnostic, Manifest, SafePath};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, System, ZipArchive, ZipWriter};

use crate::HostError;
use crate::cache::sha256_hex;
use crate::codes::{E_MODULE_HASH, E_PACKAGE};
use crate::limits::{PACKAGE_MAX_FILE_BYTES, PACKAGE_MAX_FILES, PACKAGE_MAX_TOTAL_BYTES};

/// The manifest's path in a package (01 §2.1).
pub const MANIFEST_FILE: &str = "module.toml";
/// The renderer component's usual path (01 §2.1).
pub const RENDERER_FILE: &str = "renderer.wasm";
/// The field schema `describe()` wrote at pack time (01 §2.1).
pub const SCHEMA_FILE: &str = "schema.json";
/// The only files allowed at the top level (01 §2.1).
pub const TOP_LEVEL_FILES: [&str; 3] = [MANIFEST_FILE, RENDERER_FILE, SCHEMA_FILE];
/// The only folders allowed at the top level (01 §2.1).
pub const TOP_LEVEL_DIRS: [&str; 4] = ["editor", "lib", "checks", "assets"];
/// Added by the editor at install (transpiled glue); never shipped (01 §2.1).
pub const INSTALL_ONLY_DIR: &str = "browser";
/// The folder of in-page check probes, `checks/<id>.js` (P5b).
pub const CHECKS_DIR: &str = "checks";

/// The caps a package is read under (decision C). Only tests use other
/// values than [`PackageLimits::DEFAULT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackageLimits {
    /// Entries in the zip, folders included.
    pub max_files: usize,
    /// Uncompressed bytes of one file, counted while reading.
    pub max_file_bytes: u64,
    /// Uncompressed bytes of all files, counted while reading.
    pub max_total_bytes: u64,
}

impl PackageLimits {
    /// The approved caps: [`PACKAGE_MAX_FILES`], [`PACKAGE_MAX_FILE_BYTES`]
    /// and [`PACKAGE_MAX_TOTAL_BYTES`].
    pub const DEFAULT: Self = Self {
        max_files: PACKAGE_MAX_FILES,
        max_file_bytes: PACKAGE_MAX_FILE_BYTES,
        max_total_bytes: PACKAGE_MAX_TOTAL_BYTES,
    };
}

impl Default for PackageLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A package read into memory and checked (01 §2.1, 04 M8, M11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    sha256: String,
    manifest: Manifest,
    files: BTreeMap<SafePath, Vec<u8>>,
}

impl Package {
    /// The sha256 of the `.sitemod` bytes, 64 lowercase hex digits
    /// (decision D): the value the registry and the site lock record.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// The parsed `module.toml`.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Every file, by path (folders aren't listed).
    pub fn files(&self) -> &BTreeMap<SafePath, Vec<u8>> {
        &self.files
    }

    /// The file at `path`, if the package has it.
    pub fn file(&self, path: &str) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(p, _)| p.as_str() == path)
            .map(|(_, bytes)| bytes.as_slice())
    }

    /// The renderer component named by `[renderer] wasm`; `None` when the
    /// module inherits its parent's (01 §2.4). Its sha256 was checked when
    /// the package was read (04 M11).
    pub fn renderer(&self) -> Option<&[u8]> {
        let wasm = &self.manifest.renderer.as_ref()?.wasm;
        self.files.get(wasm).map(Vec::as_slice)
    }

    /// `schema.json`, if present.
    pub fn schema(&self) -> Option<&[u8]> {
        self.file(SCHEMA_FILE)
    }

    /// The check ids with a probe `checks/<id>.js` (P5b), for
    /// [`model::ValidationContext::probes`].
    pub fn probes(&self) -> BTreeSet<String> {
        self.files
            .keys()
            .filter_map(|p| p.as_str().strip_prefix("checks/"))
            .filter(|rest| !rest.contains('/'))
            .filter_map(|rest| rest.strip_suffix(".js"))
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

/// Reads and checks a whole package under [`PackageLimits::DEFAULT`]
/// (04 M8, M11; decisions C and D). See [`read_package_with`].
pub fn read_package(bytes: &[u8]) -> Result<Package, Vec<Diagnostic>> {
    read_package_with(bytes, &PackageLimits::DEFAULT)
}

/// Reads and checks a whole package:
///
/// 1. the entries pass [`check_entries`]'s rules (04 M8);
/// 2. every file is decompressed into memory, counting bytes as they come
///    out, so no file passes `max_file_bytes` and the package never passes
///    `max_total_bytes`, whatever the headers say (decision C);
/// 3. `module.toml` parses (`E-MANIFEST-SYNTAX`);
/// 4. the files the manifest names exist (`E-PACKAGE`), and
///    `[renderer] sha256` equals the sha256 of the renderer
///    (`E-MODULE-HASH`, 04 M11).
///
/// Manifest rules that need the parent chain are
/// [`crate::install`]'s job.
pub fn read_package_with(bytes: &[u8], limits: &PackageLimits) -> Result<Package, Vec<Diagnostic>> {
    let sha256 = sha256_hex(bytes);
    let mut archive = open(bytes)?;
    let entries = check_entries(&mut archive, limits)?;
    let mut files = BTreeMap::new();
    let mut total: u64 = 0;
    for entry in entries.iter().filter(|e| !e.is_dir) {
        let limit = limits
            .max_file_bytes
            .min(limits.max_total_bytes.saturating_sub(total));
        let data = read_capped(&mut archive, entry, limit)?;
        let Some(data) = data else {
            let message = if limit == limits.max_file_bytes {
                format!(
                    "the package entry {:?} is larger than {} uncompressed",
                    entry.name,
                    size(limits.max_file_bytes)
                )
            } else {
                format!(
                    "the package is larger than {} uncompressed",
                    size(limits.max_total_bytes)
                )
            };
            return Err(vec![Diagnostic::error(E_PACKAGE, message)]);
        };
        total = total.saturating_add(data.len() as u64);
        files.insert(entry.path.clone(), data);
    }
    let manifest = parse_manifest(files.get(&manifest_path()?).map(Vec::as_slice))?;
    check_manifest_files(&manifest, &files)?;
    Ok(Package {
        sha256,
        manifest,
        files,
    })
}

/// Reads only `module.toml` (with the entry checks and the caps) and
/// hashes the bytes: what the start-up scan needs (decision D). The
/// renderer's hash is checked when the module is loaded.
pub fn read_manifest(bytes: &[u8]) -> Result<(String, Manifest), Vec<Diagnostic>> {
    let limits = PackageLimits::DEFAULT;
    let sha256 = sha256_hex(bytes);
    let mut archive = open(bytes)?;
    let entries = check_entries(&mut archive, &limits)?;
    let manifest_path = manifest_path()?;
    let data = match entries
        .iter()
        .find(|e| !e.is_dir && e.path == manifest_path)
    {
        Some(entry) => match read_capped(&mut archive, entry, limits.max_file_bytes) {
            Ok(Some(data)) => Some(data),
            Ok(None) => {
                return Err(vec![Diagnostic::error(
                    E_PACKAGE,
                    format!(
                        "the package entry {MANIFEST_FILE:?} is larger than {} uncompressed",
                        size(limits.max_file_bytes)
                    ),
                )]);
            }
            Err(e) => return Err(e),
        },
        None => None,
    };
    Ok((sha256, parse_manifest(data.as_deref())?))
}

/// One entry that passed [`check_entries`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryInfo {
    /// The entry's index in the zip.
    pub index: usize,
    /// The name as stored (a folder keeps its trailing `/`).
    pub name: String,
    /// The validated path (without a folder's trailing `/`).
    pub path: SafePath,
    /// Whether the entry is a folder.
    pub is_dir: bool,
}

/// Checks every entry from the central directory, without decompressing
/// anything (04 M8, decision C). Refused, with one diagnostic per problem:
///
/// - more than `max_files` entries, or two entries with the same name;
/// - a name that isn't a [`SafePath`] (NFC, relative, no `..`, `\`, `:`,
///   `.git` or device names), or that differs from another only in case or
///   Unicode form, or a file that is also used as a folder;
/// - a name outside the 01 §2.1 layout: `module.toml`, `renderer.wasm`,
///   `schema.json`, `editor/`, `lib/`, `checks/`, `assets/`; `browser/` is
///   refused because the editor adds it at install;
/// - a symbolic link or another special file (the unix mode in the
///   external attributes), an encrypted entry, or a compression method
///   other than stored or deflate.
pub fn check_entries<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    limits: &PackageLimits,
) -> Result<Vec<EntryInfo>, Vec<Diagnostic>> {
    if archive.len() > limits.max_files {
        return Err(vec![Diagnostic::error(
            E_PACKAGE,
            format!(
                "the package has {} entries; at most {} are allowed",
                archive.len(),
                limits.max_files
            ),
        )]);
    }
    let mut diags = Vec::new();
    if archive.has_duplicate_names() {
        diags.push(Diagnostic::error(
            E_PACKAGE,
            "the package has two entries with the same name",
        ));
    }
    let metadata = archive.metadata();
    let mut entries = Vec::with_capacity(archive.len());
    let mut folded: BTreeMap<String, String> = BTreeMap::new();
    for index in 0..archive.len() {
        let entry = match metadata.entry(index) {
            Ok(entry) => entry,
            Err(e) => {
                diags.push(package_error(format!(
                    "the package entry #{index} can't be read: {e}"
                )));
                continue;
            }
        };
        let name = match entry.name() {
            Ok(name) => name.into_owned(),
            Err(e) => {
                diags.push(package_error(format!(
                    "the name of package entry #{index} can't be read: {e}"
                )));
                continue;
            }
        };
        let (bare, is_dir) = match name.strip_suffix('/') {
            Some(bare) => (bare, true),
            None => (name.as_str(), false),
        };
        let path = match SafePath::parse(bare) {
            Ok(path) => path,
            Err(e) => {
                diags.push(package_error(format!(
                    "the package entry {name:?} is refused: {e}"
                )));
                continue;
            }
        };
        if let Some(problem) = layout_problem(&path, is_dir) {
            diags.push(package_error(format!(
                "the package entry {name:?} is refused: {problem}"
            )));
            continue;
        }
        if let Some(problem) = file_type_problem(entry.external_attributes(), is_dir) {
            diags.push(package_error(format!(
                "the package entry {name:?} {problem}"
            )));
            continue;
        }
        if entry.encrypted() {
            diags.push(package_error(format!(
                "the package entry {name:?} is encrypted; packages can't be encrypted"
            )));
            continue;
        }
        let method = entry.compression();
        if !matches!(
            method,
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            diags.push(package_error(format!(
                "the package entry {name:?} uses the compression method {method}; \
                 only stored and deflate are allowed"
            )));
            continue;
        }
        if let Some(earlier) = folded.insert(path.folded(), name.clone()) {
            diags.push(package_error(format!(
                "the package entries {earlier:?} and {name:?} differ only in case or Unicode form"
            )));
            continue;
        }
        entries.push(EntryInfo {
            index,
            name,
            path,
            is_dir,
        });
    }
    let files: BTreeSet<String> = entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| e.path.folded())
        .collect();
    for entry in &entries {
        let mut ancestor = entry.path.parent();
        while let Some(dir) = ancestor {
            if files.contains(&dir.folded()) {
                diags.push(package_error(format!(
                    "the package entry {:?} is inside {:?}, which is a file",
                    entry.name,
                    dir.as_str()
                )));
                break;
            }
            ancestor = dir.parent();
        }
    }
    // Folders are case twins too, even when only the files in them are
    // entries (`assets/Icons/a.svg` and `assets/icons/b.svg`).
    let mut folders: BTreeMap<String, String> = BTreeMap::new();
    let mut reported = BTreeSet::new();
    for entry in &entries {
        let mut next = if entry.is_dir {
            Some(entry.path.clone())
        } else {
            entry.path.parent()
        };
        while let Some(dir) = next {
            let key = dir.folded();
            match folders.get(&key) {
                None => {
                    folders.insert(key, dir.as_str().to_owned());
                }
                Some(first) if first != dir.as_str() && reported.insert(key.clone()) => {
                    diags.push(package_error(format!(
                        "the package folders {first:?} and {:?} differ only in case or Unicode form",
                        dir.as_str()
                    )));
                }
                Some(_) => {}
            }
            next = dir.parent();
        }
    }
    if diags.is_empty() {
        Ok(entries)
    } else {
        Err(diags)
    }
}

/// The deterministic writer behind `module pack` (01 §2.8): entries sorted
/// by name, deflate, the zip epoch (1980-01-01) as every timestamp, mode
/// 0644, made by unix, and no extra fields. The same files always give the
/// same bytes, so the same sha256. It writes what it's given;
/// [`read_package`] is the check.
pub fn pack(files: &BTreeMap<SafePath, Vec<u8>>) -> Result<Vec<u8>, HostError> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(6))
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644)
        .system(System::Unix);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, data) in files {
        writer
            .start_file(path.as_str(), options)
            .map_err(|e| HostError::Internal(format!("pack {path}: {e}")))?;
        writer
            .write_all(data)
            .map_err(|e| HostError::Internal(format!("pack {path}: {e}")))?;
    }
    let out = writer
        .finish()
        .map_err(|e| HostError::Internal(format!("pack: {e}")))?;
    Ok(out.into_inner())
}

fn open(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>, Vec<Diagnostic>> {
    ZipArchive::new(Cursor::new(bytes)).map_err(|e| {
        vec![package_error(format!(
            "the package isn't a readable zip archive: {e}"
        ))]
    })
}

/// Decompresses one entry, counting bytes as they come out: `Ok(None)` if
/// it has more than `limit` bytes. At most `limit + 1` bytes are ever held.
fn read_capped<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    entry: &EntryInfo,
    limit: u64,
) -> Result<Option<Vec<u8>>, Vec<Diagnostic>> {
    let unreadable = |e: &dyn std::fmt::Display| {
        vec![package_error(format!(
            "the package entry {:?} can't be read: {e}",
            entry.name
        ))]
    };
    let mut file = archive.by_index(entry.index).map_err(|e| unreadable(&e))?;
    let mut data = Vec::new();
    let read = (&mut file)
        .take(limit.saturating_add(1))
        .read_to_end(&mut data)
        .map_err(|e| unreadable(&e))?;
    if read as u64 > limit {
        return Ok(None);
    }
    Ok(Some(data))
}

/// Why a path is outside the 01 §2.1 layout, if it is.
fn layout_problem(path: &SafePath, is_dir: bool) -> Option<String> {
    let mut segments = path.segments();
    let first = segments.next().unwrap_or_default();
    let nested = segments.next().is_some();
    if first == INSTALL_ONLY_DIR {
        return Some("browser/ is generated at install and is never shipped".into());
    }
    let ok = if TOP_LEVEL_DIRS.contains(&first) {
        nested || is_dir
    } else {
        !nested && !is_dir && TOP_LEVEL_FILES.contains(&first)
    };
    (!ok).then(|| {
        "it is outside the package layout (module.toml, renderer.wasm, schema.json, \
         editor/, lib/, checks/, assets/)"
            .into()
    })
}

/// The unix file type in a zip entry's external attributes (the high 16
/// bits). Only regular files, folders and "unspecified" are accepted, so
/// symbolic links can't reach the store (04 M8, T4.2).
fn file_type_problem(external_attributes: u32, is_dir: bool) -> Option<&'static str> {
    const S_IFMT: u32 = 0o170_000;
    const S_IFREG: u32 = 0o100_000;
    const S_IFDIR: u32 = 0o040_000;
    const S_IFLNK: u32 = 0o120_000;
    match ((external_attributes >> 16) & S_IFMT, is_dir) {
        (0, _) | (S_IFREG, false) | (S_IFDIR, true) => None,
        (S_IFLNK, _) => Some("is a symbolic link; packages can't contain links"),
        (S_IFDIR, false) => Some("is marked as a folder, but its name doesn't end with '/'"),
        _ => Some("is a special file; packages hold only files and folders"),
    }
}

fn manifest_path() -> Result<SafePath, Vec<Diagnostic>> {
    SafePath::parse(MANIFEST_FILE)
        .map_err(|e| vec![package_error(format!("internal: {MANIFEST_FILE}: {e}"))])
}

fn parse_manifest(data: Option<&[u8]>) -> Result<Manifest, Vec<Diagnostic>> {
    let Some(data) = data else {
        return Err(vec![package_error(format!(
            "the package has no {MANIFEST_FILE}"
        ))]);
    };
    let src = std::str::from_utf8(data)
        .map_err(|_| vec![package_error(format!("{MANIFEST_FILE} isn't UTF-8"))])?;
    Manifest::parse(src).map_err(|d| vec![d])
}

/// The files the manifest names must be in the package; the renderer's
/// sha256 must match (04 M11).
fn check_manifest_files(
    m: &Manifest,
    files: &BTreeMap<SafePath, Vec<u8>>,
) -> Result<(), Vec<Diagnostic>> {
    let mut diags = Vec::new();
    let mut need = |field: String, path: &SafePath| {
        if !files.contains_key(path) {
            diags.push(
                package_error(format!(
                    "{field} names {:?}, which isn't in the package",
                    path.as_str()
                ))
                .with_field(field),
            );
        }
    };
    if let Some(script) = m.editor.as_ref().and_then(|e| e.script.as_ref()) {
        need("editor.script".into(), script);
    }
    for (i, lib) in m.libraries.iter().enumerate() {
        need(format!("libraries[{i}].script"), &lib.script);
        for (j, css) in lib.css.iter().enumerate() {
            need(format!("libraries[{i}].css[{j}]"), css);
        }
    }
    if let Some(renderer) = &m.renderer {
        match files.get(&renderer.wasm) {
            None => need("renderer.wasm".into(), &renderer.wasm),
            Some(wasm) => {
                let actual = sha256_hex(wasm);
                if actual != renderer.sha256 {
                    diags.push(
                        Diagnostic::error(
                            E_MODULE_HASH,
                            format!(
                                "{} has sha256 {actual}, but [renderer] sha256 is {:?}",
                                renderer.wasm, renderer.sha256
                            ),
                        )
                        .with_field("renderer.sha256"),
                    );
                }
            }
        }
    }
    if diags.is_empty() { Ok(()) } else { Err(diags) }
}

fn package_error(message: String) -> Diagnostic {
    Diagnostic::error(E_PACKAGE, message)
}

/// `32 MiB` for whole mebibytes, else bytes.
fn size(bytes: u64) -> String {
    const MIB: u64 = 1 << 20;
    if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{bytes} bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(s: &str) -> SafePath {
        SafePath::parse(s).unwrap()
    }

    #[test]
    fn m8_layout_accepts_the_01_layout_only() {
        for (p, dir) in [
            ("module.toml", false),
            ("renderer.wasm", false),
            ("schema.json", false),
            ("editor", true),
            ("editor/x.js", false),
            ("lib/a/b.css", false),
            ("checks/probe.js", false),
            ("assets/icon.svg", false),
            ("assets/img", true),
        ] {
            assert_eq!(layout_problem(&path(p), dir), None, "{p}");
        }
        for (p, dir) in [
            ("module.toml", true),
            ("README.md", false),
            ("src/lib.rs", false),
            ("editor", false),
            ("module.toml/x", false),
            ("Module.toml", false),
            ("browser/glue.js", false),
            ("browser", true),
        ] {
            assert!(layout_problem(&path(p), dir).is_some(), "{p}");
        }
        assert!(
            layout_problem(&path("browser/x.js"), false)
                .unwrap()
                .contains("generated at install")
        );
    }

    #[test]
    fn m8_file_types_from_external_attributes() {
        assert_eq!(file_type_problem(0, false), None);
        assert_eq!(file_type_problem(0o100_644 << 16, false), None);
        assert_eq!(file_type_problem(0o040_755 << 16, true), None);
        assert!(
            file_type_problem(0o120_777 << 16, false)
                .unwrap()
                .contains("symbolic link")
        );
        assert!(file_type_problem(0o040_755 << 16, false).is_some());
        // Socket, FIFO, block and character devices.
        for ty in [0o140_000, 0o010_000, 0o060_000, 0o020_000] {
            assert!(file_type_problem(ty << 16, false).is_some(), "{ty:o}");
        }
    }

    #[test]
    fn decision_c_sizes_read_in_mib() {
        assert_eq!(size(32 << 20), "32 MiB");
        assert_eq!(size(100), "100 bytes");
        assert_eq!(size((1 << 20) + 1), "1048577 bytes");
    }

    #[test]
    fn p5b_probes_are_direct_children_of_checks() {
        let mut files = BTreeMap::new();
        for p in [
            "checks/a.js",
            "checks/b.js",
            "checks/sub/c.js",
            "checks/d.txt",
            "lib/e.js",
        ] {
            files.insert(path(p), Vec::new());
        }
        let pkg = Package {
            sha256: String::new(),
            manifest: Manifest::parse(
                "[module]\nid = \"me.x\"\nversion = \"1.0.0\"\nhost-api = \"^0.1\"\nformat = \"x/1\"\n",
            )
            .unwrap(),
            files,
        };
        let probes: Vec<String> = pkg.probes().into_iter().collect();
        assert_eq!(probes, ["a", "b"]);
    }
}
