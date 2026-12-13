//! The site configuration, `_source/_site/config.toml` (01 §5.1, §3.2; G2,
//! B4, A5; decision D10 of 2026-12-13).
//!
//! ```toml
//! url = "https://example.org/"
//! title = "Example"
//! lang = "en"
//! citation-style = "apa"
//! default-image = "media/cover.png"
//!
//! [slots]
//! ```

use std::fmt;

use serde::Deserialize;
use toml::Table;

use crate::path::{PathError, SafePath};
use crate::toml_util::describe_error;

/// The site-wide citation style, chosen once (B4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CitationStyle {
    /// APA 7.
    Apa,
    /// Chicago notes-bibliography.
    Chicago,
}

/// The site's full base URL (D10), e.g. `https://example.org/` or
/// `https://<login>.github.io/<repo>/` before a custom domain is live.
/// Canonical and Open Graph URLs are built from it (01 §3.2 step 3).
///
/// Rules: starts with `https://`; a host of ASCII letters, digits, `-` and
/// `.`, with an optional `:<port>`; no user info, `?`, `#`, backslash,
/// whitespace, control characters, quotes, `<`, `>` or backticks (the URL
/// goes into canonical and Open Graph attributes; 04 M12, T6.9); ends with
/// `/`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SiteUrl(String);

impl SiteUrl {
    /// Validates a base URL.
    pub fn parse(s: &str) -> Result<Self, SiteConfigError> {
        let bad = |why: &'static str| SiteConfigError::Url {
            url: s.to_owned(),
            why,
        };
        let rest = s
            .strip_prefix("https://")
            .ok_or_else(|| bad("must start with https://"))?;
        if s.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(bad("contains whitespace or a control character"));
        }
        if s.contains(['?', '#']) {
            return Err(bad("can't have a query or a fragment"));
        }
        if s.contains('\\') {
            return Err(bad("contains a backslash"));
        }
        if s.contains(['"', '\'', '<', '>', '`']) {
            return Err(bad("contains a quote, '<', '>' or a backtick"));
        }
        if !s.ends_with('/') {
            return Err(bad("must end with /"));
        }
        let authority = rest.split('/').next().unwrap_or_default();
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        let host_ok = !host.is_empty()
            && !host.starts_with(['.', '-'])
            && !host.ends_with(['.', '-'])
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
        if !host_ok {
            return Err(bad("needs a host name of letters, digits, '-' and '.'"));
        }
        if let Some(port) = port
            && (port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(bad("has an invalid port"));
        }
        Ok(Self(s.to_owned()))
    }

    /// The URL.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SiteUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A BCP 47 language tag, checked for shape only:
/// `[A-Za-z]{2,3}(-[A-Za-z0-9]{1,8})*` (D10).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LangTag(String);

impl LangTag {
    /// Validates the tag's shape.
    pub fn parse(s: &str) -> Result<Self, SiteConfigError> {
        let mut parts = s.split('-');
        let primary = parts.next().unwrap_or_default();
        let primary_ok =
            (2..=3).contains(&primary.len()) && primary.bytes().all(|b| b.is_ascii_alphabetic());
        let rest_ok = parts
            .all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()));
        if primary_ok && rest_ok {
            Ok(Self(s.to_owned()))
        } else {
            Err(SiteConfigError::Lang(s.to_owned()))
        }
    }

    /// The tag.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LangTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The parsed site configuration (01 §5.1, D10).
#[derive(Debug, Clone, PartialEq)]
pub struct SiteConfig {
    /// `url`: the full base URL (D10).
    pub url: SiteUrl,
    /// `title`: the site title.
    pub title: String,
    /// `lang`: the site language, a BCP 47 tag (D10).
    pub lang: LangTag,
    /// `citation-style`: `apa` or `chicago` (B4).
    pub citation_style: CitationStyle,
    /// `default-image`: a path relative to `_source/`, never `_`-prefixed,
    /// ending in an image extension ([`IMAGE_EXTENSIONS`]); it counts as a
    /// use, so it is committed (D10), and the extension rule keeps a draft
    /// `.md` from being committed through it (04 M12, T6.9).
    pub default_image: Option<SafePath>,
    /// `[slots]`: the author's slot overrides, kept raw until the
    /// slot-filling phase (A5, 01 §3.2 step 2).
    pub slots: Table,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawSiteConfig {
    url: String,
    title: String,
    lang: String,
    citation_style: CitationStyle,
    #[serde(default)]
    default_image: Option<String>,
    #[serde(default)]
    slots: Table,
}

/// Why a site configuration is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SiteConfigError {
    /// Not TOML, the wrong shape, a missing required key or an unknown key.
    #[error("config.toml: {0}")]
    Syntax(String),
    /// `url` breaks a [`SiteUrl`] rule.
    #[error("config.toml: url {url:?} {why}")]
    Url {
        /// The value.
        url: String,
        /// The rule it breaks.
        why: &'static str,
    },
    /// `lang` isn't a BCP 47 tag.
    #[error("config.toml: lang {0:?} is not a BCP 47 language tag")]
    Lang(String),
    /// `default-image` isn't a safe path under `_source/`.
    #[error("config.toml: default-image {path:?} is not a valid path: {source}")]
    DefaultImagePath {
        /// The value.
        path: String,
        /// The path rule it breaks.
        source: PathError,
    },
    /// `default-image` starts with `_` (reserved for system files, 01 §2.2).
    #[error("config.toml: default-image {0:?} can't start with '_' (reserved for system files)")]
    DefaultImageReserved(String),
    /// `default-image` doesn't end in an image extension (04 M12, T6.9).
    #[error("config.toml: default-image {0:?} must end in .jpg, .jpeg, .png, .webp, .gif or .avif")]
    DefaultImageExtension(String),
}

/// The extensions `default-image` may end in, compared case-insensitively.
pub const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "avif"];

fn has_image_extension(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && !stem.ends_with('/')
            && IMAGE_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

impl SiteConfig {
    /// Parses and validates `config.toml`; the first problem is returned.
    pub fn parse(src: &str) -> Result<Self, SiteConfigError> {
        let raw: RawSiteConfig =
            toml::from_str(src).map_err(|e| SiteConfigError::Syntax(describe_error(src, &e)))?;
        let url = SiteUrl::parse(&raw.url)?;
        let lang = LangTag::parse(&raw.lang)?;
        let default_image = match raw.default_image {
            None => None,
            Some(path) => {
                let safe =
                    SafePath::parse(&path).map_err(|source| SiteConfigError::DefaultImagePath {
                        path: path.clone(),
                        source,
                    })?;
                if path.starts_with('_') {
                    return Err(SiteConfigError::DefaultImageReserved(path));
                }
                if !has_image_extension(&path) {
                    return Err(SiteConfigError::DefaultImageExtension(path));
                }
                Some(safe)
            }
        };
        Ok(Self {
            url,
            title: raw.title,
            lang,
            citation_style: raw.citation_style,
            default_image,
            slots: raw.slots,
        })
    }
}
