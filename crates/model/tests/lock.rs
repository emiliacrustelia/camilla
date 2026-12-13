//! The site lock, `_source/_site/modules.lock` (01 §2.2, DEC-14 D8, 05 B20,
//! 04 M11, decision D9): round trips and the row rules.

// Tests may unwrap (.claude/rules/rust.md); helpers outside #[test] need this.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use model::{LockError, LockRow, LockSource, ModuleId, ModulesLock};
use semver::Version;

const SHA_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

/// Rows deliberately out of id order.
fn sample() -> String {
    format!(
        r#"version = 1

[[module]]
id = "me.recipe"
version = "1.2.0"
sha256 = "{SHA_B}"
source = "package"

[[module]]
id = "core.blog"
version = "1.0.3"
sha256 = "{SHA_A}"
source = "builtin"
editor = "0.1.0"
"#
    )
}

fn id(s: &str) -> ModuleId {
    ModuleId::parse(s).unwrap()
}

fn lock_with_row(row: &str) -> String {
    format!("version = 1\n\n[[module]]\n{row}")
}

#[test]
fn d8_lock_round_trip_sorted_and_deterministic() {
    let lock = ModulesLock::parse(&sample()).unwrap();
    assert_eq!(lock.version(), 1);
    assert_eq!(lock.modules().len(), 2);
    let ids: Vec<&str> = lock.modules().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["core.blog", "me.recipe"], "rows are sorted by id");
    let blog = lock.get(&id("core.blog")).unwrap();
    assert_eq!(blog.source, LockSource::Builtin);
    assert_eq!(blog.editor, Some(Version::new(0, 1, 0)));
    assert_eq!(blog.version, Version::new(1, 0, 3));

    let text = lock.to_toml_string();
    assert_eq!(
        text,
        format!(
            "version = 1\n\n[[module]]\nid = \"core.blog\"\nversion = \"1.0.3\"\n\
             sha256 = \"{SHA_A}\"\nsource = \"builtin\"\neditor = \"0.1.0\"\n\n\
             [[module]]\nid = \"me.recipe\"\nversion = \"1.2.0\"\nsha256 = \"{SHA_B}\"\n\
             source = \"package\"\n"
        )
    );
    let back = ModulesLock::parse(&text).unwrap();
    assert_eq!(back.to_toml_string(), text, "writing is idempotent");
    assert_eq!(back, lock);
}

#[test]
fn d8_lock_round_trip_prerelease_and_build_metadata() {
    let lock = ModulesLock::from_rows(vec![LockRow {
        id: id("me.chart"),
        version: Version::parse("2.0.0-rc.1+build.7").unwrap(),
        sha256: SHA_A.to_owned(),
        source: LockSource::Package,
        editor: None,
    }])
    .unwrap();
    assert_eq!(ModulesLock::parse(&lock.to_toml_string()).unwrap(), lock);
}

#[test]
fn d8_empty_lock() {
    let lock = ModulesLock::parse("version = 1\n").unwrap();
    assert!(lock.modules().is_empty());
    assert_eq!(lock, ModulesLock::default());
    assert_eq!(lock.to_toml_string(), "version = 1\n");
}

#[test]
fn d8_lock_version_1_only() {
    assert_eq!(
        ModulesLock::parse("version = 2\n"),
        Err(LockError::Version(2))
    );
    assert!(matches!(ModulesLock::parse(""), Err(LockError::Syntax(_))));
}

#[test]
fn d8_lock_ids_unique() {
    let twice = format!(
        "{}\n[[module]]\nid = \"me.recipe\"\nversion = \"1.3.0\"\nsha256 = \"{SHA_A}\"\nsource = \"package\"\n",
        sample()
    );
    assert_eq!(
        ModulesLock::parse(&twice),
        Err(LockError::DuplicateId(id("me.recipe")))
    );
}

#[test]
fn m11_core_rows_builtin_only() {
    let row = format!(
        "id = \"core.blog\"\nversion = \"1.0.0\"\nsha256 = \"{SHA_A}\"\nsource = \"package\"\n"
    );
    assert_eq!(
        ModulesLock::parse(&lock_with_row(&row)),
        Err(LockError::CoreNotBuiltin(id("core.blog")))
    );
}

#[test]
fn b20_editor_iff_builtin() {
    let builtin_without = format!(
        "id = \"core.blog\"\nversion = \"1.0.0\"\nsha256 = \"{SHA_A}\"\nsource = \"builtin\"\n"
    );
    assert_eq!(
        ModulesLock::parse(&lock_with_row(&builtin_without)),
        Err(LockError::MissingEditor(id("core.blog")))
    );
    let package_with = format!(
        "id = \"me.x\"\nversion = \"1.0.0\"\nsha256 = \"{SHA_A}\"\nsource = \"package\"\neditor = \"0.1.0\"\n"
    );
    assert_eq!(
        ModulesLock::parse(&lock_with_row(&package_with)),
        Err(LockError::UnexpectedEditor(id("me.x")))
    );
}

