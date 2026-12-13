//! The site configuration, `_source/_site/config.toml` (01 §5.1, B4, A5,
//! decision D10).

// Tests may unwrap (.claude/rules/rust.md); helpers outside #[test] need this.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use model::{CitationStyle, LangTag, SiteConfig, SiteConfigError, SiteUrl};

const FULL: &str = r#"
url = "https://example.org/"
title = "Example"
lang = "en-GB"
citation-style = "chicago"
default-image = "media/cover.png"

[slots]
header = ["core.feed/subscribe"]
"#;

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
    assert!(c.slots["header"].is_array(), "[slots] is kept raw (A5)");
}

#[test]
fn d10_minimal_config() {
    let c = SiteConfig::parse(&config("https://example.org/", "en", "")).unwrap();
    assert_eq!(c.citation_style, CitationStyle::Apa);
    assert!(c.default_image.is_none() && c.slots.is_empty());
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
