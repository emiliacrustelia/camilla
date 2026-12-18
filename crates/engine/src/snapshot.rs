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
        } else if let Some(data) = inputs.file(path) {
            files.push(match media::info(path, data) {
                Some(info) => described(path, &info),
                None => Value::String(path.clone()),
            });
        } else {
            // Too large to read (04 M9): its type and size, no picture size.
            let bytes = inputs.size(path).unwrap_or_default();
            files.push(match media::mime(path) {
                Some(mime) => described(
                    path,
                    &MediaInfo {
                        bytes,
                        mime,
                        size: None,
                    },
                ),
                None => Value::String(path.clone()),
            });
        }
    }
    let config = inputs.text(CONFIG_PATH).map_err(|d| vec![*d])?;
    let lock = inputs.text(LOCK_PATH).map_err(|d| vec![*d])?;
    let mut manifests = Vec::new();
    for m in inputs.modules.values() {
        let Some(source) = m.package.file(module_host::package::MANIFEST_FILE) else {
            continue; // a package always has one; read_package checks it
        };
        let Ok(source) = std::str::from_utf8(source) else {
            continue; // and it parsed as TOML, so it is UTF-8
        };
        let assets: Vec<Value> = m
            .package
            .files()
            .iter()
            .filter_map(|(p, d)| media::info(p.as_str(), d).map(|i| described(p.as_str(), &i)))
            .collect();
        manifests.push(json!({
            "id": m.id.as_str(),
            "version": m.version.to_string(),
            "source": source,
            "assets": assets,
        }));
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let snapshot = json!({
        "version": 1,
        "profile": "publish",
        "entries": entries,
        "config": config,
        "lock": lock,
        "manifests": manifests,
        "files": files,
    });
    serde_json::to_vec(&snapshot).map_err(|e| {
        vec![Diagnostic::error(
            crate::codes::E_BUILD_IO,
            format!("the snapshot can't be written: {e}"),
        )]
    })
}

/// A file item with its metadata.
fn described(path: &str, info: &MediaInfo) -> Value {
    let mut o = Map::new();
    o.insert("path".into(), json!(path));
    o.insert("bytes".into(), json!(info.bytes));
    o.insert("mime".into(), json!(info.mime));
    if let Some((w, h)) = info.size {
        o.insert("width".into(), json!(w));
        o.insert("height".into(), json!(h));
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
                               "mime": "image/png", "width": 4, "height": 3})
        );
        assert_eq!(files[2], "_source/blog/index.md");
        assert_eq!(files[3], "_source/notes.txt");
    }

    #[test]
    fn d9_entry_that_isnt_utf8_fails_the_snapshot() {
        let i = inputs(&[("_source/a.md", b"\xff")]);
        let e = publish_snapshot(&i).unwrap_err();
        assert_eq!(e[0].code, crate::codes::E_SOURCE_FILE);
    }
}
