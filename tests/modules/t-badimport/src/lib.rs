//! Test module `t.badimport` (phase 07 task 10): `render` calls
//! `site.config`, so the component imports `site`, but its manifest
//! declares only `diagnostics`. The host must refuse it at install and fail
//! to instantiate it if forced (01 §4.2).

use module_sdk::prelude::*;
use module_sdk::site;

/// The renderer.
#[derive(Debug)]
pub struct BadImport;

impl Renderer for BadImport {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        let config = site::config();
        Ok(Output {
            page: Some(Page {
                main: format!("<p>{} {}</p>", inst.path.len(), config.len()),
                ..Page::default()
            }),
            aux_files: Vec::new(),
        })
    }
}

export_module!(BadImport);
