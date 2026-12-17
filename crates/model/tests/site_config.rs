//! The site configuration, `_source/_site/config.toml` (01 §5.1, B4, A5,
//! decision D10).

// Tests may unwrap (.claude/rules/rust.md); helpers outside #[test] need this.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use model::site_config::{ContributionRef, SlotOverrides};
use model::{CitationStyle, LangTag, ModuleId, SiteConfig, SiteConfigError, SiteUrl};

const FULL: &str = r#"
url = "https://example.org/"
title = "Example"
lang = "en-GB"
citation-style = "chicago"
default-image = "media/cover.png"

[slots]
order = { header = ["core.feed/subscribe"] }
"#;

fn cref(module: &str, name: &str) -> ContributionRef {
    ContributionRef {
        module: ModuleId::parse(module).unwrap(),
        name: name.to_owned(),
    }
}

/// `config()` with `[slots]` holding `body`.
fn with_slots(body: &str) -> Result<SiteConfig, SiteConfigError> {
    SiteConfig::parse(&config(
        "https://example.org/",
        "en",
        &format!("[slots]\n{body}\n"),
    ))
}

fn config(url: &str, lang: &str, extra: &str) -> String {
    format!("url = '{url}'\ntitle = \"T\"\nlang = '{lang}'\ncitation-style = \"apa\"\n{extra}")
}

#[test]
fn d10_full_config() {
    let c = SiteConfig::parse(FULL).unwrap();
    assert_eq!(c.url.as_str(), "https://example.org/");
    assert_eq!(c.title, "Example");
    assert_eq!(c.lang.as_str(), "en-GB");
    assert_eq!(c.citation_style, CitationStyle::Chicago);
    assert_eq!(
        c.default_image.as_ref().map(|p| p.as_str()),
        Some("media/cover.png")
    );
    assert_eq!(
        c.slots.order.get("header"),
        Some(&vec![cref("core.feed", "subscribe")]),
        "[slots] is typed (A5, phase 12 decision F)"
    );
}

#[test]
fn d10_minimal_config() {
    let c = SiteConfig::parse(&config("https://example.org/", "en", "")).unwrap();
    assert_eq!(c.citation_style, CitationStyle::Apa);
    assert!(c.default_image.is_none() && c.slots.is_empty());
}

/// A5 (phase 12 decision F): `hide`, `move` and `order` parse into typed
/// contribution identities and slot names, lists in the author's order.
#[test]
fn a5_slots_override_parses() {
    let c = with_slots(
        "hide = [\"t.contrib/feed\", \"core.feed/subscribe\"]\n\
         move = { \"t.contrib/feed\" = \"footer\", \"t.other/x-1\" = \"entry-header\" }\n\
         order = { header = [\"t.contrib/me\", \"t.contrib/feed\"], footer = [] }",
    )
    .unwrap();
    let want = SlotOverrides {
        hide: vec![cref("t.contrib", "feed"), cref("core.feed", "subscribe")],
        moves: [
            (cref("t.contrib", "feed"), "footer".to_owned()),
            (cref("t.other", "x-1"), "entry-header".to_owned()),
        ]
        .into(),
        order: [
            (
                "header".to_owned(),
                vec![cref("t.contrib", "me"), cref("t.contrib", "feed")],
            ),
            ("footer".to_owned(), vec![]),
        ]
        .into(),
    };
    assert_eq!(c.slots, want);
    assert!(!c.slots.is_empty());
    assert_eq!(cref("t.contrib", "feed").to_string(), "t.contrib/feed");
}

/// A5 (decision F): an absent or empty `[slots]`, or one with empty lists,
/// is the default: no overrides.
#[test]
fn a5_slots_override_empty_is_default() {
    for body in ["", "hide = []", "move = {}\norder = {}"] {
        let c = with_slots(body).unwrap();
        assert_eq!(c.slots, SlotOverrides::default(), "{body:?}");
        assert!(c.slots.is_empty());
    }
}

/// A5 (decision F): an unknown key under `[slots]`, or a value of the
/// wrong shape, is a syntax error, as elsewhere in the config.
#[test]
fn a5_slots_override_unknown_key_refused() {
    for body in [
        "header = [\"core.feed/subscribe\"]",
        "hidden = [\"t.contrib/feed\"]",
        "[slots.extra]\nn = 1",
        "hide = \"t.contrib/feed\"",
        "move = { \"t.contrib/feed\" = [\"footer\"] }",
        "order = { header = \"t.contrib/me\" }",
        "move = [\"t.contrib/feed\"]",
    ] {
        assert!(
            matches!(with_slots(body), Err(SiteConfigError::Syntax(_))),
            "{body:?}: {:?}",
            with_slots(body)
        );
    }
}

