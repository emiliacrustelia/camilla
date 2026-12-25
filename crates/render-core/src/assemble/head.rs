//! Step 3: the page head (spec §3.9 N-META, AN20; 01 §3.2 step 3;
//! phase 12 decision H).
//!
//! The order is the reference checker's (`annref.py`, `render_page`), with
//! phase 12's items added: `charset`, the meta CSP right after it (04 M7),
//! `viewport`, `<title>`, `description`, `og:type`, `og:title`,
//! `og:description`, `og:image` and `og:image:alt`,
//! `article:published_time` and `article:modified_time`, `twitter:card`,
//! `og:url`, `og:site_name`, `<link rel="canonical">`, the generator meta
//! (02 §3.4), the `head-links` contributions (A5), the stylesheets, and the
//! noscript style on a page that needs JavaScript (spec §3.9, requirement
//! M7).
//!
//! - Every value is escaped with [`esc`]; the `head-links` elements come
//!   rendered and escaped from step 2.
//! - The canonical and Open Graph URLs are the only absolute URLs on a page
//!   (05 B9): config `url`, then the percent-encoded page path (DEC-20 D10)
//!   or the image's published path.
//! - `og:image` is the module's `image` resolved against the entry file,
//!   else config `default-image`, and only when the host's table publishes
//!   it (decision B); `og:image:alt` goes with the module's image only.
//! - `<html lang>` is front matter `lang` when it is a BCP 47 tag, else the
//!   site's, with `W-HEADER-LANG`.
//!
//! Deterministic: no clock and no environment, apart from the crate version
//! read at compile time.

use std::fmt::Write as _;

use model::entry::SOURCE_DIR;
use model::{Diagnostic, LangTag, Origin, SiteConfig};

use super::csp::{NOSCRIPT_HEAD, csp};
use super::{Resource, W_HEADER_LANG, percent_encode};
use crate::HeadMeta;
use crate::index::IndexedEntry;
use crate::publish::resolve;
use crate::render::esc;

/// The generator meta's value: `camilla <major.minor>` from
/// render-core's version at compile time (02 §3.4 PROPOSAL, kept).
const GENERATOR: &str = concat!(
    "camilla ",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR")
);

/// What step 3 needs.
#[derive(Debug)]
pub(crate) struct HeadIn<'a> {
    /// The site configuration: `url` (the base, ending in `/`), `title`,
    /// `lang` and `default-image`.
    pub config: &'a SiteConfig,
    /// The page's entry: its logical path, its `_source/…` file and its
    /// header (`lang`).
    pub page: &'a IndexedEntry,
    /// The module's `page.head` (title, description, image, image alt,
    /// dates).
    pub meta: &'a HeadMeta,
    /// Whether the page's effective manifest requires JavaScript
    /// (requirement M7).
    pub requires_js: bool,
    /// Rendered `<link …>` elements from step 2, in order (A5).
    pub head_links: &'a [String],
    /// Page-relative stylesheet hrefs: library CSS, then KaTeX CSS.
    pub stylesheets: &'a [String],
    /// The host's table of published shared files (decision B), for
    /// `og:image`.
    pub resources: &'a [Resource],
    /// The preview's page base (phase 15, [`super::preview`]): written
    /// right after `charset`, in place of the meta CSP. `None` on the site.
    pub base: Option<String>,
}

/// What step 3 gives.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeadOut {
    /// `<html lang>`, if any: a valid BCP 47 tag (letters, digits and `-`).
    pub lang: Option<String>,
    /// The contents of `<head>`: each element on its own line, indented by
    /// two spaces, as the reference checker writes them (`\n  <meta
    /// charset="utf-8">\n  …\n`), so `<head>{head}</head>` lays out as
    /// `annref.py page` does.
    pub head: String,
    /// `W-HEADER-LANG`.
    pub warnings: Vec<Diagnostic>,
    /// The published path of the `og:image` file, if one was used: one of
    /// the shared files the page uses.
    pub image: Option<String>,
}

