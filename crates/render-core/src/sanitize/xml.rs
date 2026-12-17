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
//! - an element or attribute in the XHTML, SVG or MathML namespace;
//! - an `xml-stylesheet` processing instruction (target compared without
//!   case);
//! - a DOCTYPE, whose entities and default attributes could add either;
//! - an encoding other than UTF-8, which a browser could decode
//!   differently from this check;
//! - anything that isn't well-formed XML.
//!
//! The file is read with roxmltree under the sanitizer's caps, as the
//! `svg` profile reads an SVG file: the [`super::scan`] pre-scan, the
//! `xmlns` cap and roxmltree's node limit (04 M9). Atom `type="html"`
//! content, escaped or in CDATA, is text in XML and passes.

use roxmltree::{Document, ParsingOptions};

use super::svg::{MATHML_NS, SVG_NS, XHTML_NS};
use super::{LIMITS, MAX_SVG_NAMESPACES, budget, check_size, too_many_nodes};
use crate::diag::rc_error;
use model::Diagnostic;

/// An `.xml` aux file that a browser could run script from, or that the
/// check can't read (04 M7, T4.3; phase 12 security review).
pub const E_AUX_CONTENT: &str = "E-AUX-CONTENT";

fn refused(why: impl Into<String>) -> Box<Diagnostic> {
    Box::new(rc_error(E_AUX_CONTENT, why))
}

/// The namespaces whose elements a browser renders, or runs script
/// from, in an XML document.
fn active_namespace(ns: Option<&str>) -> Option<&'static str> {
    match ns {
        Some(XHTML_NS) => Some("XHTML"),
        Some(SVG_NS) => Some("SVG"),
        Some(MATHML_NS) => Some("MathML"),
        _ => None,
    }
}

/// The `encoding` of the XML declaration at the start of `text`, if it
/// has one. roxmltree has already checked the declaration's syntax.
fn declared_encoding(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("<?xml")?;
    if !rest.starts_with([' ', '\t', '\r', '\n']) {
        return None;
    }
    let decl = &rest[..rest.find("?>")?];
    let after = decl[decl.find("encoding")? + "encoding".len()..]
        .trim_start()
        .strip_prefix('=')?
        .trim_start();
    let quote = after.chars().next()?;
    let value = after.get(1..)?;
    Some(&value[..value.find(quote)?])
}

/// Checks one `.xml` aux file: `E-AUX-CONTENT` for each case the module
/// header lists, `E-BUDGET` past the sanitizer's caps.
pub(crate) fn check_xml_aux(bytes: &[u8]) -> Result<(), Box<Diagnostic>> {
    let text = std::str::from_utf8(bytes).map_err(|_| refused("the file isn't valid UTF-8"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    check_size(text, LIMITS)?;
    if text.matches("xmlns").count() > MAX_SVG_NAMESPACES {
        return Err(budget(format!(
            "the file declares more than {MAX_SVG_NAMESPACES} namespaces (`xmlns`)"
        )));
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
        e => refused(format!("the file isn't well-formed XML: {e}")),
    })?;
    if let Some(encoding) = declared_encoding(text)
        && !encoding.eq_ignore_ascii_case("utf-8")
    {
        return Err(refused(format!(
            "the file declares the encoding '{encoding}'; only UTF-8 is published"
        )));
    }
    for node in doc.descendants() {
        if let Some(pi) = node.pi()
            && pi.target.eq_ignore_ascii_case("xml-stylesheet")
        {
            return Err(refused(
                "the file has an `xml-stylesheet` instruction, which would make a browser \
                 apply a stylesheet or XSLT to it",
            ));
        }
        if !node.is_element() {
            continue;
        }
        let name = node.tag_name();
        if let Some(which) = active_namespace(name.namespace()) {
            return Err(refused(format!(
                "the element <{}> is in the {which} namespace, which a browser renders \
                 and can run script from",
                name.name()
            )));
        }
        for a in node.attributes() {
            if let Some(which) = active_namespace(a.namespace()) {
                return Err(refused(format!(
                    "the attribute {} on <{}> is in the {which} namespace",
                    a.name(),
                    name.name()
                )));
            }
        }
    }
    Ok(())
}
