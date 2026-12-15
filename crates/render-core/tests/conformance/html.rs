//! A small HTML reader for render-core's own output (AN6; spec §3.2): the
//! markup is well-formed, so this reads tags, attributes, text and comments,
//! decodes the character references render-core writes, and builds a tree.
//! Anything it doesn't understand is an error, never a guess.

/// Elements that never have an end tag.
const VOID: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// Elements whose content is raw text.
const RAW_TEXT: [&str; 2] = ["script", "style"];

/// One node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// An element.
    Element(Element),
    /// Text, with character references decoded.
    Text(String),
    /// A comment's content.
    Comment(String),
}

/// One element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// The tag name, lower case.
    pub name: String,
    /// Attributes in source order, values decoded (`""` for a bare name).
    pub attrs: Vec<(String, String)>,
    /// The children.
    pub children: Vec<Node>,
    /// The byte range of the inner HTML in the parsed string.
    pub inner: (usize, usize),
}

impl Element {
    /// An attribute's value.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Whether the `class` attribute holds `class`.
    pub fn has_class(&self, class: &str) -> bool {
        self.attr("class")
            .is_some_and(|c| c.split_ascii_whitespace().any(|x| x == class))
    }

    /// The concatenated text of every descendant text node.
    pub fn text_content(&self) -> String {
        let mut out = String::new();
        collect_text(&self.children, &mut out);
        out
    }

    /// The child elements.
    pub fn child_elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    /// Every descendant element in document order, `self` excluded.
    pub fn descendants(&self) -> Vec<&Element> {
        let mut out = Vec::new();
        descend(&self.children, &mut out);
        out
    }
}

fn collect_text(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Element(e) => collect_text(&e.children, out),
            Node::Comment(_) => {}
        }
    }
}

fn descend<'a>(nodes: &'a [Node], out: &mut Vec<&'a Element>) {
    for n in nodes {
        if let Node::Element(e) = n {
            out.push(e);
            descend(&e.children, out);
        }
    }
}

/// Every element in a forest, in document order.
pub fn all_elements(nodes: &[Node]) -> Vec<&Element> {
    let mut out = Vec::new();
    descend(nodes, &mut out);
    out
}

/// Decodes the character references render-core writes: `&amp;`, `&lt;`,
/// `&gt;`, `&quot;`, `&apos;` and numeric references (`&#39;`, `&#x27;`).
/// An `&` that starts no reference stays literal; an unknown named
/// reference is an error.
pub fn decode(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(k) = rest.find('&') {
        out.push_str(&rest[..k]);
        rest = &rest[k..];
        let body_len = rest[1..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .unwrap_or(rest.len() - 1);
        let body = &rest[1..1 + body_len];
        if body.is_empty() || !rest[1 + body_len..].starts_with(';') {
            out.push('&');
            rest = &rest[1..];
            continue;
        }
        let ch = match body {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(hex) =
                    body.strip_prefix("#x").or_else(|| body.strip_prefix("#X"))
                {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(dec) = body.strip_prefix('#') {
                    dec.parse::<u32>().ok()
                } else {
                    return Err(format!("unknown character reference &{body};"));
                };
                code.and_then(char::from_u32)
                    .ok_or_else(|| format!("invalid character reference &{body};"))?
            }
        };
        out.push(ch);
        rest = &rest[2 + body_len..];
    }
    out.push_str(rest);
    Ok(out)
}

/// An open element while parsing.
struct Open {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    inner_start: usize,
}

/// A start tag: name, attributes, whether it ends in `/>`, and the offset
/// after its `>`.
type StartTag = (String, Vec<(String, String)>, bool, usize);

/// Parses a start tag at `s[at]` (`<` then a letter).
fn start_tag(s: &str, at: usize) -> Result<StartTag, String> {
    let b = s.as_bytes();
    let mut i = at + 1;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-') {
        i += 1;
    }
    let name = s[at + 1..i].to_ascii_lowercase();
    let mut attrs = Vec::new();
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        match b.get(i) {
            None => return Err(format!("unterminated <{name}> at byte {at}")),
            Some(b'>') => return Ok((name, attrs, false, i + 1)),
            Some(b'/') if b.get(i + 1) == Some(&b'>') => return Ok((name, attrs, true, i + 2)),
            _ => {}
        }
        let n0 = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        if i == n0 {
            return Err(format!("bad attribute in <{name}> at byte {i}"));
        }
        let attr = s[n0..i].to_ascii_lowercase();
        let mut j = i;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if b.get(j) != Some(&b'=') {
            attrs.push((attr, String::new()));
            continue;
        }
        j += 1;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let value;
        match b.get(j) {
            Some(&q) if q == b'"' || q == b'\'' => {
                let close = s[j + 1..]
                    .find(q as char)
                    .ok_or_else(|| format!("unterminated attribute value at byte {j}"))?;
                value = decode(&s[j + 1..j + 1 + close])?;
                i = j + 2 + close;
            }
            _ => {
                let v0 = j;
                while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                    j += 1;
                }
                value = decode(&s[v0..j])?;
                i = j;
            }
        }
        attrs.push((attr, value));
    }
}

