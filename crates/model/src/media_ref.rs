//! What a picture's or file's address in an entry names (R6, 01 §3.4; 04
//! M8, M12(a)).
//!
//! render-core's publish view, copy plan and preview, and the service, when
//! an entry's media move with it (DEC-35, 01 §5.1), all read an address
//! here, so what is carried, copied and moved agree.

use crate::entry::SOURCE_DIR;
use crate::path::SafePath;

/// Whether `s` starts with a URL scheme (`[A-Za-z][A-Za-z0-9+.-]*:`).
fn has_scheme(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decodes `%XX` escapes; `None` for a malformed escape or invalid UTF-8.
pub fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        if c == b'%' {
            let hi = hex(*b.get(i + 1)?)?;
            let lo = hex(*b.get(i + 2)?)?;
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(c);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Whether a media destination names something other than a file of the
/// site's own: empty once a query or fragment is dropped, absolute (`/`,
/// `\`) or with a URL scheme (`https:`, `data:`), also after decoding.
/// The copy plan leaves these alone; any other destination must resolve
/// (phase 13).
pub fn is_external(dest: &str) -> bool {
    let dest = dest.split(['#', '?']).next().unwrap_or_default();
    if dest.is_empty() || dest.starts_with(['/', '\\']) || has_scheme(dest) {
        return true;
    }
    percent_decode(dest).is_some_and(|d| d.starts_with(['/', '\\']) || has_scheme(&d))
}

/// Resolves a media destination against the entry file's folder; `None`
/// when it isn't a relative path inside `_source/`.
pub fn resolve(entry_file: &str, dest: &str) -> Option<String> {
    let dest = dest.split(['#', '?']).next().unwrap_or_default();
    if dest.is_empty() || dest.starts_with(['/', '\\']) || has_scheme(dest) {
        return None;
    }
    let dest = percent_decode(dest)?;
    // Again after decoding: `%2Fx.png` is `/x.png`, which browsers and the
    // copy plan resolve from the site root, not the entry's folder
    // (security review finding 5, 04 M12, T6.9).
    if dest.starts_with(['/', '\\']) || has_scheme(&dest) {
        return None;
    }
    let mut segs: Vec<&str> = entry_file.split('/').collect();
    segs.pop(); // the entry file's name
    // An entry's media sit in its own source directory (R6, 01 §3.4,
    // 04 M8: "within the entry directory"); `..` may not climb above it.
    let floor = segs.len();
    for seg in dest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if segs.len() <= floor {
                    return None; // would leave the entry's directory
                }
                segs.pop();
            }
            s => segs.push(s),
        }
    }
    if segs.first() != Some(&SOURCE_DIR) || segs.len() < 2 {
        return None;
    }
    // L5 (phase 13; 04 M8, M12(a)): a top-level entry's folder is
    // `_source/`, which holds `_site/`, other entries' folders and drafts,
    // so its media are one file there, not `_`-prefixed and not `.md`.
    if floor == 1 {
        match segs.as_slice() {
            [_, name] if !name.starts_with('_') && !is_markdown(name) => {}
            _ => return None,
        }
    }
    let path = segs.join("/");
    SafePath::parse(&path).ok().map(|p| p.as_str().to_owned())
}

/// Whether `path` names a Markdown file, which is never media.
pub fn is_markdown(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"))
}

/// The address that names `file`, a path relative to the entry's folder,
/// and nothing else: `%`, `#`, `?` and spaces are written as escapes.
pub fn address_of(file: &str) -> String {
    let mut out = String::with_capacity(file.len());
    for c in file.chars() {
        match c {
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            ' ' => out.push_str("%20"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m12_resolve_relative_media() {
        let f = "_source/blog/on-margins.md";
        assert_eq!(
            resolve(f, "margin.png").as_deref(),
            Some("_source/blog/margin.png")
        );
        assert_eq!(
            resolve(f, "./a/b.png#x").as_deref(),
            Some("_source/blog/a/b.png")
        );
        assert_eq!(
            resolve(f, "./a/../c.png?v=1").as_deref(),
            Some("_source/blog/c.png")
        );
        assert_eq!(
            resolve(f, "my%20pic.png").as_deref(),
            Some("_source/blog/my pic.png")
        );
        assert_eq!(
            resolve("_source/index.md", "cover.png").as_deref(),
            Some("_source/cover.png")
        );
        assert_eq!(
            resolve(f, "draft%2Emd").as_deref(),
            Some("_source/blog/draft.md")
        );
        for bad in [
            "",
            "#top",
            "/abs.png",
            "//host/x.png",
            "\\x.png",
            "https://example.org/x.png",
            "data:image/png;base64,AA",
            "cite:smith2020",
            "tx:e1#a",
            "../../x.png",
            // R6, 01 §3.4, 04 M8: never above the entry's own directory.
            "../img/c.png",
            "..%2Fx.png",
            "a/../../x.png",
            "../../../etc/passwd",
            "%zz.png",
            "a/.git/config",
            "%2Fx.png",
            "%5Cx.png",
            "%2e%2e/%2e%2e/x.png",
            "https%3A//example.org/x.png",
        ] {
            assert_eq!(resolve(f, bad), None, "{bad}");
        }
    }

    /// L5 (phase 13; 04 M8, M12(a)): a top-level entry's folder is
    /// `_source/` itself, so its media are one file there: not in a
    /// subfolder (another entry's media or `_site/`), not `_`-prefixed and
    /// not `.md` (a draft). Deeper entries keep their subfolders.
    #[test]
    fn l5_top_level_media_are_one_segment() {
        for top in ["_source/index.md", "_source/about.md"] {
            assert_eq!(
                resolve(top, "cover.png").as_deref(),
                Some("_source/cover.png")
            );
            assert_eq!(
                resolve(top, "./a/../cover.png?x").as_deref(),
                Some("_source/cover.png")
            );
            for bad in [
                "blog/a.png",
                "_site/config.toml",
                "_hidden.png",
                "draft.md",
                "Draft.MD",
                "draft%2Emd",
                "blog%2Fa.png",
                "media/cover.png",
            ] {
                assert_eq!(resolve(top, bad), None, "{top}: {bad}");
            }
        }
        assert_eq!(
            resolve("_source/blog/x.md", "img/a.png").as_deref(),
            Some("_source/blog/img/a.png")
        );
        assert_eq!(
            resolve("_source/blog/x.md", "_a.png").as_deref(),
            Some("_source/blog/_a.png")
        );
    }

    /// DEC-35: a moved file's new address names that file.
    #[test]
    fn dec35_address_of_a_file_resolves_to_it() {
        for file in [
            "a.png",
            "img/my pic-2.png",
            "50%.png",
            "a#1.png",
            "caf\u{e9}.png",
        ] {
            assert_eq!(
                resolve("_source/blog/x.md", &address_of(file)).as_deref(),
                Some(format!("_source/blog/{file}").as_str())
            );
        }
    }

    #[test]
    fn m12_markdown_extension() {
        assert!(is_markdown("_source/a.md"));
        assert!(is_markdown("_source/a.MD"));
        assert!(!is_markdown("_source/a.png"));
    }
}