#[test]
fn d9_builtin_rows_keep_sha256() {
    for bad in [
        &SHA_A[..63],
        &SHA_A.to_uppercase(),
        &format!("{SHA_A}0"),
        "…",
        "",
    ] {
        let row = format!(
            "id = \"core.blog\"\nversion = \"1.0.0\"\nsha256 = \"{bad}\"\nsource = \"builtin\"\neditor = \"0.1.0\"\n"
        );
        assert_eq!(
            ModulesLock::parse(&lock_with_row(&row)),
            Err(LockError::Sha256(id("core.blog"))),
            "{bad}"
        );
    }
    let missing =
        "id = \"core.blog\"\nversion = \"1.0.0\"\nsource = \"builtin\"\neditor = \"0.1.0\"\n";
    assert!(matches!(
        ModulesLock::parse(&lock_with_row(missing)),
        Err(LockError::Syntax(_))
    ));
}

#[test]
fn d9_dev_links_have_no_source() {
    let row = format!(
        "id = \"me.x\"\nversion = \"1.0.0\"\nsha256 = \"{SHA_A}\"\nsource = \"dev-link\"\n"
    );
    assert!(matches!(
        ModulesLock::parse(&lock_with_row(&row)),
        Err(LockError::Syntax(_))
    ));
}

#[test]
fn d8_lock_syntax_errors() {
    for src in [
        "version = 1\nextra = true\n".to_owned(),
        lock_with_row(&format!(
            "id = \"me.x\"\nversion = \"1.0\"\nsha256 = \"{SHA_A}\"\nsource = \"package\"\n"
        )),
        lock_with_row(&format!(
            "id = \"Me.X\"\nversion = \"1.0.0\"\nsha256 = \"{SHA_A}\"\nsource = \"package\"\n"
        )),
        lock_with_row(&format!(
            "id = \"me.x\"\nversion = \"1.0.0\"\nsha256 = \"{SHA_A}\"\nsource = \"package\"\nurl = \"x\"\n"
        )),
        "version = 1\nmodule = 3\n".to_owned(),
        "version = \"1\"\n".to_owned(),
    ] {
        assert!(
            matches!(ModulesLock::parse(&src), Err(LockError::Syntax(_))),
            "{src}"
        );
    }
}

#[test]
fn t12_4_builtin_rows_are_core_only() {
    let row = format!(
        "id = \"me.blog\"\nversion = \"1.0.0\"\nsha256 = \"{SHA_A}\"\nsource = \"builtin\"\neditor = \"0.1.0\"\n"
    );
    assert_eq!(
        ModulesLock::parse(&lock_with_row(&row)),
        Err(LockError::BuiltinNotCore(id("me.blog")))
    );
}

#[test]
fn t12_4_serde_deserialization_validates() {
    // Every way in runs the lock rules: toml::from_str can't skip them.
    let builtin_not_core = lock_with_row(&format!(
        "id = \"me.blog\"\nversion = \"1.0.0\"\nsha256 = \"{SHA_A}\"\nsource = \"builtin\"\neditor = \"0.1.0\"\n"
    ));
    let core_package = lock_with_row(&format!(
        "id = \"core.blog\"\nversion = \"1.0.0\"\nsha256 = \"{SHA_A}\"\nsource = \"package\"\n"
    ));
    let bad_hash = lock_with_row(
        "id = \"me.x\"\nversion = \"1.0.0\"\nsha256 = \"abc\"\nsource = \"package\"\n",
    );
    for src in [
        builtin_not_core,
        core_package,
        bad_hash,
        "version = 2\n".to_owned(),
        format!("{}{}", sample(), sample().replace("version = 1\n", "")),
    ] {
        let err = toml::from_str::<ModulesLock>(&src).expect_err(&src);
        assert!(err.to_string().contains("modules.lock"), "{err}");
    }
    let ok: ModulesLock = toml::from_str(&sample()).unwrap();
    assert_eq!(ok, ModulesLock::parse(&sample()).unwrap());
}

#[test]
fn t12_4_from_rows_validates() {
    let row = |name: &str, source: LockSource, editor: Option<&str>| LockRow {
        id: id(name),
        version: Version::new(1, 0, 0),
        sha256: SHA_A.to_owned(),
        source,
        editor: editor.map(|v| Version::parse(v).unwrap()),
    };
    assert_eq!(
        ModulesLock::from_rows(vec![row("me.blog", LockSource::Builtin, Some("0.1.0"))]),
        Err(LockError::BuiltinNotCore(id("me.blog")))
    );
    assert_eq!(
        ModulesLock::from_rows(vec![row("core.feed", LockSource::Package, None)]),
        Err(LockError::CoreNotBuiltin(id("core.feed")))
    );
    let lock = ModulesLock::from_rows(vec![
        row("me.x", LockSource::Package, None),
        row("core.feed", LockSource::Builtin, Some("0.1.0")),
    ])
    .unwrap();
    let ids: Vec<&str> = lock.modules().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["core.feed", "me.x"]);
}