fn push(stack: &mut [Open], roots: &mut Vec<Node>, node: Node) {
    match stack.last_mut() {
        Some(open) => open.children.push(node),
        None => roots.push(node),
    }
}

/// Parses well-formed HTML into a forest. Mismatched or unclosed tags are
/// errors.
pub fn parse(s: &str) -> Result<Vec<Node>, String> {
    let mut roots = Vec::new();
    let mut stack: Vec<Open> = Vec::new();
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        let rest = &s[i..];
        if rest.starts_with("<!--") {
            let end = rest
                .find("-->")
                .ok_or_else(|| format!("unterminated comment at byte {i}"))?;
            push(
                &mut stack,
                &mut roots,
                Node::Comment(rest[4..end].to_owned()),
            );
            i += end + 3;
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            let end = rest
                .find('>')
                .ok_or_else(|| format!("unterminated declaration at byte {i}"))?;
            i += end + 1;
        } else if rest.starts_with("</") {
            let end = rest
                .find('>')
                .ok_or_else(|| format!("unterminated end tag at byte {i}"))?;
            let name = rest[2..end].trim().to_ascii_lowercase();
            let open = stack
                .pop()
                .ok_or_else(|| format!("end tag </{name}> at byte {i} closes nothing"))?;
            if open.name != name {
                return Err(format!(
                    "end tag </{name}> at byte {i} doesn't close <{}>",
                    open.name
                ));
            }
            let el = Element {
                name: open.name,
                attrs: open.attrs,
                children: open.children,
                inner: (open.inner_start, i),
            };
            push(&mut stack, &mut roots, Node::Element(el));
            i += end + 1;
        } else if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic())
        {
            let (name, attrs, self_closing, end) = start_tag(s, i)?;
            if self_closing || VOID.contains(&name.as_str()) {
                let el = Element {
                    name,
                    attrs,
                    children: Vec::new(),
                    inner: (end, end),
                };
                push(&mut stack, &mut roots, Node::Element(el));
                i = end;
            } else if RAW_TEXT.contains(&name.as_str()) {
                let close = format!("</{name}");
                let len = s[end..]
                    .to_ascii_lowercase()
                    .find(&close)
                    .ok_or_else(|| format!("unclosed <{name}> at byte {i}"))?;
                let gt = s[end + len..]
                    .find('>')
                    .ok_or_else(|| format!("unterminated </{name}>"))?;
                let el = Element {
                    name,
                    attrs,
                    children: vec![Node::Text(s[end..end + len].to_owned())],
                    inner: (end, end + len),
                };
                push(&mut stack, &mut roots, Node::Element(el));
                i = end + len + gt + 1;
            } else {
                stack.push(Open {
                    name,
                    attrs,
                    children: Vec::new(),
                    inner_start: end,
                });
                i = end;
            }
        } else {
            // Text runs to the next tag; `rest` doesn't start with `<` here,
            // and its first character may be several bytes long.
            let len = rest.find('<').unwrap_or(rest.len());
            push(&mut stack, &mut roots, Node::Text(decode(&rest[..len])?));
            i += len;
        }
    }
    if let Some(open) = stack.last() {
        return Err(format!("<{}> is never closed", open.name));
    }
    Ok(roots)
}
