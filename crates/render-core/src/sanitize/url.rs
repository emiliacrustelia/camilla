//! URL rules for the sanitizer (04 M6; 01 §3.1; phase 09 decision C).
//!
//! A value is judged the way a browser reads it: leading and trailing C0
//! controls and spaces are ignored, and tabs and line breaks anywhere are
//! removed (the URL standard's input cleanup). Entities were already
//! decoded by the parser, so `jav&#x09;ascript:` arrives as `jav\tascript:`
//! and is read as `javascript:`.

/// The value as the URL parser sees it.
fn cleaned(value: &str) -> String {
    value
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect()
}

/// The scheme, lowercased, if the value starts with one.
fn scheme(v: &str) -> Option<String> {
    let colon = v.find(':')?;
    let s = &v[..colon];
    let mut bytes = s.bytes();
    let first_ok = bytes.next().is_some_and(|b| b.is_ascii_alphabetic());
    (first_ok && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')))
        .then(|| s.to_ascii_lowercase())
}

/// A page-relative URL: no scheme, and not rooted (`/x`, `//host`, and
/// the backslash spellings browsers read as slashes).
fn page_relative(v: &str) -> bool {
    scheme(v).is_none() && !v.starts_with(['/', '\\'])
}

/// The raster image types a `data:` URL may carry where the policy
/// allows one.
const RASTER_TYPES: [&str; 6] = ["png", "jpeg", "jpg", "gif", "webp", "avif"];

/// A `data:` URL of a raster image (`data:image/png;base64,…`).
fn raster_data(v: &str) -> bool {
    let lower = v.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("data:image/") else {
        return false;
    };
    RASTER_TYPES.iter().any(|t| {
        rest.strip_prefix(t)
            .is_some_and(|after| after.starts_with([';', ',']))
    })
}

/// What a URL attribute is for, which sets what it may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Use {
    /// `a href`, `cite`: a place to go.
    Link,
    /// `src`, `srcset`, `poster`: something the page loads.
    Media,
    /// `img src`: also a raster `data:` image in the `module` profile.
    Image,
    /// An SVG reference (`href`, `xlink:href`): a `#fragment`, or a raster
    /// `data:` image on `image`.
    SvgRef { image: bool },
}

/// The URL rules of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rules {
    /// http(s), mailto or page-relative; raster `data:` on `img src`.
    Module,
    /// Links http(s) or mailto only; media page-relative only (local
    /// copies).
    Excerpt,
}

/// Whether `value` may stay in an attribute used for `use_`.
pub(crate) fn allowed(rules: Rules, use_: Use, value: &str) -> bool {
    let v = cleaned(value);
    if let Use::SvgRef { image } = use_ {
        return v.starts_with('#') || (image && raster_data(&v));
    }
    let web = || matches!(scheme(&v).as_deref(), Some("http" | "https" | "mailto"));
    match (rules, use_) {
        (Rules::Module, Use::Image) => web() || page_relative(&v) || raster_data(&v),
        (Rules::Module, _) => web() || page_relative(&v),
        (Rules::Excerpt, Use::Link) => web(),
        (Rules::Excerpt, _) => page_relative(&v),
    }
}

/// Whether a `srcset` value may stay: every candidate is a URL that
/// passes [`allowed`] and at most one width or density descriptor. A
/// value this simple reader can't split is refused whole, which also
/// refuses `data:` URLs (their commas).
pub(crate) fn srcset_allowed(rules: Rules, value: &str) -> bool {
    value.split(',').all(|candidate| {
        let mut parts = candidate.split_ascii_whitespace();
        let Some(url) = parts.next() else {
            return false;
        };
        let descriptor_ok = parts.next().is_none_or(|d| {
            let num = d.strip_suffix(['w', 'x']).unwrap_or("");
            !num.is_empty()
                && num.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                && num.bytes().filter(|&b| b == b'.').count() <= 1
        });
        descriptor_ok && parts.next().is_none() && allowed(rules, Use::Media, url)
    })
}

/// The CSS functions an SVG presentation attribute may call: colours,
/// transforms, basic shapes, filter functions and arithmetic. None of
/// them loads anything; `url` is checked separately.
const SVG_FUNCTIONS: &[&str] = &[
    "blur",
    "brightness",
    "calc",
    "circle",
    "clamp",
    "color",
    "contrast",
    "drop-shadow",
    "ellipse",
    "grayscale",
    "hsl",
    "hsla",
    "hue-rotate",
    "hwb",
    "inset",
    "invert",
    "lab",
    "lch",
    "matrix",
    "max",
    "min",
    "oklab",
    "oklch",
    "opacity",
    "path",
    "polygon",
    "rgb",
    "rgba",
    "rotate",
    "saturate",
    "scale",
    "scalex",
    "scaley",
    "sepia",
    "skewx",
    "skewy",
    "translate",
    "translatex",
    "translatey",
    "url",
];

