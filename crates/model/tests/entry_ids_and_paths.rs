//! `EntryId` (A6a, spec §7.6), `EntryPath` (R4, DEC-15, D3) and `ModuleId`
//! (D1) tests.

// Tests may unwrap (.claude/rules/rust.md); helpers outside #[test] need this.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use model::{
    EntryId, EntryIdError, EntryLocation, EntryPath, EntryPathError, ModuleId, ModuleIdError,
    ModuleRef, PathError, SafePath, in_drafts_folder,
};
use proptest::prelude::*;

#[test]
fn a6a_entry_id_syntax() {
    for ok in [
        "01jfz3k2q8m4v7x9b2c5d8e1f0",
        "a",
        "0",
        "my-entry-1",
        &"a".repeat(64),
    ] {
        assert!(EntryId::parse(ok).is_ok(), "{ok}");
    }
    for bad in ["", "-a", "A", "a_b", "a.b", "é", "a b", &"a".repeat(65)] {
        assert!(
            matches!(EntryId::parse(bad), Err(EntryIdError::Syntax(_))),
            "{bad}"
        );
    }
}

#[test]
fn a6a_minted_ids_are_lowercase_ulids() {
    // Reference vector from the ULID spec's implementation: time 1469918176385
    // encodes as 01ARYZ6S41.
    let id = EntryId::from_ulid_parts(1_469_918_176_385, 0).unwrap();
    assert_eq!(id.as_str(), "01aryz6s410000000000000000");
    let id = EntryId::from_ulid_parts((1 << 48) - 1, (1 << 80) - 1).unwrap();
    assert_eq!(id.as_str(), "7zzzzzzzzzzzzzzzzzzzzzzzzz");
    assert!(EntryId::parse(id.as_str()).is_ok());
    assert_eq!(
        EntryId::from_ulid_parts(1 << 48, 0),
        Err(EntryIdError::UlidOutOfRange)
    );
    assert_eq!(
        EntryId::from_ulid_parts(0, 1 << 80),
        Err(EntryIdError::UlidOutOfRange)
    );
}

#[test]
fn r4_entry_path_maps_to_source_file() {
    let p = EntryPath::parse("blog/on-margins").unwrap();
    assert_eq!(p.source_file().as_str(), "_source/blog/on-margins.md");
    let root = EntryPath::parse("").unwrap();
    assert!(root.is_root());
    assert_eq!(root.source_file().as_str(), "_source/index.md");
}

#[test]
fn r4_source_file_maps_back() {
    let f = |s: &str| EntryPath::from_source_file(&SafePath::parse(s).unwrap());
    assert_eq!(f("_source/index.md").unwrap(), EntryPath::root());
    assert_eq!(f("_source/blog/x.md").unwrap().as_str(), "blog/x");
    assert!(matches!(
        f("_source/_site/config.toml"),
        Err(EntryPathError::NotEntryFile(_))
    ));
    assert!(matches!(
        f("_source/blog/fig-1.png"),
        Err(EntryPathError::NotEntryFile(_))
    ));
    assert!(matches!(
        f("site/blog/x.md"),
        Err(EntryPathError::NotEntryFile(_))
    ));
    assert!(matches!(
        f("_source/.md"),
        Err(EntryPathError::NotEntryFile(_))
    ));
    // `_source/blog/index.md` is not the entry `blog` (D3).
    assert!(matches!(
        f("_source/blog/index.md"),
        Err(EntryPathError::Reserved(_))
    ));
    assert!(matches!(
        f("_source/Blog.md"),
        Err(EntryPathError::Uppercase(_))
    ));
}

#[test]
fn d3_entry_path_accepts_letters_digits_dash_underscore() {
    for ok in [
        "blog/on-margins",
        "2026/12-notes",
        "a_b",
        "blog/_drafts",
        "\u{65e5}\u{672c}/\u{8a18}\u{4e8b}",
        "stra\u{df}e",
        "\u{915}\u{93f}\u{924}\u{93e}\u{92c}",
        "blog/shared",
        "indexes",
    ] {
        assert!(
            EntryPath::parse(ok).is_ok(),
            "{ok}: {:?}",
            EntryPath::parse(ok)
        );
    }
}

