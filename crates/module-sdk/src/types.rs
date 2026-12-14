//! Helpers on the WIT types (01 §2.8, §4.1): constructors, `Default`, and
//! typed fields.

use serde::de::DeserializeOwned;

use crate::codes::E_FIELDS;
use crate::prelude::{Diagnostic, HeadMeta, Instance, Output, Page, Query, Severity};

impl Diagnostic {
    /// A diagnostic with `severity`, `code` and `message`, and nothing else
    /// set (DEC-20 D2). The host refuses one whose `E-`/`W-` prefix
    /// disagrees with its severity.
    pub fn new(severity: Severity, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity,
            code: code.into(),
            message: message.into(),
            entry: None,
            part: None,
            field: None,
            range: None,
        }
    }

    /// An error: blocks publishing (01 §4.3). Codes start with `E-`.
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, message)
    }

    /// A warning. Codes start with `W-`.
    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, code, message)
    }

    /// Information.
    pub fn info(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Info, code, message)
    }

    /// Sets the entry the diagnostic is about.
    #[must_use]
    pub fn with_entry(mut self, entry: impl Into<String>) -> Self {
        self.entry = Some(entry.into());
        self
    }

    /// Sets the part (section) it is about (DEC-20 D2).
    #[must_use]
    pub fn with_part(mut self, part: impl Into<String>) -> Self {
        self.part = Some(part.into());
        self
    }

    /// Sets the header field it is about.
    #[must_use]
    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }

    /// Sets the byte range in the part's stored source (DEC-20 D2).
    #[must_use]
    pub fn with_range(mut self, start: u32, end: u32) -> Self {
        self.range = Some((start, end));
        self
    }
}

impl Instance {
    /// An instance with an empty header (`{}`) and no sections, for tests.
    pub fn new(id: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            path: path.into(),
            header: "{}".into(),
            sections: Vec::new(),
        }
    }

    /// Replaces the header JSON.
    #[must_use]
    pub fn with_header(mut self, header: impl Into<String>) -> Self {
        self.header = header.into();
        self
    }

    /// Adds a section: `part` name and its source.
    #[must_use]
    pub fn with_section(mut self, part: impl Into<String>, source: impl Into<String>) -> Self {
        self.sections.push((part.into(), source.into()));
        self
    }

    /// The header as the module's own field type (01 §2.8: "typed from the
    /// schema"). The header is the whole dictionary as JSON (A7), so `T`
    /// names the keys it needs, module namespaces included. A header that
    /// doesn't fit `T` gives one [`E-FIELDS`](crate::codes::E_FIELDS) error
    /// for the instance, ready for `?` in [`crate::Renderer::render`].
    pub fn fields<T: DeserializeOwned>(&self) -> Result<T, Vec<Diagnostic>> {
        serde_json::from_str(&self.header).map_err(|e| {
            vec![
                Diagnostic::error(
                    E_FIELDS,
                    format!("the header doesn't match the module's fields: {e}"),
                )
                .with_entry(self.id.clone()),
            ]
        })
    }

    /// The source of the section named `part`, if the entry has one. The
    /// first one wins if a name repeats.
    pub fn section(&self, part: &str) -> Option<&str> {
        self.sections
            .iter()
            .find(|(name, _)| name == part)
            .map(|(_, source)| source.as_str())
    }
}

impl Default for HeadMeta {
    /// An empty title and nothing else.
    fn default() -> Self {
        Self {
            title: String::new(),
            description: None,
            image: None,
            image_alt: None,
            published: None,
            modified: None,
        }
    }
}

impl Default for Page {
    /// An empty page: no HTML, default head, no libraries, no search index.
    fn default() -> Self {
        Self {
            main: String::new(),
            head: HeadMeta::default(),
            libraries: Vec::new(),
            search_index: None,
        }
    }
}

impl Default for Output {
    /// No page and no aux files.
    fn default() -> Self {
        Self {
            page: None,
            aux_files: Vec::new(),
        }
    }
}

impl Default for Query {
    /// Every entry, in the host's default order, up to its result cap.
    fn default() -> Self {
        Self {
            modules: Vec::new(),
            path_prefix: None,
            tags_all: Vec::new(),
            series: None,
            where_eq: Vec::new(),
            order_by: Vec::new(),
            limit: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Deserialize, PartialEq)]
    struct Recipe {
        title: String,
        recipe: RecipeNs,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct RecipeNs {
        serves: u32,
    }

    #[test]
    fn m4_fields_read_the_header_as_a_typed_value() {
        let inst = Instance::new("01JREC", "recipes/soup")
            .with_header(r#"{"title":"Soup","recipe":{"serves":4},"tags":["x"]}"#);
        let f: Recipe = inst.fields().unwrap();
        assert_eq!(
            f,
            Recipe {
                title: "Soup".into(),
                recipe: RecipeNs { serves: 4 }
            }
        );
    }

    #[test]
    fn m4_fields_type_failure_is_one_e_fields_error_for_the_entry() {
        let inst = Instance::new("01JREC", "recipes/soup")
            .with_header(r#"{"title":"Soup","recipe":{"serves":"four"}}"#);
        let err = inst.fields::<Recipe>().unwrap_err();
        assert_eq!(err.len(), 1);
        assert_eq!(err[0].severity, Severity::Error);
        assert_eq!(err[0].code, "E-FIELDS");
        assert_eq!(err[0].entry.as_deref(), Some("01JREC"));
        assert!(
            err[0].message.contains("invalid type"),
            "{}",
            err[0].message
        );
    }

    #[test]
    fn m4_fields_missing_key_and_bad_json_are_e_fields() {
        let missing = Instance::new("01JREC", "r").with_header(r#"{"title":"Soup"}"#);
        let err = missing.fields::<Recipe>().unwrap_err();
        assert!(err[0].message.contains("missing field `recipe`"));
        let broken = Instance::new("01JREC", "r").with_header("{not json");
        assert_eq!(broken.fields::<Recipe>().unwrap_err()[0].code, "E-FIELDS");
    }

    #[test]
    fn section_returns_the_first_part_with_that_name() {
        let inst = Instance::new("01JREC", "r")
            .with_section("body", "first")
            .with_section("notes", "n")
            .with_section("body", "second");
        assert_eq!(inst.section("body"), Some("first"));
        assert_eq!(inst.section("notes"), Some("n"));
        assert_eq!(inst.section("summary"), None);
    }

    #[test]
    fn diagnostic_builders_set_every_field() {
        let d = Diagnostic::warning("W-X", "careful")
            .with_entry("01JREC")
            .with_part("body")
            .with_field("recipe.serves")
            .with_range(2, 5);
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.code, "W-X");
        assert_eq!(d.message, "careful");
        assert_eq!(d.entry.as_deref(), Some("01JREC"));
        assert_eq!(d.part.as_deref(), Some("body"));
        assert_eq!(d.field.as_deref(), Some("recipe.serves"));
        assert_eq!(d.range, Some((2, 5)));
        assert_eq!(Diagnostic::error("E-X", "m").severity, Severity::Error);
        assert_eq!(Diagnostic::info("I-X", "m").severity, Severity::Info);
    }

    #[test]
    fn defaults_are_empty() {
        let page = Page::default();
        assert!(page.main.is_empty() && page.libraries.is_empty());
        assert!(page.search_index.is_none() && page.head.title.is_empty());
        let out = Output::default();
        assert!(out.page.is_none() && out.aux_files.is_empty());
        assert!(Query::default().limit.is_none());
    }
}
