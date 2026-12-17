//! The check on a module's `.xml` aux files (04 M7, T4.3; phase 12
//! security review, accepted 2026-12-17).
//!
//! The host publishes aux files as they are, and a browser that opens an
//! `.xml` file from the site runs script in it on the site's origin, with
//! no CSP: an element in the XHTML or SVG namespace (`<h:script>`, an SVG
//! `<script>` or handler), XHTML inside MathML, or an XSLT that
//! `<?xml-stylesheet?>` names. A feed or sitemap needs none of these, so
//! the check refuses:
//!
//! - a namespace declaration, used or not, of the XHTML, SVG or MathML
//!   namespace, and a prefix bound to the empty URI (roxmltree binds it,
//!   libxml2 skips it and keeps the outer binding, so the two would read
//!   different namespaces; follow-up review);
//! - a processing instruction whose target starts with `xml` in any case
//!   (reserved, XML 1.0 §2.6): `xml-stylesheet`, and look-alikes of the
//!   XML declaration that a browser's encoding sniff reads;
//! - a DOCTYPE, whose entities and default attributes could add either;
//! - an encoding other than UTF-8, sniffed as browsers sniff it, or more
//!   than one byte order mark, since a browser could decode the bytes
//!   differently from this check;
//! - anything that isn't well-formed XML.
//!
//! The file is read with roxmltree under the sanitizer's caps, as the
//! `svg` profile reads an SVG file: the [`super::scan`] pre-scan, an
//! `xmlns` cap and roxmltree's node limit (04 M9). Atom `type="html"`
//! content, escaped or in CDATA, is text in XML and passes.

use roxmltree::{Document, ParsingOptions};

use super::svg::{MATHML_NS, SVG_NS, XHTML_NS};
use super::{LIMITS, budget, check_size, too_many_nodes};
use crate::diag::rc_error;
use model::Diagnostic;

/// An `.xml` aux file that a browser could run script from, or that the
/// check can't read (04 M7, T4.3; phase 12 security review).
pub const E_AUX_CONTENT: &str = "E-AUX-CONTENT";

/// The most `xmlns` declarations an `.xml` aux file may carry (04 M9).
/// roxmltree copies the bindings in scope into each element that declares
/// one, and each element's in-scope bindings are checked, so both memory
/// and time grow with declarations; feeds and sitemaps use a handful.
/// Only declarations in start tags count ([`count_declarations`]), not
/// escaped markup in a feed's content (follow-up review).
pub(crate) const MAX_XML_AUX_NAMESPACES: usize = 32;

/// The longest name or value a message quotes, in characters.
const SHOWN_CHARS: usize = 64;

fn refused(why: impl Into<String>) -> Box<Diagnostic> {
    Box::new(rc_error(E_AUX_CONTENT, why))
}

/// `s`, cut to [`SHOWN_CHARS`] for a message.
fn shown(s: &str) -> String {
    match s.char_indices().nth(SHOWN_CHARS) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}

/// The namespaces whose elements a browser renders, or runs script
/// from, in an XML document.
fn active_namespace(uri: &str) -> Option<&'static str> {
    match uri {
        XHTML_NS => Some("XHTML"),
        SVG_NS => Some("SVG"),
        MATHML_NS => Some("MathML"),
        _ => None,
    }
}

/// The `xmlns` attributes in `text`'s start tags, read the way an XML
/// parser reads them: text (escaped markup such as `&lt;math xmlns=…`
/// included), comments, CDATA sections, processing instructions and
/// quoted attribute values hold none. On input that isn't well-formed the
/// count may differ from roxmltree's past the first error, where roxmltree
/// stops. A name that only starts with `xmlns` counts too, which can only
/// refuse more. Linear: each step moves forward.
fn count_declarations(text: &str) -> usize {
    let b = text.as_bytes();
    let skip_to = |from: usize, end: &str| {
        text.get(from..)
            .and_then(|r| r.find(end))
            .map_or(b.len(), |e| from + e + end.len())
    };
    let mut i = 0;
    let mut n = 0;
    while let Some(off) = text.get(i..).and_then(|r| r.find('<')) {
        i += off;
        let rest = b.get(i..).unwrap_or_default();
        if rest.starts_with(b"<!--") {
            i = skip_to(i + 4, "-->");
        } else if rest.starts_with(b"<![CDATA[") {
            i = skip_to(i + 9, "]]>");
        } else if rest.starts_with(b"<?") {
            i = skip_to(i + 2, "?>");
        } else if rest.starts_with(b"<!") || rest.starts_with(b"</") {
            i = skip_to(i + 2, ">");
        } else {
            // A start tag, to its `>` outside quotes (XML allows `>` in a
            // quoted value).
            i += 1;
            let mut quote = None;
            let mut after_space = false;
            while let Some(&c) = b.get(i) {
                i += 1;
                if let Some(q) = quote {
                    if c == q {
                        quote = None;
                    }
                    after_space = false;
                    continue;
                }
                match c {
                    b'"' | b'\'' => quote = Some(c),
                    b'>' => break,
                    b' ' | b'\t' | b'\r' | b'\n' => {
                        after_space = true;
                        continue;
                    }
                    _ if after_space && b.get(i - 1..).is_some_and(|r| r.starts_with(b"xmlns")) => {
                        n += 1;
                    }
                    _ => {}
                }
                after_space = false;
            }
        }
    }
    n
}

