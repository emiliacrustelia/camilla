//! Test module `t.child` (phase 07 task 10): parent `t.echo`. `render`
//! delegates through `parent.render` and wraps the parent's `main` in
//! `<div class="child">…</div>` (M5, M6, DEC-9). Capabilities: `parent`.

use module_sdk::parent;
use module_sdk::prelude::*;

/// The renderer.
#[derive(Debug)]
pub struct Child;

impl Renderer for Child {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        let mut out = parent::render(&inst)?;
        let page = out.page.get_or_insert_with(Page::default);
        page.main = format!("<div class=\"child\">{}</div>", page.main);
        Ok(out)
    }
}

export_module!(Child);

#[cfg(test)]
mod tests {
    use module_sdk::MockHost;

    use super::*;

    #[test]
    fn m6_child_wraps_the_parents_main() {
        let host = MockHost::new().on_parent_render(|inst| {
            Ok(Output {
                page: Some(Page {
                    main: format!("<p>{}</p>", inst.path),
                    ..Page::default()
                }),
                aux_files: vec![("feed.xml".into(), b"<feed/>".to_vec())],
            })
        });
        let (out, recorded) = host.with_mock(|| Child::render(Instance::new("01JC", "a/b")));
        let out = out.unwrap();
        assert_eq!(
            out.page.unwrap().main,
            "<div class=\"child\"><p>a/b</p></div>"
        );
        assert_eq!(out.aux_files.len(), 1);
        assert_eq!(recorded.calls, ["parent.render"]);
    }

    #[test]
    fn m6_child_passes_the_parents_errors_on() {
        let (out, _) = MockHost::new()
            .without_parent()
            .with_mock(|| Child::render(Instance::new("01JC", "a")));
        assert_eq!(out.unwrap_err()[0].code, "E-MODULE-NO-PARENT");
    }
}
