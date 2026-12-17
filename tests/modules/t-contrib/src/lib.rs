//! Test module `t.contrib` (phase 12 task 10): its manifest contributes a
//! feed link to `head-links`, links to `header` and a link that needs
//! JavaScript to `footer` (A5, DEC-20 D8). `render` returns no page and
//! one aux file, `feed.xml`, as `core.feed` will (01 §2.6). No
//! capabilities.

use module_sdk::prelude::*;

/// The renderer.
#[derive(Debug)]
pub struct Contrib;

impl Renderer for Contrib {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        let feed = format!("<feed><id>{}</id></feed>", inst.id);
        Ok(Output {
            page: None,
            aux_files: vec![("feed.xml".to_owned(), feed.into_bytes())],
        })
    }
}

export_module!(Contrib);

#[cfg(test)]
mod tests {
    use module_sdk::MockHost;

    use super::*;

    /// A5: the module's output is an aux file and no page.
    #[test]
    fn a5_contrib_renders_feed_xml_and_no_page() {
        let (out, recorded) =
            MockHost::new().with_mock(|| Contrib::render(Instance::new("01JC", "news")));
        let out = out.unwrap();
        assert!(out.page.is_none());
        assert_eq!(
            out.aux_files,
            [(
                "feed.xml".to_owned(),
                b"<feed><id>01JC</id></feed>".to_vec()
            )]
        );
        assert!(recorded.calls.is_empty());
    }
}
