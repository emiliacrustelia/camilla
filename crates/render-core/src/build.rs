//! What the site build renders (WIT `build.entries`, `build.instance`;
//! 01 §2.2, §2.6, §3.5; A7, D9; 04 M12(a)): only render-core parses entry
//! files, so it tells the host which entries to build, with which module,
//! and the instance each module renders.
//!
//! - [`entries`]: every published entry, sorted by file, with its module
//!   and version as the site lock resolves them. **Fails closed** (04
//!   M12(a)): an entry whose envelope or header has an error, a published
//!   entry over a budget, one without an `id` (spec §7.6: the site layer
//!   requires it) or whose `id` another entry holds, and one whose module
//!   can't be resolved through the lock make the call return those
//!   diagnostics and no list. Drafts are absent by construction.
//! - [`instance`]: a published entry as `renderer.render` takes it: its ID,
//!   its logical path, its whole header as JSON (A7), and each part's text
//!   after L1 (spec §1.10: LF line ends, the `\:::` escape undone), in file
//!   order, which is the form `content.annotated` reads.
//!
//! `entries` answers from a publish snapshot only (`E-ASSEMBLY-PROFILE`);
//! `instance` from a publish or a preview one (phase 15: the preview
//! worker renders the open entry's page as the build does).

use model::Diagnostic;

use crate::assemble::{assembling, publish_only};
use crate::diag::{E_ENTRY_ID_DUP, E_SNAPSHOT, rc_error};
use crate::envelope;
use crate::index::SiteIndex;

/// A published entry has no `id`, which the site layer requires (spec
/// §7.6, 01 §5.1), so the build can't address it (phase 13).
pub const E_ENTRY_ID: &str = "E-ENTRY-ID";

/// A published entry the build renders (WIT `build.build-entry`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildEntry {
    /// Its ID.
    pub id: String,
    /// Its `_source/…` file.
    pub file: String,
    /// Its module's id, as the site lock resolves the header's `module`
    /// (`core.blog`).
    pub module: String,
    /// That module's version in the lock (`1.0.0`).
    pub version: String,
}

/// The instance a module renders (WIT `types.instance`; 01 §2.6, A7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// The entry's ID.
    pub id: String,
    /// Its logical path (`blog/on-margins`, `""` for the root).
    pub path: String,
    /// The whole header as a JSON object.
    pub header: String,
    /// Each part's name and L1 text, in file order.
    pub sections: Vec<(String, String)>,
}