#[test]
fn d3_entry_path_refusals() {
    use EntryPathError as E;
    type Check = fn(&E) -> bool;
    let cases: &[(&str, Check)] = &[
        ("Blog", |e| matches!(e, E::Uppercase(_))),
        ("blog/\u{c9}t\u{e9}", |e| matches!(e, E::Uppercase(_))),
        ("_drafts", |e| matches!(e, E::LeadingUnderscore)),
        ("_site/config", |e| matches!(e, E::LeadingUnderscore)),
        ("blog/v1.2", |e| matches!(e, E::Character { ch: '.', .. })),
        ("blog/index.json", |e| {
            matches!(e, E::Character { ch: '.', .. })
        }),
        ("a b", |e| matches!(e, E::Character { ch: ' ', .. })),
        ("a#b", |e| matches!(e, E::Character { ch: '#', .. })),
        ("a%b", |e| matches!(e, E::Character { ch: '%', .. })),
        ("a'b", |e| matches!(e, E::Character { ch: '\'', .. })),
        ("index", |e| matches!(e, E::Reserved(_))),
        ("blog/index", |e| matches!(e, E::Reserved(_))),
        ("shared", |e| matches!(e, E::Reserved(_))),
        ("shared/x", |e| matches!(e, E::Reserved(_))),
        ("con", |e| matches!(e, E::Path(PathError::ReservedName(_)))),
        ("blog/../x", |e| matches!(e, E::Path(PathError::DotSegment))),
        ("blog/", |e| matches!(e, E::Path(PathError::EmptySegment))),
        ("/blog", |e| matches!(e, E::Path(PathError::Absolute))),
        ("cafe\u{301}", |e| matches!(e, E::Path(PathError::NotNfc))),
        ("\u{301}a", |e| matches!(e, E::Character { .. })),
    ];
    for (s, check) in cases {
        let err = EntryPath::parse(s).expect_err(s);
        assert!(check(&err), "{s:?} failed as {err:?}");
    }
    let long = "a".repeat(201);
    assert_eq!(EntryPath::parse(&long), Err(EntryPathError::TooLong));
    assert!(EntryPath::parse(&"a".repeat(200)).is_ok());
}

#[test]
fn d3_uniqueness_key_ignores_normalization_and_case() {
    let a = EntryPath::parse("\u{3c3}\u{3bf}\u{3c6}\u{3af}\u{3b1}").unwrap();
    let b = EntryPath::parse("blog/x").unwrap();
    assert_eq!(a.folded(), a.folded());
    assert_ne!(a.folded(), b.folded());
    // A case twin can't even be created as an entry path, but the fold key
    // is what a store compares against existing files.
    assert_eq!(model::fold("Blog/X"), b.folded());
}

#[test]
fn m8_entry_path_folded_is_case_folding() {
    // Both are valid entry paths (lowercase letters), but a case-insensitive
    // file system would treat them as one file (T5.3).
    let long_s = EntryPath::parse("\u{17f}tart").unwrap();
    let plain = EntryPath::parse("start").unwrap();
    assert_eq!(long_s.folded(), plain.folded());
    let final_sigma = EntryPath::parse("\u{3bb}\u{3bf}\u{3b3}\u{3bf}\u{3c2}").unwrap();
    let sigma = EntryPath::parse("\u{3bb}\u{3bf}\u{3b3}\u{3bf}\u{3c3}").unwrap();
    assert_eq!(final_sigma.folded(), sigma.folded());
    let beta = EntryPath::parse("\u{3d0}eta/x").unwrap();
    assert_eq!(
        beta.folded(),
        EntryPath::parse("\u{3b2}eta/x").unwrap().folded()
    );
}

fn segment() -> impl Strategy<Value = String> {
    prop::string::string_regex("[a-z0-9_\u{e9}\u{df}\u{65e5}-]{1,12}").unwrap()
}

proptest! {
    #[test]
    fn r4_entry_path_round_trips_through_its_source_file(
        segs in prop::collection::vec(segment(), 1..5)
    ) {
        let s = segs.join("/");
        if let Ok(p) = EntryPath::parse(&s) {
            prop_assert_eq!(EntryPath::from_source_file(&p.source_file()).unwrap(), p);
        }
    }
}

#[test]
fn d1_module_ids() {
    for ok in ["core.blog", "me.recipe", "a.b", "x-1.y-2"] {
        assert!(ModuleId::parse(ok).is_ok(), "{ok}");
    }
    for bad in [
        "core",
        "core.blog.x",
        "Core.blog",
        "1x.blog",
        "me.",
        ".blog",
        "me.re_cipe",
        "me.r\u{e9}",
    ] {
        assert!(
            matches!(ModuleId::parse(bad), Err(ModuleIdError::Syntax(_))),
            "{bad}"
        );
    }
    let long = format!("me.{}", "a".repeat(33));
    assert!(ModuleId::parse(&long).is_err());
    assert!(matches!(
        ModuleId::parse("me.tags"),
        Err(ModuleIdError::WellKnownName(_))
    ));
    let id = ModuleId::parse("me.recipe").unwrap();
    assert_eq!(
        (id.scope(), id.name(), id.namespace()),
        ("me", "recipe", "recipe")
    );
    assert!(ModuleId::parse("core.blog").unwrap().is_core());
    assert!(!id.is_core());
}

