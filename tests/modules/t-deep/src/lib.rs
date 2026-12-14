//! Test module `t.deep` (phase 07 task 10): one renderer shared by the
//! nine modules `t.deep-1` … `t.deep-9` (manifests in `manifests/`), where
//! `t.deep-k` has parent `t.deep-(k-1)`. The chain is deeper than 8, so the
//! host must give an error diagnostic, never a trap (01 §2.4, §4.4 rule 4).
//!
//! `render` delegates through `parent.render` and wraps the parent's `main`
//! in `<div class="deep">…</div>`. In `t.deep-1`, which has no parent, the
//! host answers `E-MODULE-NO-PARENT` and `render` returns a base page
//! instead. Capabilities: `parent`.

use module_sdk::codes::E_MODULE_NO_PARENT;
use module_sdk::parent;
use module_sdk::prelude::*;

/// The renderer.
#[derive(Debug)]
pub struct Deep;

impl Renderer for Deep {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        match parent::render(&inst) {
            Ok(mut out) => {
                let page = out.page.get_or_insert_with(Page::default);
                page.main = format!("<div class=\"deep\">{}</div>", page.main);
                Ok(out)
            }
            Err(errors) if errors.iter().any(|d| d.code == E_MODULE_NO_PARENT) => Ok(Output {
                page: Some(Page {
                    main: format!("<p class=\"deep-base\">{}</p>", escape(&inst.path)),
                    ..Page::default()
                }),
                aux_files: Vec::new(),
            }),
            Err(errors) => Err(errors),
        }
    }
}

export_module!(Deep);

/// Escapes text for HTML element content.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use module_sdk::MockHost;

    use super::*;

    #[test]
    fn m6_deep_without_parent_renders_the_base_page() {
        let (out, _) = MockHost::new()
            .without_parent()
            .with_mock(|| Deep::render(Instance::new("01JD", "a<b")));
        assert_eq!(
            out.unwrap().page.unwrap().main,
            "<p class=\"deep-base\">a&lt;b</p>"
        );
    }

    #[test]
    fn m6_deep_wraps_the_parent_page() {
        let host = MockHost::new().on_parent_render(|_| {
            Ok(Output {
                page: Some(Page {
                    main: "<p class=\"deep-base\">a</p>".into(),
                    ..Page::default()
                }),
                aux_files: Vec::new(),
            })
        });
        let (out, _) = host.with_mock(|| Deep::render(Instance::new("01JD", "a")));
        assert_eq!(
            out.unwrap().page.unwrap().main,
            "<div class=\"deep\"><p class=\"deep-base\">a</p></div>"
        );
    }

    #[test]
    fn m6_deep_passes_other_parent_errors_on() {
        let host = MockHost::new()
            .on_parent_render(|_| Err(vec![Diagnostic::error("E-MODULE-DEPTH", "too deep")]));
        let (out, _) = host.with_mock(|| Deep::render(Instance::new("01JD", "a")));
        assert_eq!(out.unwrap_err()[0].code, "E-MODULE-DEPTH");
    }
}
