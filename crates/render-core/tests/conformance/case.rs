//! The `.case` format (spec §5.2), read exactly as the reference checker's
//! `read_case` reads it, and the few envelope helpers the runner needs to
//! prepare inputs (spec §1.3, §1.10 layer 1). The cases are read in place
//! from `planning/design/annotation_ref/cases/` and never copied or edited
//! (rule `planning-docs.md`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// One case file.
#[derive(Debug, Clone)]
pub struct Case {
    /// The file name without `.case`, which the oracle reports.
    pub name: String,
    /// The headers before the first section (`name`, `covers`, `canonical`,
    /// `kind`, `source-file`, `style`).
    pub head: BTreeMap<String, String>,
    /// The sections (`source`, `coverage`, `canonical`, `expect`), trailing
    /// empty lines trimmed and ending in one `\n`; `source` comes from
    /// `source-file` when that header is set.
    pub sections: BTreeMap<String, String>,
}

impl Case {
    /// The IDs in the `covers` header.
    pub fn covers(&self) -> Vec<String> {
        self.head
            .get("covers")
            .map(|c| c.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// `kind: model` (spec §5.4).
    pub fn is_model(&self) -> bool {
        self.head.get("kind").map(String::as_str) == Some("model")
    }

    /// `canonical: yes`.
    pub fn canonical_yes(&self) -> bool {
        self.head.get("canonical").map(String::as_str) == Some("yes")
    }

    /// The site citation style (`style:`, default `chicago`; B4).
    pub fn style(&self) -> &str {
        self.head.get("style").map_or("chicago", String::as_str)
    }

    /// A section's text.
    pub fn section(&self, name: &str) -> Option<&str> {
        self.sections.get(name).map(String::as_str)
    }
}

/// Reads a text file as Python's `open(path, encoding="utf-8").read()`
/// does: universal newlines, so `\r\n` and `\r` become `\n`.
fn read_text(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// A `----- NAME` section line (`re.fullmatch(r"----- (\w+)", line)`).
fn section_name(line: &str) -> Option<&str> {
    let name = line.strip_prefix("----- ")?;
    let word = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    word.then_some(name)
}

/// Parses a case's text (spec §5.2, `annref.py read_case`). `dir` is the
/// case's folder, for `source-file`.
pub fn parse_case(name: &str, raw: &str, dir: &Path) -> Result<Case, String> {
    let mut head = BTreeMap::new();
    let mut raw_sections: Vec<(String, Vec<&str>)> = Vec::new();
    for line in raw.split('\n') {
        if let Some(section) = section_name(line) {
            // A repeated section starts over, as in the oracle's dict.
            raw_sections.retain(|(n, _)| n != section);
            raw_sections.push((section.to_owned(), Vec::new()));
        } else if let Some((_, lines)) = raw_sections.last_mut() {
            lines.push(line);
        } else if let Some((k, v)) = line.split_once(':') {
            head.insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    let mut sections = BTreeMap::new();
    for (section, mut lines) in raw_sections {
        while lines.last() == Some(&"") {
            lines.pop();
        }
        sections.insert(section, format!("{}\n", lines.join("\n")));
    }
    if let Some(file) = head.get("source-file") {
        sections.insert("source".to_owned(), read_text(&dir.join(file))?);
    }
    Ok(Case {
        name: name.to_owned(),
        head,
        sections,
    })
}

/// Every `*.case` file in `dir`, sorted by file name (`annref.py test`).
pub fn read_cases(dir: &Path) -> Result<Vec<Case>, String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        if path.extension().is_some_and(|x| x == "case") {
            files.push(path);
        }
    }
    files.sort();
    files
        .iter()
        .map(|path| {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            parse_case(&name, &read_text(path)?, dir)
        })
        .collect()
}

// --- Envelope helpers (spec §1.3, §1.10 layer 1) ------------------------------

/// The source as render-core reads it: one leading BOM dropped and CRLF
/// turned into LF (spec §1.9 rule 1, `parse_envelope`).
pub fn normalize(src: &str) -> String {
    let src = src.replace("\r\n", "\n");
    match src.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => src,
    }
}

/// The front matter's line range `(open, close)` (indices of the two `+++`
/// lines), if the source starts with one that is closed.
fn front_matter(lines: &[&str]) -> Option<(usize, usize)> {
    if lines.first() != Some(&"+++") {
        return None;
    }
    let close = lines.iter().skip(1).position(|l| *l == "+++")? + 1;
    Some((0, close))
}

/// The value of a top-level `id = "…"` in the front matter, if any.
fn existing_id(lines: &[&str]) -> Option<String> {
    for line in lines {
        let t = line.trim_start();
        if t.starts_with('[') {
            return None;
        }
        let Some((key, value)) = t.split_once('=') else {
            continue;
        };
        if matches!(key.trim(), "id" | "\"id\"" | "'id'") {
            let v = value.trim();
            let unquoted = v
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(v);
            return Some(unquoted.to_owned());
        }
    }
    None
}

/// The entry ID the runner gives a case's source for `render-preview`
/// (phase 08 decision C): the source's own `id` if it has one, otherwise
/// `fallback`, written as the first front matter line (a front matter is
/// added when there is none). Returns the source to load and the ID.
pub fn with_id(src: &str, fallback: &str) -> (String, String) {
    let src = normalize(src);
    let lines: Vec<&str> = src.split('\n').collect();
    match front_matter(&lines) {
        Some((open, close)) => {
            let inner = lines.get(open + 1..close).unwrap_or_default();
            if let Some(id) = existing_id(inner) {
                return (src, id);
            }
            let rest = src.strip_prefix("+++\n").unwrap_or(&src);
            (
                format!("+++\nid = \"{fallback}\"\n{rest}"),
                fallback.to_owned(),
            )
        }
        None if src.starts_with("+++\n") => (src, fallback.to_owned()),
        None => (
            format!("+++\nid = \"{fallback}\"\n+++\n{src}"),
            fallback.to_owned(),
        ),
    }
}

/// A part fence `::: name` (spec §1.10 `Open`).
fn fence(line: &str) -> Option<&str> {
    let name = line.strip_prefix("::: ")?;
    matches!(
        name,
        "title" | "subtitle" | "body" | "notes" | "references" | "excerpts"
    )
    .then_some(name)
}

/// One part: its name, its line range in the normalized source (fence to
/// closing `:::`), and its text (unescaped content lines, each ending in
/// `\n`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// `title`, `body`, …
    pub name: String,
    /// Index of the `::: name` line.
    pub open: usize,
    /// Index of the closing `:::` line.
    pub close: usize,
    /// The part's text (spec §1.10: a content line matching `\+:::` loses
    /// its first `\`).
    pub text: String,
}

/// The parts of a well-formed source, in file order. A structural problem
/// is an `Err` (the runner only splits sources that render-core accepted).
pub fn split_parts(src: &str) -> Result<Vec<Part>, String> {
    let src = normalize(src);
    let mut lines: Vec<&str> = src.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let mut i = front_matter(&lines).map_or(0, |(_, close)| close + 1);
    let mut parts = Vec::new();
    while let Some(line) = lines.get(i) {
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        let name = fence(line).ok_or_else(|| format!("line {}: not a part fence", i + 1))?;
        let open = i;
        let mut text = String::new();
        i += 1;
        loop {
            let line = lines
                .get(i)
                .ok_or_else(|| format!("part '{name}' is not closed"))?;
            if *line == ":::" {
                break;
            }
            let unescaped = match line.find(|c| c != '\\') {
                Some(k) if k > 0 && line[k..].starts_with(":::") => &line[1..],
                _ => line,
            };
            text.push_str(unescaped);
            text.push('\n');
            i += 1;
        }
        parts.push(Part {
            name: name.to_owned(),
            open,
            close: i,
            text,
        });
        i += 1;
    }
    Ok(parts)
}

/// The source without the named part, and that part's text.
pub fn remove_part(src: &str, name: &str) -> Result<(String, Option<String>), String> {
    let src = normalize(src);
    let parts = split_parts(&src)?;
    let Some(part) = parts.iter().find(|p| p.name == name) else {
        return Ok((src, None));
    };
    let kept: Vec<&str> = src
        .split('\n')
        .enumerate()
        .filter(|(i, _)| *i < part.open || *i > part.close)
        .map(|(_, l)| l)
        .collect();
    Ok((kept.join("\n"), Some(part.text.clone())))
}

/// The notes part's definitions `[^ID]: content` (spec §1.5), content
/// trimmed, in file order.
pub fn note_definitions(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut notes = Vec::new();
    for line in text.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let rest = line
            .strip_prefix("[^")
            .ok_or_else(|| format!("not a note definition: {line:?}"))?;
        let (id, content) = rest
            .split_once("]:")
            .ok_or_else(|| format!("not a note definition: {line:?}"))?;
        notes.push((id.to_owned(), content.trim().to_owned()));
    }
    Ok(notes)
}
