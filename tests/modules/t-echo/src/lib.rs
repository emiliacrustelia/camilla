//! Test module `t.echo` (phase 07 task 10): a root module. `render` looks
//! up its own entry with `site.get`, reports one `W-ECHO` warning with
//! `diagnostics.report`, and returns a page whose `main` holds the instance
//! path and the entry title, HTML-escaped (01 §4.2; DEC-20 D2).
//! Capabilities: `site`, `diagnostics`.
//!
//! `main` also carries `data-renders`, the number of renders this instance
//! has run. The host gives every top-level call a fresh instance, so it is
//! always 1 there (01 §4.4 rule 5).

use std::sync::atomic::{AtomicU32, Ordering};

use module_sdk::prelude::*;
use module_sdk::{diagnostics, site};

/// The `W-ECHO` warning every render reports.
pub const W_ECHO: &str = "W-ECHO";

/// Renders run by this instance: state that a fresh instance doesn't keep.
static RENDERS: AtomicU32 = AtomicU32::new(0);

/// The renderer.
#[derive(Debug)]
pub struct Echo;

impl Renderer for Echo {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        let title = site::get(&inst.id)
            .map(|entry| entry.title)
            .unwrap_or_default();
        diagnostics::report(
            &Diagnostic::warning(W_ECHO, format!("t.echo rendered {}", inst.path))
                .with_entry(inst.id.clone()),
        );
        let renders = RENDERS.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let main = format!(
            "<article data-renders=\"{renders}\"><p class=\"echo-path\">{}</p>\
             <p class=\"echo-title\">{}</p></article>",
            escape(&inst.path),
            escape(&title)
        );
        Ok(Output {
            page: Some(Page {
                main,
                head: HeadMeta {
                    title,
                    ..HeadMeta::default()
                },
                ..Page::default()
            }),
            aux_files: Vec::new(),
        })
    }
}

export_module!(Echo);

/// Escapes text for HTML element content and attribute values.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use module_sdk::MockHost;

    use super::*;

    fn summary(id: &str, title: &str) -> EntrySummary {
        EntrySummary {
            id: id.into(),
            path: "notes/a".into(),
            url: "/notes/a/".into(),
            module: "t.echo".into(),
            title: title.into(),
            subtitle: None,
            date: None,
            tags: Vec::new(),
            series: None,
            part: None,
        }
    }

    /// The only test that renders: the counter is shared by the process.
    #[test]
    fn m4_echo_renders_path_escaped_title_and_counter_and_reports_w_echo() {
        let host = MockHost::new().entry(summary("01JECHO", "Fish & <Chips>"));
        let (outs, recorded) = host.with_mock(|| {
            [
                Echo::render(Instance::new("01JECHO", "notes/a&b")),
                Echo::render(Instance::new("01JECHO", "notes/a&b")),
            ]
        });
        let [first, second] = outs.map(|out| out.unwrap().page.unwrap());
        assert_eq!(
            first.main,
            "<article data-renders=\"1\"><p class=\"echo-path\">notes/a&amp;b</p>\
             <p class=\"echo-title\">Fish &amp; &lt;Chips&gt;</p></article>"
        );
        // The same instance counts on; the host's fresh instances never do.
        assert!(second.main.starts_with("<article data-renders=\"2\">"));
        assert_eq!(first.head.title, "Fish & <Chips>");
        assert_eq!(
            recorded.calls,
            [
                "site.get",
                "diagnostics.report",
                "site.get",
                "diagnostics.report"
            ]
        );
        assert_eq!(recorded.reports.len(), 2);
        assert_eq!(recorded.reports[0].code, W_ECHO);
        assert_eq!(recorded.reports[0].severity, Severity::Warning);
        assert_eq!(recorded.reports[0].entry.as_deref(), Some("01JECHO"));
    }

    #[test]
    fn describe_is_schema_json() {
        assert_eq!(Echo::describe(), include_str!("../schema.json"));
    }

    #[test]
    fn escape_covers_markup_and_quotes() {
        assert_eq!(
            escape(r#"<a href="x">'&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );
    }
}
