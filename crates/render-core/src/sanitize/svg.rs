//! Uploaded SVG files (01 §3.4; 04 M6, T8.3; phase 09 decision C).
//!
//! A browser reads an `.svg` file as XML, so the `svg` profile reads it as
//! XML too: roxmltree, strict, with no DTD. A DOCTYPE with only a public or
//! system identifier (what drawing programs write) is allowed and has no
//! effect; one with an internal subset is refused, as is anything that
//! isn't well-formed or whose root isn't `<svg>` in the SVG namespace
//! (E-SVG). The output is XML.

use html5ever::tendril::StrTendril;
use html5ever::{Attribute, LocalName, Namespace, QualName, ns};
use roxmltree::{Document, Node, ParsingOptions};

use super::tree::{Caps, DOCUMENT, Data, NodeId, Tree};

/// Why an SVG file can't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadError {
    /// Not something the `svg` profile accepts (E-SVG).
    Refused(String),
    /// Over the tree's node or depth cap (E-BUDGET).
    Budget,
    /// Over roxmltree's own node limit, the same cap (E-BUDGET).
    ParserNodes,
    /// More `xmlns` declarations than [`super::MAX_SVG_NAMESPACES`]
    /// (E-BUDGET).
    Namespaces,
}

pub(super) const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
pub(super) const XHTML_NS: &str = "http://www.w3.org/1999/xhtml";
pub(super) const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

/// The namespace declarations the writer puts on the root.
pub(crate) fn root_declarations(uses_xlink: bool) -> String {
    let mut d = format!(" xmlns=\"{SVG_NS}\"");
    if uses_xlink {
        d.push_str(&format!(" xmlns:xlink=\"{XLINK_NS}\""));
    }
    d
}

fn namespace(uri: Option<&str>) -> Namespace {
    match uri {
        None => ns!(),
        Some(SVG_NS) => ns!(svg),
        Some(XLINK_NS) => ns!(xlink),
        Some(XHTML_NS) => ns!(html),
        Some(MATHML_NS) => ns!(mathml),
        Some(other) => Namespace::from(other),
    }
}

/// Whether some `<!DOCTYPE` in the text has an internal subset (`[`), or
/// isn't closed.
fn internal_subset(text: &str) -> bool {
    let mut rest = text;
    while let Some(i) = rest.find("<!DOCTYPE") {
        rest = &rest[i + "<!DOCTYPE".len()..];
        let mut quote: Option<char> = None;
        let mut closed = false;
        for c in rest.chars() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '[') => return true,
                (None, '>') => {
                    closed = true;
                    break;
                }
                _ => {}
            }
        }
        if !closed {
            return true;
        }
    }
    false
}

/// Reads an SVG file into a [`Tree`] whose document holds the `<svg>`
/// root.
pub(crate) fn read(text: &str, caps: Caps) -> Result<Tree, ReadError> {
    if internal_subset(text) {
        return Err(ReadError::Refused(
            "the file has a DOCTYPE with an internal subset (entity or element declarations)"
                .to_owned(),
        ));
    }
    if text.matches("xmlns").count() > super::MAX_SVG_NAMESPACES {
        return Err(ReadError::Namespaces);
    }
    let opts = ParsingOptions {
        allow_dtd: text.contains("<!DOCTYPE"),
        // roxmltree counts its nodes (elements, text, comments and
        // processing instructions; not attributes, which the pre-scan
        // counts), the document node among them. This bounds its own
        // memory at the tree's cap.
        nodes_limit: u32::try_from(caps.nodes.saturating_add(1)).unwrap_or(u32::MAX),
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(text, opts).map_err(|e| {
        if matches!(e, roxmltree::Error::NodesLimitReached) {
            ReadError::ParserNodes
        } else {
            ReadError::Refused(format!("the file isn't well-formed XML: {e}"))
        }
    })?;
    let root = doc.root_element();
    if root.tag_name().namespace() != Some(SVG_NS) || root.tag_name().name() != "svg" {
        return Err(ReadError::Refused(
            "the file's root element isn't `<svg>` in the SVG namespace".to_owned(),
        ));
    }
    let mut tree = Tree::new();
    let mut stack: Vec<(Node<'_, '_>, NodeId)> = vec![(root, DOCUMENT)];
    while let Some((node, parent)) = stack.pop() {
        let data = if node.is_element() {
            let name = QualName::new(
                None,
                namespace(node.tag_name().namespace()),
                LocalName::from(node.tag_name().name()),
            );
            let attrs = node
                .attributes()
                .map(|a| Attribute {
                    name: QualName::new(None, namespace(a.namespace()), LocalName::from(a.name())),
                    value: StrTendril::from_slice(a.value()),
                })
                .collect();
            // roxmltree keeps no positions without its `positions`
            // feature, so E-POLICY on an SVG file names no line.
            Data::Element {
                name,
                attrs,
                template: None,
                line: 0,
                html_point: false,
            }
        } else if node.is_text() {
            Data::Text(StrTendril::from_slice(node.text().unwrap_or("")))
        } else {
            Data::Other
        };
        let is_element = matches!(data, Data::Element { .. });
        let id = tree.push(parent, data, caps).ok_or(ReadError::Budget)?;
        if is_element {
            // Reversed, so the stack pops children in document order.
            let children: Vec<_> = node.children().collect();
            stack.extend(children.into_iter().rev().map(|c| (c, id)));
        }
    }
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e_svg_internal_subsets_are_found_in_any_doctype() {
        assert!(!internal_subset("<svg/>"));
        assert!(!internal_subset(
            r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><svg/>"#
        ));
        assert!(internal_subset(r#"<!DOCTYPE svg [<!ENTITY a "b">]><svg/>"#));
        assert!(!internal_subset(r#"<!DOCTYPE svg PUBLIC "[" "x"><svg/>"#));
        assert!(internal_subset(
            "<!-- <!DOCTYPE svg> --><!DOCTYPE svg [ ]><svg/>"
        ));
        assert!(internal_subset("<!DOCTYPE svg"));
    }

    /// roxmltree's own node limit is the tree's cap: comments and
    /// processing instructions stop it before its memory passes the cap
    /// (04 M9; phase 09 security review). The document node is the `+ 1`.
    #[test]
    fn m9_roxmltree_stops_at_the_node_cap() {
        let caps = Caps {
            nodes: 50,
            depth: 16,
        };
        let file = |n: usize| {
            format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\">{}</svg>",
                "<?a?>".repeat(n)
            )
        };
        // The `<svg>` and 49 processing instructions: 50 nodes.
        assert!(!matches!(
            read(&file(49), caps),
            Err(ReadError::ParserNodes)
        ));
        assert!(matches!(read(&file(50), caps), Err(ReadError::ParserNodes)));
    }
}
