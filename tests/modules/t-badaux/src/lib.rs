//! Test module `t.badaux` (phase 07 task 10): `render` returns a page and
//! the aux file `../../.github/x.yml`, which the host must refuse: aux
//! names are one segment ending in `.xml`, `.json` or `.txt` (01 §2.6,
//! 04 M8). No capabilities.

use module_sdk::prelude::*;

/// The aux file name `render` returns.
pub const BAD_AUX_NAME: &str = "../../.github/x.yml";

/// The renderer.
#[derive(Debug)]
pub struct BadAux;

impl Renderer for BadAux {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        Ok(Output {
            page: Some(Page {
                main: format!("<p>{}</p>", inst.path.len()),
                ..Page::default()
            }),
            aux_files: vec![(BAD_AUX_NAME.into(), b"on: push\n".to_vec())],
        })
    }
}

export_module!(BadAux);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m8_badaux_returns_the_traversal_name() {
        let out = BadAux::render(Instance::new("01JA", "a")).unwrap();
        assert_eq!(out.aux_files[0].0, "../../.github/x.yml");
    }
}