/// Writes the page head (spec §3.9 N-META, AN20; 04 M7; decision H).
pub(crate) fn head(h: &HeadIn<'_>) -> HeadOut {
    let meta = h.meta;
    let (lang, warnings) = lang(h.config, h.page);
    let image = og_image(h);
    let mut out = String::new();
    push(&mut out, "<meta charset=\"utf-8\">");
    match &h.base {
        // 04 M7: the policy applies from here on (decision H, right after
        // `charset`).
        None => push_meta(&mut out, "http-equiv", "Content-Security-Policy", &csp()),
        // The preview: the frame's response CSP governs (04 M4), and the
        // base comes before any URL (phase 15).
        Some(base) => push(&mut out, &format!("<base href=\"{}\">", esc(base))),
    }
    push(
        &mut out,
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
    );
    push(&mut out, &format!("<title>{}</title>", esc(&meta.title)));
    let description = present(meta.description.as_deref());
    if let Some(d) = description {
        push_meta(&mut out, "name", "description", d);
    }
    push_meta(&mut out, "property", "og:type", "article");
    push_meta(&mut out, "property", "og:title", &meta.title);
    if let Some(d) = description {
        push_meta(&mut out, "property", "og:description", d);
    }
    if let Some((url, alt, _)) = &image {
        push_meta(&mut out, "property", "og:image", url);
        if let Some(alt) = alt {
            push_meta(&mut out, "property", "og:image:alt", alt);
        }
    }
    if let Some(t) = present(meta.published.as_deref()) {
        push_meta(&mut out, "property", "article:published_time", t);
    }
    if let Some(t) = present(meta.modified.as_deref()) {
        push_meta(&mut out, "property", "article:modified_time", t);
    }
    let card = if image.is_some() {
        "summary_large_image"
    } else {
        "summary"
    };
    push_meta(&mut out, "name", "twitter:card", card);
    let canonical = canonical(h.config, h.page);
    push_meta(&mut out, "property", "og:url", &canonical);
    push_meta(&mut out, "property", "og:site_name", &h.config.title);
    push(
        &mut out,
        &format!("<link rel=\"canonical\" href=\"{}\">", esc(&canonical)),
    );
    push_meta(&mut out, "name", "generator", GENERATOR);
    for link in h.head_links {
        push(&mut out, link);
    }
    for href in h.stylesheets {
        push(
            &mut out,
            &format!("<link rel=\"stylesheet\" href=\"{}\">", esc(href)),
        );
    }
    if h.requires_js {
        push(&mut out, NOSCRIPT_HEAD);
    }
    out.push('\n');
    HeadOut {
        lang: Some(lang),
        head: out,
        warnings,
        image: image.map(|(_, _, path)| path),
    }
}

/// Starts a new line of the head with `element`.
fn push(out: &mut String, element: &str) {
    out.push_str("\n  ");
    out.push_str(element);
}

/// `<meta ATTR="KEY" content="VALUE">`, with the value escaped.
fn push_meta(out: &mut String, attr: &str, key: &str, value: &str) {
    let _ = write!(
        out,
        "\n  <meta {attr}=\"{key}\" content=\"{}\">",
        esc(value)
    );
}

/// A value that is there and not empty: an empty one says nothing, so its
/// element is left out like an absent one.
fn present(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.is_empty())
}

/// `<html lang>`: front matter `lang` when it is a BCP 47 tag, else the
/// site's; an invalid one gives `W-HEADER-LANG` (decision H).
fn lang(config: &SiteConfig, page: &IndexedEntry) -> (String, Vec<Diagnostic>) {
    let header = page.header.as_ref();
    let Some(raw) = header.and_then(|h| h.lang.as_deref()) else {
        return (config.lang.as_str().to_owned(), Vec::new());
    };
    match LangTag::parse(raw) {
        Ok(tag) => (tag.as_str().to_owned(), Vec::new()),
        Err(_) => {
            let mut warning = Diagnostic::warning(
                W_HEADER_LANG,
                format!(
                    "front matter lang {raw:?} is not a BCP 47 language tag; the site's {:?} \
                     is used",
                    config.lang.as_str()
                ),
            )
            .with_origin(Origin::RenderCore)
            .with_field("lang");
            if let Some(id) = header.and_then(|h| h.id.clone()) {
                warning = warning.with_entry(id);
            }
            (config.lang.as_str().to_owned(), vec![warning])
        }
    }
}

/// The page's absolute URL: config `url`, then the percent-encoded logical
/// path and `/`; the root page is `url` itself (DEC-20 D10).
fn canonical(config: &SiteConfig, page: &IndexedEntry) -> String {
    let base = config.url.as_str();
    if page.path.is_root() {
        base.to_owned()
    } else {
        format!("{base}{}/", percent_encode(page.path.as_str()))
    }
}