/// The encoding a browser reads from the start of `text` (after the byte
/// order mark): Chromium and WebKit check only that it starts with
/// `<?xml`, then take the first `encoding` before the first `>`, an `=`
/// and a quoted value. `Err` when `encoding` is there but no value can
/// be read, which fails closed.
fn sniffed_encoding(text: &str) -> Result<Option<&str>, ()> {
    if !text.starts_with("<?xml") {
        return Ok(None);
    }
    let region = &text[..text.find('>').unwrap_or(text.len())];
    let Some(at) = region.find("encoding") else {
        return Ok(None);
    };
    let ws: &[char] = &[' ', '\t', '\r', '\n'];
    let after = region[at + "encoding".len()..]
        .trim_start_matches(ws)
        .strip_prefix('=')
        .ok_or(())?
        .trim_start_matches(ws);
    let quote = after
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\''))
        .ok_or(())?;
    let value = &after[1..];
    value.find(quote).map(|end| Some(&value[..end])).ok_or(())
}

/// Checks one `.xml` aux file: `E-AUX-CONTENT` for each case the module
/// header lists, `E-BUDGET` past the sanitizer's caps.
pub(crate) fn check_xml_aux(bytes: &[u8]) -> Result<(), Box<Diagnostic>> {
    let text = std::str::from_utf8(bytes).map_err(|_| refused("the file isn't valid UTF-8"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.starts_with('\u{feff}') {
        return Err(refused(
            "the file starts with more than one byte order mark",
        ));
    }
    check_size(text, LIMITS)?;
    if count_declarations(text) > MAX_XML_AUX_NAMESPACES {
        return Err(budget(format!(
            "the file declares more than {MAX_XML_AUX_NAMESPACES} namespaces (`xmlns`)"
        )));
    }
    match sniffed_encoding(text) {
        Ok(None) => {}
        Ok(Some(e)) if e.eq_ignore_ascii_case("utf-8") => {}
        Ok(Some(e)) => {
            return Err(refused(format!(
                "the file declares the encoding '{}'; only UTF-8 is published",
                shown(e)
            )));
        }
        Err(()) => {
            return Err(refused(
                "the file's encoding declaration can't be read; only UTF-8 is published",
            ));
        }
    }
    // Chromium sniffs up to the first `>`, Gecko up to `?>`: a declaration
    // with a `>` inside a value would show them different text
    // (follow-up review). roxmltree doesn't check the values.
    if text.starts_with("<?xml") && text.find('>') != text.find("?>").map(|e| e + 1) {
        return Err(refused(
            "the file's XML declaration has a `>` inside it; browsers would read it differently",
        ));
    }
    let opts = ParsingOptions {
        allow_dtd: false,
        // As in `svg::read`: roxmltree's own count, the document node
        // among them, bounds its memory at the tree's cap.
        nodes_limit: u32::try_from(LIMITS.nodes.saturating_add(1)).unwrap_or(u32::MAX),
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(text, opts).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => too_many_nodes(LIMITS),
        roxmltree::Error::DtdDetected => refused("the file has a DOCTYPE"),
        e => refused(format!(
            "the file isn't well-formed XML at {}: {}",
            e.pos(),
            shown(&e.to_string())
        )),
    })?;
    for node in doc.descendants() {
        if let Some(pi) = node.pi() {
            let target = pi.target.get(..3).unwrap_or_default();
            if pi.target.eq_ignore_ascii_case("xml-stylesheet") {
                return Err(refused(
                    "the file has an `xml-stylesheet` instruction, which would make a \
                     browser apply a stylesheet or XSLT to it",
                ));
            }
            if target.eq_ignore_ascii_case("xml") {
                return Err(refused(format!(
                    "the file has a processing instruction '{}', a target reserved by XML",
                    shown(pi.target)
                )));
            }
            continue;
        }
        if !node.is_element() {
            continue;
        }
        // Every binding in scope, so a declaration nothing uses counts
        // too, and descendants() meets the declaring element first. An
        // element that declares nothing shares its parent's bindings,
        // and there are at most MAX_XML_AUX_NAMESPACES of them.
        // A backstop for the count above: an element never has more
        // bindings in scope than there are declarations.
        if node.namespaces().len() > MAX_XML_AUX_NAMESPACES {
            return Err(budget(format!(
                "an element has more than {MAX_XML_AUX_NAMESPACES} namespaces in scope"
            )));
        }
        for ns in node.namespaces() {
            if let Some(which) = active_namespace(ns.uri()) {
                return Err(refused(format!(
                    "the element <{}> declares the {which} namespace, which a browser \
                     renders and can run script from",
                    shown(node.tag_name().name())
                )));
            }
            if ns.name().is_some() && ns.uri().is_empty() {
                return Err(refused(format!(
                    "the element <{}> binds the prefix '{}' to an empty namespace, which \
                     browsers read differently",
                    shown(node.tag_name().name()),
                    shown(ns.name().unwrap_or_default())
                )));
            }
        }
    }
    Ok(())
}
