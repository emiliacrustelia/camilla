//! The publish snapshot render-core loads (WIT `snapshot.load`; 01 §3.4,
//! §3.5, 02 §2.2; DEC-14 D9; snapshot version 1 with phase 13's asset
//! metadata).
//!
//! Entries are every entry file in `_source/`, drafts included: render-core
//! applies the publish profile, and only it parses entries. Other files
//! are listed with their metadata when they are media, by path otherwise.
//! Each locked module's manifest lists its media files as `module:`
//! assets (requirement M5).

use std::collections::BTreeSet;

use model::Diagnostic;
use serde_json::{Map, Value, json};

use crate::media::{self, MediaInfo};
use crate::workspace::{CONFIG_PATH, Inputs, LOCK_PATH, is_entry_file};

/// The snapshot as JSON bytes.
pub fn publish_snapshot(inputs: &Inputs) -> Result<Vec<u8>, Vec<Diagnostic>> {
    let snapshot = snapshot(inputs, "publish")?;
    serde_json::to_vec(&snapshot).map_err(|e| {
        vec![Diagnostic::error(
            crate::codes::E_BUILD_IO,
            format!("the snapshot can't be written: {e}"),
        )]
    })
}

/// The snapshot in the Editor profile, where drafts are visible (01 §6.2,
/// DEC-14 D9): what the editor service loads into its render-core and
/// serves at `/preview/snapshot` (phase 14 plan decision I). Like the
/// publish snapshot, it holds media metadata and never media bytes
/// (DEC-14 D6).
pub fn editor_snapshot(inputs: &Inputs) -> Result<Value, Vec<Diagnostic>> {
    snapshot(inputs, "editor")
}

/// One `files` item: a media file's metadata from its bytes, with their
/// sha256 (or, when `data` is `None` because the file is too large to
/// read, its type and `bytes`), any other file by path. The sha256 names
/// the medium in the preview (`/p/{cap}/media/<sha256>`, DEC-14 D6), and a
/// lossless metadata strip, which keeps size and dimensions, still changes
/// the item, so the write reaches the change feed (phase 14 decision 2).
pub fn file_item(path: &str, data: Option<&[u8]>, bytes: u64) -> Value {
    let info = match data {
        Some(d) => media::info(path, d),
        None => media::mime(path).map(|mime| MediaInfo {
            bytes,
            mime,
            size: None,
        }),
    };
    info.map_or_else(
        || Value::String(path.to_owned()),
        |i| described(path, &i, data),
    )
}

/// One `manifests` item: a locked module's manifest with its media assets
/// (requirement M5).
pub fn manifest_item(m: &crate::LockedModule) -> Option<Value> {
    let source = m.package.file(module_host::package::MANIFEST_FILE)?;
    // A package's manifest parsed as TOML when it was read, so it is UTF-8.
    let source = std::str::from_utf8(source).ok()?;
    let assets: Vec<Value> = m
        .package
        .files()
        .iter()
        .filter_map(|(p, d)| media::info(p.as_str(), d).map(|i| described(p.as_str(), &i, Some(d))))
        .collect();
    Some(json!({
        "id": m.id.as_str(),
        "version": m.version.to_string(),
        "source": source,
        "assets": assets,
    }))
}

fn snapshot(inputs: &Inputs, profile: &str) -> Result<Value, Vec<Diagnostic>> {
    let mut errors = Vec::new();
    let mut entries = Vec::new();
    let mut files = Vec::new();
    let paths: BTreeSet<&String> = inputs.files.keys().chain(inputs.oversized.keys()).collect();
    for path in paths {
        if is_entry_file(path) {
            match inputs.text(path) {
                Ok(Some(source)) => entries.push(json!({ "path": path, "source": source })),
                Ok(None) => {}
                Err(d) => errors.push(*d),
            }
        } else {
            // A file too large to read (04 M9) gets its type and size, no
            // picture size.
            let bytes = inputs.size(path).unwrap_or_default();
            files.push(file_item(path, inputs.file(path), bytes));
        }
    }
    let config = inputs.text(CONFIG_PATH).map_err(|d| vec![*d])?;
    let lock = inputs.text(LOCK_PATH).map_err(|d| vec![*d])?;
    let manifests: Vec<Value> = inputs.modules.values().filter_map(manifest_item).collect();
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(json!({
        "version": 1,
        "profile": profile,
        "entries": entries,
        "config": config,
        "lock": lock,
        "manifests": manifests,
        "files": files,
    }))
}

