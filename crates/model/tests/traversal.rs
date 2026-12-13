//! 04 M8 verification for `SafePath`: the traversal corpus, one test per class.

// Tests may unwrap (.claude/rules/rust.md); helpers outside #[test] need this.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "corpus/traversal.rs"]
mod corpus;

use model::SafePath;

fn assert_class(class: &str) {
    let cases: Vec<String> = corpus::refused()
        .into_iter()
        .filter(|(c, _)| *c == class)
        .map(|(_, s)| s)
        .collect();
    assert!(!cases.is_empty(), "no corpus cases for class {class}");
    for s in cases {
        let err = SafePath::parse(&s).expect_err(&format!("{s:?} was accepted"));
        assert_eq!(err.class(), class, "{s:?} failed as {err}");
    }
}

#[test]
fn m8_corpus_has_at_least_40_cases() {
    assert!(corpus::refused().len() >= 40);
}

#[test]
fn m8_corpus_covers_every_class() {
    for class in corpus::CLASSES {
        assert!(
            corpus::refused().iter().any(|(c, _)| c == class),
            "class {class} has no cases"
        );
    }
    for (class, s) in corpus::refused() {
        assert!(
            corpus::CLASSES.contains(&class),
            "{s:?}: unknown class {class}"
        );
    }
}

#[test]
fn m8_every_case_is_refused() {
    for (_, s) in corpus::refused() {
        assert!(SafePath::parse(&s).is_err(), "{s:?} was accepted");
    }
}

#[test]
fn m8_near_misses_are_accepted() {
    for s in corpus::ACCEPTED {
        assert!(
            SafePath::parse(s).is_ok(),
            "{s:?}: {:?}",
            SafePath::parse(s)
        );
    }
}

#[test]
fn m8_class_empty() {
    assert_class("empty");
}

#[test]
fn m8_class_too_long() {
    assert_class("too-long");
}

#[test]
fn m8_class_not_nfc() {
    assert_class("not-nfc");
}

#[test]
fn m8_class_absolute_and_unc() {
    assert_class("absolute");
}

#[test]
fn m8_class_drive_letters_and_streams() {
    assert_class("colon");
}

#[test]
fn m8_class_backslash() {
    assert_class("backslash");
}

#[test]
fn m8_class_empty_segment() {
    assert_class("empty-segment");
}

#[test]
fn m8_class_dot_segments() {
    assert_class("dot-segment");
}

#[test]
fn m8_class_control_chars() {
    assert_class("control-char");
}

#[test]
fn m8_class_windows_forbidden_chars() {
    assert_class("forbidden-char");
}

#[test]
fn m8_class_invisible_chars() {
    assert_class("ignorable-char");
}

#[test]
fn m8_class_git_dir_any_spelling() {
    assert_class("git-dir");
}

#[test]
fn m8_class_reserved_device_names() {
    assert_class("reserved-name");
}

#[test]
fn m8_class_trailing_dot_or_space() {
    assert_class("trailing-dot-or-space");
}

#[test]
fn m8_serde_refuses_bad_paths() {
    let ok: Result<SafePath, _> = toml::Value::String("a/b".into()).try_into();
    assert!(ok.is_ok());
    let bad: Result<SafePath, _> = toml::Value::String("../x".into()).try_into();
    assert!(bad.is_err());
}
