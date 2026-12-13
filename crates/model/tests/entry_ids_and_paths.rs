//! `EntryId` (A6a, spec §7.6), `EntryPath` (R4, DEC-15, D3) and `ModuleId`
//! (D1) tests.

// Tests may unwrap (.claude/rules/rust.md); helpers outside #[test] need this.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use model::{
    EntryId, EntryIdError, EntryPath, EntryPathError, ModuleId, ModuleIdError, ModuleRef,
    PathError, SafePath,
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