/// Whether an SVG presentation attribute's value loads nothing (04 M6,
/// T8.3): every function it calls is in [`SVG_FUNCTIONS`], and every
/// `url(…)` points into the document (`url(#id)`). So `image-set("…")`,
/// `cross-fade(…)`, `image(…)` and `src(…)`, which take a URL as a
/// string, are refused.
pub(crate) fn svg_paint_local(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    // A backslash escape could spell a function name some other way in
    // CSS.
    if lower.contains('\\') {
        return false;
    }
    lower.match_indices('(').all(|(i, _)| {
        let before = lower.get(..i).unwrap_or("");
        let name = before
            .get(
                before
                    .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '-')
                    .len()..,
            )
            .unwrap_or("");
        if !SVG_FUNCTIONS.contains(&name) {
            return false;
        }
        name != "url"
            || lower
                .get(i + 1..)
                .unwrap_or("")
                .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'')
                .starts_with('#')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t8_3_svg_presentation_values_load_nothing() {
        for ok in [
            "url(#a)",
            "url( '#a' )",
            "rgb(1, 2, 3)",
            "translate(10 20) rotate(45)",
            "'Open Sans', sans-serif",
            "drop-shadow(1px 1px 2px rgb(0 0 0))",
            "none",
        ] {
            assert!(svg_paint_local(ok), "{ok}");
        }
        for refused in [
            "url(https://e.example/a.png)",
            "url(x.svg#a)",
            "image-set('https://e.example/t.png' 1x)",
            "-webkit-image-set(\"https://e.example/t.png\" 1x)",
            "cross-fade(url(#a), url(#b))",
            "image(\"https://e.example/t.png\")",
            "src(\"https://e.example/t.png\")",
            "element(#a)",
            "url/**/(x)",
            "(x)",
            "u\\72l(x)",
        ] {
            assert!(!svg_paint_local(refused), "{refused}");
        }
    }

    #[test]
    fn m6_schemes_are_read_as_a_browser_reads_them() {
        for v in [
            "javascript:alert(1)",
            " JaVaScRiPt:alert(1)",
            "java\tscript:alert(1)",
            "java\nscript:x",
            "\u{1}javascript:x",
            "vbscript:x",
            "data:text/html,x",
            "//evil.example/x",
            "\\\\evil.example/x",
            "/\\evil.example/x",
            "/root-relative",
        ] {
            assert!(!allowed(Rules::Module, Use::Link, v), "{v:?}");
        }
        for v in [
            "https://example.org/",
            "HTTP://example.org/",
            "mailto:a@example.org",
            "../../blog/x/",
            "#ann-note-a",
            "x/y:z",
            "",
            "?q=1",
        ] {
            assert!(allowed(Rules::Module, Use::Link, v), "{v:?}");
        }
    }

    #[test]
    fn m6_data_urls_only_for_raster_images_in_module_img() {
        assert!(allowed(
            Rules::Module,
            Use::Image,
            "data:image/png;base64,AAAA"
        ));
        assert!(allowed(Rules::Module, Use::Image, "DATA:image/webp,AAAA"));
        assert!(!allowed(
            Rules::Module,
            Use::Image,
            "data:image/svg+xml,<svg/>"
        ));
        assert!(!allowed(
            Rules::Module,
            Use::Image,
            "data:image/pngx;base64,AA"
        ));
        assert!(!allowed(
            Rules::Module,
            Use::Media,
            "data:image/png;base64,AA"
        ));
        assert!(!allowed(
            Rules::Excerpt,
            Use::Media,
            "data:image/png;base64,AA"
        ));
    }

    #[test]
    fn m6_excerpt_links_are_web_and_media_local() {
        assert!(allowed(Rules::Excerpt, Use::Link, "https://example.org/"));
        assert!(!allowed(Rules::Excerpt, Use::Link, "../local/"));
        assert!(!allowed(Rules::Excerpt, Use::Link, "#x"));
        assert!(allowed(Rules::Excerpt, Use::Media, "media/a.png"));
        assert!(!allowed(
            Rules::Excerpt,
            Use::Media,
            "https://example.org/a.png"
        ));
    }

    #[test]
    fn m6_svg_references_stay_in_the_document() {
        let r = Use::SvgRef { image: false };
        assert!(allowed(Rules::Module, r, "#grad"));
        assert!(!allowed(Rules::Module, r, "other.svg#grad"));
        assert!(!allowed(Rules::Module, r, "data:image/png;base64,AA"));
        let i = Use::SvgRef { image: true };
        assert!(allowed(Rules::Module, i, "data:image/png;base64,AA"));
        assert!(!allowed(Rules::Module, i, "https://example.org/a.png"));
        assert!(svg_paint_local("url(#g) red"));
        assert!(svg_paint_local("URL( '#g' )"));
        assert!(!svg_paint_local("url(https://example.org/x)"));
        assert!(!svg_paint_local("url(#a) url(x.svg#b)"));
        assert!(!svg_paint_local("\\75 rl(x)"));
    }

    #[test]
    fn m6_srcset_candidates_are_each_checked() {
        assert!(srcset_allowed(Rules::Module, "a.png 1x, b.png 2x"));
        assert!(srcset_allowed(Rules::Module, "a.png 480w"));
        assert!(!srcset_allowed(Rules::Module, "a.png 1x, javascript:x 2x"));
        assert!(!srcset_allowed(
            Rules::Module,
            "data:image/png;base64,AA 1x"
        ));
        assert!(!srcset_allowed(Rules::Module, "a.png 1x 2x"));
        assert!(!srcset_allowed(Rules::Module, ""));
    }
}