/// `og:image`'s absolute URL and its alt text, if the image is published.
///
/// The module's `image` resolves against the entry file to a `_source/…`
/// path (external and unresolvable ones are skipped); else config
/// `default-image`, which has no alt text. The image is used only when the
/// host's table has `media:<that path>` (decision B); its URL is config
/// `url` and the published path, percent-encoded.
fn og_image<'a>(h: &HeadIn<'a>) -> Option<(String, Option<&'a str>, String)> {
    let (source, alt) = present(h.meta.image.as_deref())
        .and_then(|dest| resolve(&h.page.file, dest))
        .map(|source| (source, present(h.meta.image_alt.as_deref())))
        .or_else(|| {
            let default = h.config.default_image.as_ref()?;
            Some((format!("{SOURCE_DIR}/{}", default.as_str()), None))
        })?;
    let key = format!("media:{source}");
    let found = h.resources.iter().find(|r| r.key == key)?;
    let path = found.path.trim_start_matches('/');
    Some((
        format!("{}{}", h.config.url.as_str(), percent_encode(path)),
        alt,
        path.to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use model::{EntryLocation, SafePath, Severity};

    use super::*;

    const URL: &str = "https://example.org/site/";

    /// A site config titled `title`, with `extra` keys.
    fn titled(title: &str, extra: &str) -> SiteConfig {
        let title = title.replace('\\', "\\\\").replace('"', "\\\"");
        SiteConfig::parse(&format!(
            "url = \"{URL}\"\ntitle = \"{title}\"\nlang = \"en\"\ncitation-style = \"chicago\"\n\
             {extra}"
        ))
        .expect("a valid config")
    }

    /// A site config titled "Margins", with `extra` keys.
    fn config(extra: &str) -> SiteConfig {
        titled("Margins", extra)
    }

    /// The entry in `file`, with `front` as its front matter.
    fn entry(file: &str, front: &str) -> IndexedEntry {
        let path = EntryLocation::from_source_file(&SafePath::parse(file).expect("a safe path"))
            .expect("an entry file");
        let source = format!("+++\nid = \"e1\"\n{front}+++\n::: title\nT\n:::\n::: body\nB\n:::\n");
        IndexedEntry::parse(file, path, source)
    }

    fn meta(title: &str) -> HeadMeta {
        HeadMeta {
            title: title.to_owned(),
            ..HeadMeta::default()
        }
    }

    fn resource(key: &str, path: &str) -> Resource {
        Resource {
            key: key.to_owned(),
            path: path.to_owned(),
        }
    }

    /// Step 3 with no links, stylesheets or resources, without JavaScript.
    fn plain(config: &SiteConfig, page: &IndexedEntry, meta: &HeadMeta) -> HeadOut {
        head(&HeadIn {
            config,
            page,
            meta,
            requires_js: false,
            head_links: &[],
            stylesheets: &[],
            resources: &[],
            base: None,
        })
    }

    /// The head's elements, one per line.
    fn lines(out: &HeadOut) -> Vec<&str> {
        out.head
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.strip_prefix("  ").expect("indented by two spaces"))
            .collect()
    }

    /// The element of the meta named `key` (by `name`, `property` or
    /// `http-equiv`), if any.
    fn find<'a>(out: &'a HeadOut, key: &str) -> Option<&'a str> {
        lines(out).into_iter().find(|l| {
            ["name", "property", "http-equiv"]
                .iter()
                .any(|a| l.starts_with(&format!("<meta {a}=\"{key}\" ")))
        })
    }

    /// The value of the meta named `key`.
    fn content<'a>(out: &'a HeadOut, key: &str) -> Option<&'a str> {
        find(out, key)?
            .split_once(" content=\"")?
            .1
            .strip_suffix("\">")
    }

    /// The v26 case's values (`v26_meta_from_front_matter.case`, `meta`).
    fn v26() -> HeadMeta {
        HeadMeta {
            title: "The shape of x^2".into(),
            description: Some("A short summary written for link previews.".into()),
            image: Some("cover.png".into()),
            image_alt: Some("Cover picture".into()),
            published: Some("2026-12-10".into()),
            modified: Some("2026-12-11".into()),
        }
    }

    /// The head lines `annref.py page` writes for case v26 (run on the
    /// case's source; spec §3.9).
    const REFERENCE_V26: [&str; 13] = [
        "<meta charset=\"utf-8\">",
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
        "<title>The shape of x^2</title>",
        "<meta name=\"description\" content=\"A short summary written for link previews.\">",
        "<meta property=\"og:type\" content=\"article\">",
        "<meta property=\"og:title\" content=\"The shape of x^2\">",
        "<meta property=\"og:description\" content=\"A short summary written for link previews.\">",
        "<meta property=\"og:image\" content=\"cover.png\">",
        "<meta property=\"og:image:alt\" content=\"Cover picture\">",
        "<meta property=\"article:published_time\" content=\"2026-12-10\">",
        "<meta property=\"article:modified_time\" content=\"2026-12-11\">",
        "<meta name=\"twitter:card\" content=\"summary_large_image\">",
        "<noscript><style>[data-requires-js]{display:none!important}</style></noscript>",
    ];

    /// AN20, spec §3.9, decision H: the reference checker's elements, in
    /// its order and format, with phase 12's in their places; the image
    /// URL is absolute (G2).
    #[test]
    fn an20_head_order_matches_the_reference() {
        let config = config("");
        let page = entry("_source/blog/on-margins.md", "");
        let meta = v26();
        let links = [
            "<link rel=\"alternate\" href=\"../feed.xml\" type=\"application/atom+xml\" \
                      title=\"Feed\">"
                .to_owned(),
        ];
        let sheets = [
            "../shared/lib/t.root/a.css".to_owned(),
            "../katex.css".to_owned(),
        ];
        let resources = [
            resource("rt:ann-focus", "shared/rt/ann-focus.ab12cd.js"),
            resource("media:_source/blog/cover.png", "media/cover.12ab34.png"),
        ];
        let out = head(&HeadIn {
            config: &config,
            page: &page,
            meta: &meta,
            requires_js: true,
            head_links: &links,
            stylesheets: &sheets,
            resources: &resources,
            base: None,
        });
        let image = format!("{URL}media/cover.12ab34.png");
        let csp = esc(&csp());
        let want = format!(
            "\n  <meta charset=\"utf-8\">\
             \n  <meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
             \n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
             \n  <title>The shape of x^2</title>\
             \n  <meta name=\"description\" content=\"A short summary written for link previews.\">\
             \n  <meta property=\"og:type\" content=\"article\">\
             \n  <meta property=\"og:title\" content=\"The shape of x^2\">\
             \n  <meta property=\"og:description\" content=\"A short summary written for link \
             previews.\">\
             \n  <meta property=\"og:image\" content=\"{image}\">\
             \n  <meta property=\"og:image:alt\" content=\"Cover picture\">\
             \n  <meta property=\"article:published_time\" content=\"2026-12-10\">\
             \n  <meta property=\"article:modified_time\" content=\"2026-12-11\">\
             \n  <meta name=\"twitter:card\" content=\"summary_large_image\">\
             \n  <meta property=\"og:url\" content=\"{URL}blog/on-margins/\">\
             \n  <meta property=\"og:site_name\" content=\"Margins\">\
             \n  <link rel=\"canonical\" href=\"{URL}blog/on-margins/\">\
             \n  <meta name=\"generator\" content=\"{GENERATOR}\">\
             \n  <link rel=\"alternate\" href=\"../feed.xml\" type=\"application/atom+xml\" \
             title=\"Feed\">\
             \n  <link rel=\"stylesheet\" href=\"../shared/lib/t.root/a.css\">\
             \n  <link rel=\"stylesheet\" href=\"../katex.css\">\
             \n  <noscript><style>[data-requires-js]{{display:none!important}}</style></noscript>\
             \n"
        );
        assert_eq!(out.head, want);
        // Without phase 12's elements, the reference's lines remain, in
        // its order; only the image URL differs (resolved, absolute).
        let phase_12 = [
            "<meta http-equiv=\"Content-Security-Policy\"",
            "<meta property=\"og:url\"",
            "<meta property=\"og:site_name\"",
            "<link rel=\"canonical\"",
            "<meta name=\"generator\"",
            "<link rel=\"alternate\"",
            "<link rel=\"stylesheet\"",
        ];
        let ours: Vec<String> = lines(&out)
            .into_iter()
            .filter(|l| !phase_12.iter().any(|p| l.starts_with(p)))
            .map(|l| l.replace(&image, "cover.png"))
            .collect();
        assert_eq!(ours, REFERENCE_V26);
        assert!(out.warnings.is_empty());
    }

    /// 04 M7, decision H: the meta CSP is the second element, right after
    /// `charset`, and its value is [`csp`] once unescaped.
    #[test]
    fn m7_csp_meta_right_after_charset() {
        let config = config("");
        let page = entry("_source/blog/on-margins.md", "");
        let out = plain(&config, &page, &meta("T"));
        let got = lines(&out);
        assert_eq!(got.first(), Some(&"<meta charset=\"utf-8\">"));
        let second = got.get(1).expect("a second element");
        assert!(
            second.starts_with("<meta http-equiv=\"Content-Security-Policy\" content=\""),
            "{second}"
        );
        let value = content(&out, "Content-Security-Policy").expect("the CSP");
        assert_eq!(value.replace("&#x27;", "'"), csp());
        assert_eq!(
            got.iter()
                .filter(|l| l.contains("Content-Security-Policy"))
                .count(),
            1
        );
    }

    /// Requirement M7, spec §3.9: the noscript style is in the head of a
    /// page that needs JavaScript, last and once, and nowhere else.
    #[test]
    fn m7_noscript_style_only_when_required() {
        let config = config("");
        let page = entry("_source/blog/on-margins.md", "");
        let meta = meta("T");
        let with = head(&HeadIn {
            config: &config,
            page: &page,
            meta: &meta,
            requires_js: true,
            head_links: &[],
            stylesheets: &[],
            resources: &[],
            base: None,
        });
        assert_eq!(lines(&with).last(), Some(&NOSCRIPT_HEAD));
        assert_eq!(with.head.matches("<noscript>").count(), 1);
        let without = plain(&config, &page, &meta);
        assert!(!without.head.contains("noscript"), "{}", without.head);
        assert!(!without.head.contains("data-requires-js"));
    }

    /// AN20, spec §3.9: description, `og:description`, the article times
    /// and the image are left out when absent or empty; the card is then
    /// `summary`.
    #[test]
    fn an20_omits_absent_fields() {
        let config = config("");
        let page = entry("_source/blog/on-margins.md", "");
        let empty = HeadMeta {
            title: "T".into(),
            description: Some(String::new()),
            image: Some(String::new()),
            image_alt: Some("alt".into()),
            published: Some(String::new()),
            modified: Some(String::new()),
        };
        for meta in [meta("T"), empty] {
            let out = plain(&config, &page, &meta);
            for key in [
                "description",
                "og:description",
                "og:image",
                "og:image:alt",
                "article:published_time",
                "article:modified_time",
            ] {
                assert_eq!(find(&out, key), None, "{key}: {}", out.head);
            }
            assert_eq!(content(&out, "twitter:card"), Some("summary"));
            assert_eq!(content(&out, "og:type"), Some("article"));
            assert_eq!(content(&out, "og:title"), Some("T"));
            assert!(out.head.contains("\n  <title>T</title>\n"));
        }
        // Each one alone is there when given.
        let meta = HeadMeta {
            published: Some("2026-12-10T08:00:00".into()),
            ..meta("T")
        };
        let out = plain(&config, &page, &meta);
        assert_eq!(
            content(&out, "article:published_time"),
            Some("2026-12-10T08:00:00")
        );
        assert_eq!(find(&out, "article:modified_time"), None);
        assert_eq!(find(&out, "description"), None);
    }

    /// DEC-20 D10, decision H: the canonical URL and `og:url` are config
    /// `url`, the logical path percent-encoded as UTF-8 with uppercase
    /// hex, and `/`.
    #[test]
    fn an20_canonical_from_the_path_percent_encoded() {
        let config = config("");
        let page = entry("_source/blog/über-café_2.md", "");
        let out = plain(&config, &page, &meta("T"));
        let want = format!("{URL}blog/%C3%BCber-caf%C3%A9_2/");
        assert_eq!(content(&out, "og:url"), Some(want.as_str()));
        assert!(
            out.head
                .contains(&format!("\n  <link rel=\"canonical\" href=\"{want}\">\n")),
            "{}",
            out.head
        );
        // RFC 3986: unreserved characters and `/` stay; every other byte
        // is encoded.
        assert_eq!(
            percent_encode("a-Z.0_~/ %:?#\"<'\u{e9}\u{1f600}"),
            "a-Z.0_~/%20%25%3A%3F%23%22%3C%27%C3%A9%F0%9F%98%80"
        );
    }

    /// DEC-20 D10: the root page's canonical URL is config `url` itself.
    #[test]
    fn an20_root_canonical_is_the_site_url() {
        let config = config("");
        let page = entry("_source/index.md", "");
        let out = plain(&config, &page, &meta("Home"));
        assert_eq!(content(&out, "og:url"), Some(URL));
        assert!(
            out.head
                .contains(&format!("\n  <link rel=\"canonical\" href=\"{URL}\">\n"))
        );
        assert_eq!(content(&out, "og:site_name"), Some("Margins"));
    }

    /// Spec §3.9 (G2), decision B: the module's image resolves against the
    /// entry file; it is used, with its alt text and the large card, only
    /// when the host publishes it, at config `url` and its encoded path.
    #[test]
    fn an20_og_image_from_resources_or_omitted() {
        let config = config("");
        let page = entry("_source/blog/on-margins.md", "");
        let meta = HeadMeta {
            image: Some("img/cover%20photo.png#top".into()),
            image_alt: Some("A cover".into()),
            ..meta("T")
        };
        let resources = [resource(
            "media:_source/blog/img/cover photo.png",
            "media/cover photo.ab12.png",
        )];
        let run = |meta: &HeadMeta, resources: &[Resource]| {
            head(&HeadIn {
                config: &config,
                page: &page,
                meta,
                requires_js: false,
                head_links: &[],
                stylesheets: &[],
                resources,
                base: None,
            })
        };
        let out = run(&meta, &resources);
        let want = format!("{URL}media/cover%20photo.ab12.png");
        assert_eq!(content(&out, "og:image"), Some(want.as_str()));
        assert_eq!(content(&out, "og:image:alt"), Some("A cover"));
        assert_eq!(content(&out, "twitter:card"), Some("summary_large_image"));
        // Not in the host's table (phase 13 fills it): no image.
        let other = [resource("media:_source/blog/other.png", "media/other.png")];
        for resources in [&[][..], &other[..]] {
            let out = run(&meta, resources);
            assert_eq!(find(&out, "og:image"), None);
            assert_eq!(find(&out, "og:image:alt"), None);
            assert_eq!(content(&out, "twitter:card"), Some("summary"));
        }
        // External, absolute or escaping destinations are never used, even
        // when a key happens to match their text.
        for dest in [
            "https://elsewhere.example/x.png",
            "/x.png",
            "../x.png",
            "data:image/png;base64,AA",
        ] {
            let meta = HeadMeta {
                image: Some(dest.into()),
                ..meta.clone()
            };
            let resources = [
                resource(&format!("media:{dest}"), "media/x.png"),
                resource("media:_source/x.png", "media/x.png"),
            ];
            let out = run(&meta, &resources);
            assert_eq!(find(&out, "og:image"), None, "{dest}");
        }
    }

    /// Spec §3.9: without a usable image of its own, the page takes config
    /// `default-image`, with no alt text.
    #[test]
    fn an20_default_image_fallback() {
        let config = config("default-image = \"img/default.png\"\n");
        let page = entry("_source/blog/on-margins.md", "");
        let resources = [
            resource("media:_source/img/default.png", "media/default.99.png"),
            resource("media:_source/blog/cover.png", "media/cover.11.png"),
        ];
        let run = |meta: &HeadMeta| {
            head(&HeadIn {
                config: &config,
                page: &page,
                meta,
                requires_js: false,
                head_links: &[],
                stylesheets: &[],
                resources: &resources,
                base: None,
            })
        };
        let default = format!("{URL}media/default.99.png");
        for image in [None, Some("https://elsewhere.example/x.png"), Some("")] {
            let meta = HeadMeta {
                image: image.map(str::to_owned),
                image_alt: Some("Not the default's".into()),
                ..meta("T")
            };
            let out = run(&meta);
            assert_eq!(
                content(&out, "og:image"),
                Some(default.as_str()),
                "{image:?}"
            );
            assert_eq!(find(&out, "og:image:alt"), None);
            assert_eq!(content(&out, "twitter:card"), Some("summary_large_image"));
        }
        // The module's own image wins.
        let meta = HeadMeta {
            image: Some("cover.png".into()),
            image_alt: Some("Cover".into()),
            ..meta("T")
        };
        let out = run(&meta);
        assert_eq!(
            content(&out, "og:image"),
            Some(format!("{URL}media/cover.11.png").as_str())
        );
        assert_eq!(content(&out, "og:image:alt"), Some("Cover"));
    }

    /// Decision H: a valid front matter `lang` is `<html lang>`; an
    /// invalid one falls back to the site's with one `W-HEADER-LANG`.
    #[test]
    fn an20_invalid_header_lang_falls_back() {
        let config = config("");
        let meta = meta("T");
        let valid = entry("_source/blog/e.md", "lang = \"de-CH\"\n");
        let out = plain(&config, &valid, &meta);
        assert_eq!(out.lang.as_deref(), Some("de-CH"));
        assert!(out.warnings.is_empty());
        let absent = entry("_source/blog/e.md", "");
        let out = plain(&config, &absent, &meta);
        assert_eq!(out.lang.as_deref(), Some("en"));
        assert!(out.warnings.is_empty());
        for bad in ["not a tag", "", "e", "en_US", "de-\\\"x"] {
            let page = entry(
                "_source/blog/e.md",
                &format!(
                    "lang = \"{}\"\n",
                    bad.replace('\\', "\\\\").replace('"', "\\\"")
                ),
            );
            let out = plain(&config, &page, &meta);
            assert_eq!(out.lang.as_deref(), Some("en"), "{bad:?}");
            let [w] = out.warnings.as_slice() else {
                panic!("{bad:?}: {:?}", out.warnings);
            };
            assert_eq!(w.code, W_HEADER_LANG);
            assert_eq!(w.severity, Severity::Warning);
            assert_eq!(w.origin, Origin::RenderCore);
            assert_eq!(w.field.as_deref(), Some("lang"));
            assert_eq!(w.entry.as_ref().map(|e| e.as_str()), Some("e1"));
        }
    }

    /// AN20, 04 M7: every value is escaped for its attribute or text, so
    /// none can end its element early.
    #[test]
    fn an20_values_escaped() {
        let hostile = "a\" onload=\"x()\" b='c' <script>&amp;";
        let escaped = "a&quot; onload=&quot;x()&quot; b=&#x27;c&#x27; &lt;script&gt;&amp;amp;";
        let config = titled(hostile, "");
        let page = entry("_source/blog/on-margins.md", "");
        let meta = HeadMeta {
            title: hostile.into(),
            description: Some(hostile.into()),
            image: Some("cover.png".into()),
            image_alt: Some(hostile.into()),
            published: Some(hostile.into()),
            modified: Some(hostile.into()),
        };
        let sheets = [hostile.to_owned()];
        let resources = [resource("media:_source/blog/cover.png", "media/c.png")];
        let out = head(&HeadIn {
            config: &config,
            page: &page,
            meta: &meta,
            requires_js: false,
            head_links: &[],
            stylesheets: &sheets,
            resources: &resources,
            base: None,
        });
        assert!(
            out.head
                .contains(&format!("\n  <title>{escaped}</title>\n"))
        );
        for key in [
            "description",
            "og:title",
            "og:description",
            "og:image:alt",
            "article:published_time",
            "article:modified_time",
            "og:site_name",
        ] {
            assert_eq!(content(&out, key), Some(escaped), "{key}");
        }
        assert!(out.head.contains(&format!(
            "\n  <link rel=\"stylesheet\" href=\"{escaped}\">\n"
        )));
        assert!(!out.head.contains("<script>"));
        assert!(!out.head.contains("onload=\""));
    }

    /// 02 §3.4 (PROPOSAL, kept): the generator is `camilla` and
    /// render-core's major and minor version.
    #[test]
    fn an20_generator_names_major_and_minor() {
        let mut parts = env!("CARGO_PKG_VERSION").split('.');
        let major = parts.next().expect("a major version");
        let minor = parts.next().expect("a minor version");
        let config = config("");
        let page = entry("_source/blog/on-margins.md", "");
        let out = plain(&config, &page, &meta("T"));
        assert_eq!(
            content(&out, "generator"),
            Some(format!("camilla {major}.{minor}").as_str())
        );
    }
}