/// A5 (decision F): every contribution is `<module-id>/<name>`, with a
/// valid module id and a contribution name by the manifest rule (DEC-20
/// D8), in `hide`, the keys of `move` and the lists of `order`.
#[test]
fn a5_slots_override_malformed_identity_refused() {
    for bad in [
        "",
        "feed",
        "t.contrib",
        "t.contrib/",
        "/feed",
        "t/feed",
        "T.contrib/feed",
        "t.contrib/Feed",
        "t.contrib/1feed",
        "t.contrib/feed_x",
        "t.contrib/feed/x",
        "t.contrib//feed",
        "t.contrib/ feed",
        "core.draft/feed",
    ] {
        for (body, field) in [
            (format!("hide = [\"{bad}\"]"), "hide"),
            (format!("move = {{ \"{bad}\" = \"footer\" }}"), "move"),
            (
                format!("order = {{ header = [\"{bad}\"] }}"),
                "order.header",
            ),
        ] {
            assert_eq!(
                with_slots(&body),
                Err(SiteConfigError::SlotsContribution {
                    field: field.to_owned(),
                    value: bad.to_owned(),
                }),
                "{body}"
            );
        }
    }
    let long = "a".repeat(65);
    assert!(matches!(
        with_slots(&format!("hide = [\"t.contrib/{long}\"]")),
        Err(SiteConfigError::SlotsContribution { .. })
    ));
    assert!(with_slots(&format!("hide = [\"t.contrib/{}\"]", &long[1..])).is_ok());
}

/// A5 (decision F): slot names, the values of `move` and the keys of
/// `order`, are `[a-z][a-z0-9-]{0,63}`.
#[test]
fn a5_slots_override_malformed_slot_refused() {
    for bad in ["", "Header", "head links", "head_links", "-x", "1x", "x/y"] {
        assert_eq!(
            with_slots(&format!("move = {{ \"t.c/a\" = \"{bad}\" }}")),
            Err(SiteConfigError::SlotsSlot {
                field: "move.\"t.c/a\"".to_owned(),
                value: bad.to_owned(),
            }),
            "{bad:?}"
        );
        assert_eq!(
            with_slots(&format!("order = {{ \"{bad}\" = [\"t.c/a\"] }}")),
            Err(SiteConfigError::SlotsSlot {
                field: "order".to_owned(),
                value: bad.to_owned(),
            }),
            "{bad:?}"
        );
    }
    for ok in [
        "head-links",
        "header",
        "after-entry",
        "footer",
        "entry-header",
    ] {
        assert!(
            with_slots(&format!("move = {{ \"t.c/a\" = \"{ok}\" }}")).is_ok(),
            "{ok}"
        );
    }
}

/// A5 (decision F): `hide` and each `order` list name a contribution at
/// most once.
#[test]
fn a5_slots_override_duplicate_refused() {
    assert_eq!(
        with_slots("hide = [\"t.c/a\", \"t.c/b\", \"t.c/a\"]"),
        Err(SiteConfigError::SlotsDuplicate {
            field: "hide".to_owned(),
            value: "t.c/a".to_owned(),
        })
    );
    assert_eq!(
        with_slots("order = { footer = [\"t.c/a\", \"t.c/a\"] }"),
        Err(SiteConfigError::SlotsDuplicate {
            field: "order.footer".to_owned(),
            value: "t.c/a".to_owned(),
        })
    );
    // One contribution may be listed in two slots' orders, and both hidden
    // and moved: each list is checked on its own.
    assert!(
        with_slots(
            "hide = [\"t.c/a\"]\nmove = { \"t.c/a\" = \"footer\" }\n\
             order = { header = [\"t.c/a\"], footer = [\"t.c/a\"] }"
        )
        .is_ok()
    );
    // TOML itself refuses a key twice in `move`.
    assert!(matches!(
        with_slots("move = { \"t.c/a\" = \"footer\", \"t.c/a\" = \"header\" }"),
        Err(SiteConfigError::Syntax(_))
    ));
}

#[test]
fn d10_url_rules() {
    for ok in [
        "https://example.org/",
        "https://login.github.io/repo/",
        "https://example.org:8443/a/b/",
        "https://xn--bcher-kva.example/",
    ] {
        assert!(SiteUrl::parse(ok).is_ok(), "{ok}");
        assert!(SiteConfig::parse(&config(ok, "en", "")).is_ok(), "{ok}");
    }
    for bad in [
        "http://example.org/",
        "HTTPS://example.org/",
        "ftp://example.org/",
        "example.org/",
        "https://example.org",
        "https://example.org/repo",
        "https:///",
        "https://example.org/?a=1",
        "https://example.org/#top",
        "https://user@example.org/",
        "https://exa mple.org/",
        "https://example.org/a b/",
        "https://example.org\\x/",
        "https://.example.org/",
        "https://example.org-/",
        "https://example.org:/",
        "https://example.org:abc/",
        "https://example.org:123456/",
        "https://[::1]/",
    ] {
        assert!(
            matches!(SiteUrl::parse(bad), Err(SiteConfigError::Url { .. })),
            "{bad}"
        );
        assert!(
            matches!(
                SiteConfig::parse(&config(bad, "en", "")),
                Err(SiteConfigError::Url { .. })
            ),
            "{bad}"
        );
    }
}