/// `build.entries`: every published entry, sorted by file, or every reason
/// the build can't trust the list.
pub(crate) fn entries(index: &SiteIndex) -> Result<Vec<BuildEntry>, Vec<Diagnostic>> {
    publish_only(
        index,
        "the build's entries come only from a publish snapshot",
    )?;
    let mut all: Vec<_> = index.entries.values().collect();
    all.sort_by(|a, b| a.file.cmp(&b.file));
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for e in all {
        let at = |mut d: Diagnostic| {
            d.message = format!("{}: {}", e.file, d.message);
            if d.entry.is_none() {
                d.entry = e.header.as_ref().and_then(|h| h.id.clone());
            }
            d
        };
        let blocking: Vec<Diagnostic> = e.publish_blockers().cloned().map(at).collect();
        if !blocking.is_empty() {
            errors.extend(blocking);
            continue;
        }
        if e.is_draft() {
            continue;
        }
        let Some(id) = e.id() else {
            errors.push(at(rc_error(
                E_ENTRY_ID,
                "a published entry needs an `id`; the build can't address it without one",
            )
            .with_field("id")));
            continue;
        };
        if index.by_id_any(id).map(|k| k.file.as_str()) != Some(e.file.as_str()) {
            errors.push(at(rc_error(
                E_ENTRY_ID_DUP,
                format!("entry ID '{id}' is already used by another entry"),
            )
            .with_field("id")));
            continue;
        }
        match index.effective(e) {
            Ok(f) => out.push(BuildEntry {
                id: id.to_owned(),
                file: e.file.clone(),
                module: f.id.to_string(),
                version: f.version.to_string(),
            }),
            Err(d) => errors.push(at(*d)),
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

/// `build.instance`: the published entry with ID `id` as its module
/// renders it; `E-SNAPSHOT` for an ID no published entry holds. In a
/// preview snapshot every entry is in view, drafts included.
pub(crate) fn instance(index: &SiteIndex, id: &str) -> Result<Instance, Vec<Diagnostic>> {
    assembling(
        index,
        "instances are built only from a publish or preview snapshot",
    )?;
    let entry = index.by_id(id).ok_or_else(|| {
        vec![rc_error(
            E_SNAPSHOT,
            format!(
                "no published entry with ID '{}' is loaded",
                crate::truncate_id(id)
            ),
        )]
    })?;
    let env = envelope::parse(&entry.source);
    Ok(Instance {
        id: id.to_owned(),
        path: entry.path.as_str().to_owned(),
        header: entry
            .header_json
            .as_ref()
            .map_or_else(|| "{}".to_owned(), serde_json::Value::to_string),
        sections: env
            .parts
            .into_iter()
            .map(|p| (p.name.as_str().to_owned(), p.text))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ROOT: &str = "[module]\nid = \"t.root\"\nversion = \"1.2.0\"\nhost-api = \"^0.1\"\n\
        format = \"root/1\"\n[renderer]\nwasm = \"renderer.wasm\"\n\
        sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n";
    const CHILD: &str = "[module]\nid = \"t.kid\"\nversion = \"0.3.1\"\n\
        parent = { id = \"t.root\", version = \"^1.1\" }\nhost-api = \"^0.1\"\nformat = \"kid/1\"\n";

    fn lock() -> String {
        let mut s = String::from("version = 1\n");
        for (id, v) in [("t.kid", "0.3.1"), ("t.root", "1.2.0")] {
            s.push_str(&format!(
                "[[module]]\nid = \"{id}\"\nversion = \"{v}\"\nsha256 = \"{}\"\nsource = \"package\"\n",
                "0".repeat(64)
            ));
        }
        s
    }

    fn entry(front: &str) -> String {
        format!("+++\n{front}+++\n::: title\nT\n:::\n::: body\nB\n:::\n")
    }

    fn index(profile: &str, entries: &[(&str, String)]) -> SiteIndex {
        let entries: Vec<_> = entries
            .iter()
            .map(|(p, s)| json!({"path": p, "source": s}))
            .collect();
        let snap = json!({
            "version": 1, "profile": profile, "lock": lock(), "entries": entries,
            "manifests": [
                {"id": "t.root", "version": "1.2.0", "source": ROOT},
                {"id": "t.kid", "version": "0.3.1", "source": CHILD},
            ],
        });
        SiteIndex::load(&serde_json::to_vec(&snap).unwrap_or_default()).expect("loads")
    }

    fn codes(ds: &[Diagnostic]) -> Vec<&str> {
        ds.iter().map(|d| d.code.as_str()).collect()
    }

    /// D9, 04 M12(a): every published entry, sorted by file, with its
    /// module as the lock resolves it; drafts are absent.
    #[test]
    fn m12a_entries_leave_drafts_out() {
        let i = index(
            "publish",
            &[
                ("_source/z.md", entry("id = \"z\"\nmodule = \"t.root@1\"\n")),
                (
                    "_source/blog/a.md",
                    entry("id = \"a\"\nmodule = \"t.kid@0\"\n"),
                ),
                (
                    "_source/blog/d.md",
                    entry("id = \"d\"\nmodule = \"t.kid@0\"\ndraft = true\n"),
                ),
                (
                    "_source/blog/n.md",
                    entry("module = \"nope@1\"\ndraft = true\n"),
                ),
            ],
        );
        let got = entries(&i).expect("a list");
        assert_eq!(
            got,
            [
                BuildEntry {
                    id: "a".into(),
                    file: "_source/blog/a.md".into(),
                    module: "t.kid".into(),
                    version: "0.3.1".into(),
                },
                BuildEntry {
                    id: "z".into(),
                    file: "_source/z.md".into(),
                    module: "t.root".into(),
                    version: "1.2.0".into(),
                },
            ]
        );
    }

    /// 04 M12(a): the list fails closed: an entry whose module the lock
    /// can't resolve, one without an ID, one whose ID another holds, and
    /// a wrongly typed `draft` each give their error, and no list.
    #[test]
    fn m12a_entries_fail_closed() {
        let i = index(
            "publish",
            &[
                ("_source/a.md", entry("id = \"a\"\nmodule = \"t.gone@1\"\n")),
                ("_source/b.md", entry("module = \"t.root@1\"\n")),
                ("_source/c.md", entry("id = \"c\"\nmodule = \"t.root@1\"\n")),
                ("_source/d.md", entry("id = \"c\"\nmodule = \"t.root@1\"\n")),
                (
                    "_source/e.md",
                    entry("id = \"e\"\nmodule = \"t.root@1\"\ndraft = \"yes\"\n"),
                ),
                ("_source/f.md", entry("id = \"f\"\nmodule = \"t.root@2\"\n")),
            ],
        );
        let e = entries(&i).expect_err("fails closed");
        assert_eq!(
            codes(&e),
            [
                crate::index::E_ASSEMBLY_MODULE,
                E_ENTRY_ID,
                E_ENTRY_ID_DUP,
                model::header::E_HEADER_TYPE,
                crate::index::E_ASSEMBLY_MODULE,
            ]
        );
        assert!(
            e[0].message.starts_with("_source/a.md: "),
            "{}",
            e[0].message
        );
        assert_eq!(e[0].entry.as_ref().map(|i| i.as_str()), Some("a"));
        assert!(e[4].message.contains("another major"), "{}", e[4].message);
    }

    /// A7, 01 §2.6: the instance carries the ID, the logical path, the
    /// whole header dictionary (namespaces and unknown keys included) and
    /// each part's L1 text in file order.
    #[test]
    fn a7_instance_header_is_the_whole_dictionary() {
        let src = "+++\r\nid = \"a\"\r\nmodule = \"t.root@1\"\r\ntags = [\"x\"]\r\n\
                   \r\n[recipe]\r\nserves = 4\r\n+++\r\n::: title\r\nA *title*\r\n:::\r\n\
                   ::: body\r\nLine\r\n\\:::\r\n:::\r\n::: notes\r\n[^n]: N.\r\n:::\r\n";
        let i = index("publish", &[("_source/blog/a.md", src.to_owned())]);
        let inst = instance(&i, "a").expect("an instance");
        assert_eq!(inst.id, "a");
        assert_eq!(inst.path, "blog/a");
        let header: serde_json::Value = serde_json::from_str(&inst.header).expect("JSON");
        assert_eq!(header["tags"], json!(["x"]));
        assert_eq!(header["recipe"]["serves"], json!(4));
        assert_eq!(header["module"], json!("t.root@1"));
        assert_eq!(
            inst.sections,
            [
                ("title".to_owned(), "A *title*\n".to_owned()),
                ("body".to_owned(), "Line\n:::\n".to_owned()),
                ("notes".to_owned(), "[^n]: N.\n".to_owned()),
            ]
        );
    }

    /// D9, T4.7: no instance for a draft or an unknown ID (one message for
    /// both), and none outside a publish snapshot.
    #[test]
    fn d9_instance_of_a_draft_is_refused() {
        let entries = [
            ("_source/a.md", entry("id = \"a\"\nmodule = \"t.root@1\"\n")),
            (
                "_source/d.md",
                entry("id = \"d\"\nmodule = \"t.root@1\"\ndraft = true\n"),
            ),
        ];
        let i = index("publish", &entries);
        for id in ["d", "gone"] {
            let e = instance(&i, id).expect_err(id);
            assert_eq!(codes(&e), [E_SNAPSHOT]);
            assert!(
                e[0].message.contains("no published entry"),
                "{}",
                e[0].message
            );
        }
        let ed = index("editor", &entries);
        assert_eq!(
            codes(&instance(&ed, "a").expect_err("editor")),
            [crate::assemble::E_ASSEMBLY_PROFILE]
        );
        assert_eq!(
            codes(&entries_of(&ed)),
            [crate::assemble::E_ASSEMBLY_PROFILE]
        );
    }

    fn entries_of(i: &SiteIndex) -> Vec<Diagnostic> {
        entries(i).expect_err("refused")
    }
}