#[test]
fn d1_module_refs() {
    let r = ModuleRef::parse("core.blog@1").unwrap();
    assert_eq!((r.id.as_str(), r.major), ("core.blog", 1));
    assert_eq!(r.to_string(), "core.blog@1");
    assert!(ModuleRef::parse("core.blog@0").is_ok());
    for bad in [
        "core.blog",
        "core.blog@",
        "core.blog@01",
        "core.blog@1.2",
        "core.blog@^1",
        "!!!",
        "@1",
    ] {
        assert!(ModuleRef::parse(bad).is_err(), "{bad}");
    }
}

fn location(file: &str) -> Result<EntryLocation, EntryPathError> {
    EntryLocation::from_source_file(&SafePath::parse(file).unwrap())
}

/// DEC-35, 01 §5.1: a draft without an address is
/// `_source/_drafts/<id>/entry.md`, with its media beside it.
#[test]
fn dec35_draft_folder_is_a_location() {
    let id = EntryId::parse("01jfz3k2q8m4v7x9b2c5d8e1f0").unwrap();
    let d = location("_source/_drafts/01jfz3k2q8m4v7x9b2c5d8e1f0/entry.md").unwrap();
    assert_eq!(d, EntryLocation::draft(&id));
    assert_eq!(d.as_str(), "_drafts/01jfz3k2q8m4v7x9b2c5d8e1f0");
    assert!(d.in_drafts());
    assert_eq!(d.path(), None);
    assert_eq!(
        d.source_file().as_str(),
        "_source/_drafts/01jfz3k2q8m4v7x9b2c5d8e1f0/entry.md"
    );
    assert_eq!(
        d.media_folder(),
        "_source/_drafts/01jfz3k2q8m4v7x9b2c5d8e1f0"
    );

    for (file, key, folder) in [
        ("_source/index.md", "", "_source"),
        ("_source/about.md", "about", "_source"),
        ("_source/blog/2026/a.md", "blog/2026/a", "_source/blog/2026"),
    ] {
        let l = location(file).unwrap();
        assert_eq!(l.as_str(), key);
        assert!(!l.in_drafts());
        assert_eq!(l.path().unwrap().as_str(), key);
        assert_eq!(l.source_file().as_str(), file);
        assert_eq!(l.media_folder(), folder);
    }
}

/// DEC-35, 04 M8: only `<id>/entry.md` in the folder of drafts is an entry,
/// and nothing there is an address.
#[test]
fn dec35_only_entry_md_in_a_draft_folder_is_an_entry() {
    for bad in [
        "_source/_drafts/entry.md",
        "_source/_drafts/a.md",
        "_source/_drafts/a/other.md",
        "_source/_drafts/a/entry.txt",
        "_source/_drafts/a/b/entry.md",
        "_source/_drafts/A/entry.md",
        "_source/_drafts/a_b/entry.md",
        "_source/_site/a/entry.md",
        "site/_drafts/a/entry.md",
    ] {
        assert!(location(bad).is_err(), "{bad}");
    }
    assert!(EntryPath::parse("_drafts/a").is_err());
    assert!(
        EntryPath::from_source_file(&SafePath::parse("_source/_drafts/a/entry.md").unwrap())
            .is_err()
    );
}

/// 04 M12(a): the check that keeps the folder of drafts out of a commit
/// reads the path as a file system without case would.
#[test]
fn m12_drafts_folder_check_ignores_case() {
    for yes in [
        "_source/_drafts",
        "_source/_drafts/a/entry.md",
        "_source/_drafts/a/fig.png",
        "_source/_Drafts/a/fig.png",
        "_SOURCE/_DRAFTS/x",
    ] {
        assert!(in_drafts_folder(yes), "{yes}");
    }
    for no in [
        "_source/drafts/a.md",
        "_source/a/_drafts/x",
        "_source/_drafts2/x",
        "_drafts/x",
        "_source",
        "",
    ] {
        assert!(!in_drafts_folder(no), "{no}");
    }
}

/// D1, spec §7.6 (DEC-35): a module's name is its header table, so it can't
/// be a field the site layer reads.
#[test]
fn d1_module_named_aliases_refused() {
    assert!(matches!(
        ModuleId::parse("t.aliases"),
        Err(ModuleIdError::WellKnownName(n)) if n == "aliases"
    ));
    assert!(ModuleId::parse("t.alias").is_ok());
}

proptest! {
    /// DEC-35: a location and its file name map to each other.
    #[test]
    fn dec35_locations_round_trip(id in "[a-z0-9][a-z0-9-]{0,63}", path in "[a-z]{1,8}(/[a-z]{1,8}){0,3}") {
        let d = EntryLocation::draft(&EntryId::parse(&id).unwrap());
        prop_assert_eq!(EntryLocation::from_source_file(&d.source_file()).unwrap(), d.clone());
        prop_assert!(in_drafts_folder(d.source_file().as_str()));
        if let Ok(p) = EntryPath::parse(&path) {
            let l = EntryLocation::from(p.clone());
            prop_assert_eq!(l.source_file(), p.source_file());
            prop_assert_eq!(l.path(), Some(p));
        }
    }
}