#[test]
fn d10_lang_bcp47_shape() {
    for ok in [
        "en",
        "EN",
        "deu",
        "en-GB",
        "zh-Hant-TW",
        "de-1996",
        "sgn-BE-FR",
        "en-a-12345678",
    ] {
        assert!(LangTag::parse(ok).is_ok(), "{ok}");
    }
    for bad in [
        "",
        "e",
        "english",
        "en_GB",
        "en-",
        "-en",
        "en--GB",
        "en-toolongsub",
        "1en",
        "en GB",
    ] {
        assert_eq!(
            SiteConfig::parse(&config("https://example.org/", bad, "")),
            Err(SiteConfigError::Lang(bad.to_owned())),
            "{bad}"
        );
    }
}

#[test]
fn b4_citation_style() {
    let src = |style: &str| {
        format!("url = \"https://example.org/\"\ntitle = \"T\"\nlang = \"en\"\n{style}")
    };
    assert!(SiteConfig::parse(&src("citation-style = \"apa\"")).is_ok());
    assert!(SiteConfig::parse(&src("citation-style = \"chicago\"")).is_ok());
    for bad in ["citation-style = \"mla\"", "citation-style = \"APA\"", ""] {
        assert!(
            matches!(
                SiteConfig::parse(&src(bad)),
                Err(SiteConfigError::Syntax(_))
            ),
            "{bad:?}"
        );
    }
}

#[test]
fn d10_default_image_under_source() {
    let with_image = |path: &str| {
        SiteConfig::parse(&config(
            "https://example.org/",
            "en",
            &format!("default-image = \"{path}\"\n"),
        ))
    };
    assert!(with_image("cover.png").is_ok());
    assert!(with_image("blog/media/cover.png").is_ok());
    assert_eq!(
        with_image("_site/cover.png"),
        Err(SiteConfigError::DefaultImageReserved(
            "_site/cover.png".to_owned()
        ))
    );
    for bad in [
        "../cover.png",
        "/abs.png",
        "C:/x.png",
        "a//b.png",
        ".git/x",
        "CON.png",
        "",
    ] {
        assert!(
            matches!(
                with_image(bad),
                Err(SiteConfigError::DefaultImagePath { .. })
            ),
            "{bad}"
        );
    }
}

#[test]
fn d10_unknown_and_missing_keys_refused() {
    // `domain` was replaced by `url` (D10).
    for src in [
        FULL.replace("url = ", "domain = "),
        FULL.replace("title = \"Example\"\n", ""),
        FULL.replace("lang = \"en-GB\"\n", ""),
        FULL.replace("lang = \"en-GB\"", "lang = \"en-GB\"\ntheme = \"dark\""),
        "not toml".to_owned(),
    ] {
        assert!(
            matches!(SiteConfig::parse(&src), Err(SiteConfigError::Syntax(_))),
            "{src}"
        );
    }
}

#[test]
fn t6_9_default_image_needs_image_extension() {
    let with_image = |path: &str| {
        SiteConfig::parse(&config(
            "https://example.org/",
            "en",
            &format!("default-image = \"{path}\"\n"),
        ))
    };
    for ok in [
        "cover.png",
        "a/b.JPG",
        "x.jpeg",
        "x.webp",
        "x.gif",
        "x.AVIF",
        "a.b.png",
    ] {
        assert!(with_image(ok).is_ok(), "{ok}");
    }
    // A draft entry (.md) can never be committed through default-image.
    for bad in [
        "drafts/secret.md",
        "blog/on-margins.md",
        "cover",
        "cover.png.md",
        "cover.svg",
        "cover.pngx",
        ".png",
        "a/.png",
    ] {
        assert_eq!(
            with_image(bad),
            Err(SiteConfigError::DefaultImageExtension(bad.to_owned())),
            "{bad}"
        );
    }
}

#[test]
fn t6_9_url_refuses_markup_characters() {
    for bad in [
        "https://example.org/\"onload=\"x/",
        "https://example.org/'x/",
        "https://example.org/<x>/",
        "https://example.org/a>/",
        "https://example.org/`x`/",
        "https://example.org/\ta/",
        "https://example.org/a\u{a0}b/",
    ] {
        assert!(
            matches!(SiteUrl::parse(bad), Err(SiteConfigError::Url { .. })),
            "{bad:?}"
        );
    }
    let src = "url = \"https://example.org/\\\"x/\"\ntitle = \"T\"\nlang = \"en\"\ncitation-style = \"apa\"\n";
    assert!(matches!(
        SiteConfig::parse(src),
        Err(SiteConfigError::Url { .. })
    ));
}