/// A file item with its metadata, and the sha256 of `data` when given.
fn described(path: &str, info: &MediaInfo, data: Option<&[u8]>) -> Value {
    let mut o = Map::new();
    o.insert("path".into(), json!(path));
    o.insert("bytes".into(), json!(info.bytes));
    o.insert("mime".into(), json!(info.mime));
    if let Some((w, h)) = info.size {
        o.insert("width".into(), json!(w));
        o.insert("height".into(), json!(h));
    }
    if let Some(d) = data {
        o.insert("sha256".into(), json!(crate::site::sha256_hex(d)));
    }
    Value::Object(o)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::collections::BTreeMap;
    use std::sync::Arc;

    use model::ModulesLock;
    use serde_json::Value;

    use super::*;

    fn inputs(files: &[(&str, &[u8])]) -> Inputs {
        Inputs {
            files: files
                .iter()
                .map(|(p, d)| ((*p).to_owned(), Arc::from(*d)))
                .collect(),
            oversized: BTreeMap::new(),
            lock: ModulesLock::empty(),
            modules: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }

    /// 01 §6.2, DEC-14 D6, D9 (phase 14 plan I): the Editor snapshot is the
    /// publish one with the editor profile: drafts go in (render-core keeps
    /// them visible there) and media appear as metadata, never bytes.
    #[test]
    fn i_editor_snapshot_has_the_editor_profile_and_no_media_bytes() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x04\0\0\0\x03\x08\x06\0\0\0";
        let i = inputs(&[
            ("_source/a.md", b"+++\nid = \"a\"\ndraft = true\n+++\n"),
            ("_source/fig.png", png),
        ]);
        let ed = editor_snapshot(&i).unwrap();
        assert_eq!(ed["profile"], "editor");
        assert_eq!(ed["entries"][0]["path"], "_source/a.md");
        assert_eq!(ed["files"][0]["bytes"], png.len());
        let publish: Value = serde_json::from_slice(&publish_snapshot(&i).unwrap()).unwrap();
        assert_eq!(publish["profile"], "publish");
        assert_eq!(publish["entries"], ed["entries"]);
        assert!(!ed.to_string().contains("IHDR"));
    }

    /// 01 §3.4, DEC-14 D9: entries go in as sources (render-core applies
    /// the publish profile), media with their metadata, others by path.
    #[test]
    fn d9_snapshot_lists_entries_media_and_files() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0, 4, 0, 0, 0, 3, 8, 6, 0, 0, 0, 0, 0, 0, 0]);
        let i = inputs(&[
            ("_source/_site/config.toml", b"url = \"x\""),
            ("_source/blog/a.md", b"+++\nid = \"a\"\n+++\n"),
            ("_source/blog/fig.png", &png),
            ("_source/blog/index.md", b"not an entry (D3)"),
            ("_source/notes.txt", b"n"),
        ]);
        let v: Value = serde_json::from_slice(&publish_snapshot(&i).unwrap()).unwrap();
        assert_eq!(v["version"], 1);
        assert_eq!(v["profile"], "publish");
        assert_eq!(v["config"], "url = \"x\"");
        assert_eq!(v["lock"], Value::Null);
        assert_eq!(v["entries"][0]["path"], "_source/blog/a.md");
        assert_eq!(v["entries"].as_array().unwrap().len(), 1);
        let files = v["files"].as_array().unwrap();
        assert_eq!(files[0], "_source/_site/config.toml");
        assert_eq!(
            files[1],
            serde_json::json!({"path": "_source/blog/fig.png", "bytes": 33,
                               "mime": "image/png", "width": 4, "height": 3,
                               "sha256": crate::site::sha256_hex(&png)})
        );
        assert_eq!(files[2], "_source/blog/index.md");
        assert_eq!(files[3], "_source/notes.txt");
    }

    /// DEC-14 D6 (phase 15; phase 14 decision 2): a medium read from its
    /// bytes carries their sha256, so the preview can name it and a
    /// same-size rewrite changes the item; a file too large to read has
    /// none.
    #[test]
    fn d6_file_items_carry_sha256() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x04\0\0\0\x03\x08\x06\0\0\0";
        let item = file_item("_source/fig.png", Some(png), png.len() as u64);
        assert_eq!(item["sha256"], crate::site::sha256_hex(png));
        let mut other = png.to_vec();
        // The interlace byte: neither the size nor the dimensions change.
        other[28] ^= 1;
        let changed = file_item("_source/fig.png", Some(&other), other.len() as u64);
        for k in ["bytes", "mime", "width", "height"] {
            assert_eq!(changed[k], item[k], "{k}");
        }
        assert_ne!(changed, item, "a same-size rewrite changes the item");
        let big = file_item("_source/fig.png", None, 1 << 40);
        assert_eq!(big["mime"], "image/png");
        assert_eq!(big.get("sha256"), None);
    }

    /// DEC-25 as amended by phase 15 decision C: the engine makes only
    /// publish and editor snapshots, never a `preview` one (which
    /// assembles drafts) and never one with a capability prefix.
    #[test]
    fn dec25_engine_makes_no_preview_snapshot() {
        let i = inputs(&[("_source/a.md", b"+++\nid = \"a\"\ndraft = true\n+++\n")]);
        let publish: Value = serde_json::from_slice(&publish_snapshot(&i).unwrap()).unwrap();
        let editor = editor_snapshot(&i).unwrap();
        for (v, profile) in [(&publish, "publish"), (&editor, "editor")] {
            assert_eq!(v["profile"], profile);
            assert_eq!(v.get("prefix"), None);
        }
    }

    #[test]
    fn d9_entry_that_isnt_utf8_fails_the_snapshot() {
        let i = inputs(&[("_source/a.md", b"\xff")]);
        let e = publish_snapshot(&i).unwrap_err();
        assert_eq!(e[0].code, crate::codes::E_SOURCE_FILE);
    }
}
