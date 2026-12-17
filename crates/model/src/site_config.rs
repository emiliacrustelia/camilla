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
//! [slots]                                  # A5; phase 12 decision F
//! hide = ["t.contrib/feed"]
//! move = { "t.contrib/feed" = "footer" }
//! order = { header = ["t.contrib/me", "t.contrib/feed"] }
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;

use crate::ModuleId;
use crate::path::{PathError, SafePath};
use crate::toml_util::describe_error;
use crate::validate::contribution_name_ok;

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
    /// `[slots]`: the author's slot overrides (A5, 01 §3.2 step 2; phase 12
    /// decision F). Empty when the table is absent or empty.
    pub slots: SlotOverrides,
}

/// A contribution's identity for the author's overrides,
/// `<module-id>/<name>`: the module that declares it and its `name`, unique
/// in that module (DEC-20 D8; phase 12 decision F). An override applies to
/// every instance of the contribution.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContributionRef {
    /// The declaring module.
    pub module: ModuleId,
    /// The contribution's `name` (`[a-z][a-z0-9-]{0,63}`, DEC-20 D8).
    pub name: String,
}

impl ContributionRef {
    /// Parses `<module-id>/<name>`: a valid [`ModuleId`], `/`, and a name by
    /// the manifest's contribution-name rule (DEC-20 D8). `None` if it isn't
    /// one.
    pub fn parse(s: &str) -> Option<Self> {
        let (module, name) = s.split_once('/')?;
        let module = ModuleId::parse(module).ok()?;
        contribution_name_ok(name).then(|| Self {
            module,
            name: name.to_owned(),
        })
    }
}

impl fmt::Display for ContributionRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.module, self.name)
    }
}

/// Whether `s` can name a slot in `[slots]`: `[a-z][a-z0-9-]{0,63}`, the
/// contribution-name rule (DEC-20 D8). The manifest's `slot` and
/// `slots.provides` have no syntax rule of their own; every standard slot
/// (`head-links`, `header`, `after-entry`, `footer`) has this form (A5;
/// phase 12 decision F).
pub fn slot_name_ok(s: &str) -> bool {
    contribution_name_ok(s)
}

/// `config.toml [slots]`: the author's overrides of where contributions go
/// (A5: contributions "appear automatically, and the author can hide or
/// move them"; 01 §3.2 step 2; phase 12 decision F). Page assembly applies
/// them by [`ContributionRef`] to every instance of a contribution, and
/// ignores with `W-SLOTS-OVERRIDE` one that names no contribution, moves
/// into a slot the page lacks or breaks the item rule, so removing a module
/// never breaks the build.
///
/// ```toml
/// [slots]
/// hide = ["t.contrib/feed"]
/// move = { "t.contrib/feed" = "footer" }
/// order = { header = ["t.contrib/me", "t.contrib/feed"] }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SlotOverrides {
    /// `hide`: contributions left off every page, as written, each once.
    pub hide: Vec<ContributionRef>,
    /// `move`: each contribution and the slot it goes to instead of its
    /// own.
    pub moves: BTreeMap<ContributionRef, String>,
    /// `order`: per slot, the contributions that come first, in this order,
    /// each once; the rest follow in the default order (DEC-20 D8).
    pub order: BTreeMap<String, Vec<ContributionRef>>,
}

impl SlotOverrides {
    /// Whether there are no overrides.
    pub fn is_empty(&self) -> bool {
        self.hide.is_empty() && self.moves.is_empty() && self.order.is_empty()
    }

    /// Validates the table: every contribution is `<module-id>/<name>`,
    /// every slot `[a-z][a-z0-9-]{0,63}`, and no list repeats a
    /// contribution.
    fn from_raw(raw: RawSlots) -> Result<Self, SiteConfigError> {
        let contribution = |field: &str, value: &str| {
            ContributionRef::parse(value).ok_or_else(|| SiteConfigError::SlotsContribution {
                field: field.to_owned(),
                value: value.to_owned(),
            })
        };
        let slot = |field: &str, value: String| {
            if slot_name_ok(&value) {
                Ok(value)
            } else {
                Err(SiteConfigError::SlotsSlot {
                    field: field.to_owned(),
                    value,
                })
            }
        };
        let list = |field: &str, values: Vec<String>| {
            let mut seen = BTreeSet::new();
            let mut out = Vec::with_capacity(values.len());
            for value in values {
                let r = contribution(field, &value)?;
                if !seen.insert(r.clone()) {
                    return Err(SiteConfigError::SlotsDuplicate {
                        field: field.to_owned(),
                        value,
                    });
                }
                out.push(r);
            }
            Ok(out)
        };
        let hide = list("hide", raw.hide)?;
        let mut moves = BTreeMap::new();
        for (from, to) in raw.moves {
            let r = contribution("move", &from)?;
            let to = slot(&format!("move.\"{from}\""), to)?;
            moves.insert(r, to);
        }
        let mut order = BTreeMap::new();
        for (name, refs) in raw.order {
            let name = slot("order", name)?;
            let refs = list(&format!("order.{name}"), refs)?;
            order.insert(name, refs);
        }
        Ok(Self { hide, moves, order })
    }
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
    slots: RawSlots,
}

/// `[slots]` as written; unknown keys are refused, as elsewhere in the
/// config.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSlots {
    #[serde(default)]
    hide: Vec<String>,
    #[serde(default, rename = "move")]
    moves: BTreeMap<String, String>,
    #[serde(default)]
    order: BTreeMap<String, Vec<String>>,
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
    /// A `[slots]` override names a contribution that isn't
    /// `<module-id>/<name>` (A5; phase 12 decision F).
    #[error("config.toml: slots.{field}: {value:?} is not <module-id>/<contribution-name>")]
    SlotsContribution {
        /// Where: `hide`, `move` or `order.<slot>`.
        field: String,
        /// The value.
        value: String,
    },
    /// A `[slots]` override names a slot that isn't `[a-z][a-z0-9-]{0,63}`
    /// (A5; phase 12 decision F).
    #[error("config.toml: slots.{field}: {value:?} is not a slot name ([a-z][a-z0-9-]{{0,63}})")]
    SlotsSlot {
        /// Where: `move."<contribution>"` or `order`.
        field: String,
        /// The value.
        value: String,
    },
    /// A `[slots]` list names one contribution twice (A5; phase 12 decision
    /// F).
    #[error("config.toml: slots.{field} lists {value:?} twice")]
    SlotsDuplicate {
        /// Where: `hide` or `order.<slot>`.
        field: String,
        /// The value.
        value: String,
    },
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
            slots: SlotOverrides::from_raw(raw.slots)?,
        })
    }
}
