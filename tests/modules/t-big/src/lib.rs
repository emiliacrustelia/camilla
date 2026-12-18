//! Test module `t.big` (phase 13): `render` returns an output of the sizes
//! the instance's `spec` section names, `main=<bytes> aux=<count>
//! aux-bytes=<bytes each>`, so tests can cross the module host's output
//! caps (01 §4.3, 04 M9; plan-13 G). No capabilities.

use module_sdk::prelude::*;

/// The renderer.
#[derive(Debug)]
pub struct Big;

/// The sizes a `spec` section asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Spec {
    /// Bytes of `main`.
    pub main: usize,
    /// Number of aux files.
    pub aux: usize,
    /// Bytes of each aux file.
    pub aux_bytes: usize,
}

/// Reads `key=value` pairs; unknown keys and bad numbers count as 0.
pub fn spec(text: &str) -> Spec {
    let mut s = Spec::default();
    for pair in text.split_whitespace() {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let n = value.parse().unwrap_or(0);
        match key {
            "main" => s.main = n,
            "aux" => s.aux = n,
            "aux-bytes" => s.aux_bytes = n,
            _ => {}
        }
    }
    s
}

impl Renderer for Big {
    fn describe() -> Json {
        include_str!("../schema.json").to_owned()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        let text = inst
            .sections
            .iter()
            .find(|(name, _)| name == "spec")
            .map_or("", |(_, text)| text.as_str());
        let s = spec(text);
        Ok(Output {
            page: Some(Page {
                main: "x".repeat(s.main),
                ..Page::default()
            }),
            aux_files: (0..s.aux)
                .map(|i| (format!("a{i}.txt"), vec![b'a'; s.aux_bytes]))
                .collect(),
        })
    }
}

export_module!(Big);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m9_spec_reads_the_sizes() {
        assert_eq!(
            spec("main=5 aux=2 aux-bytes=3 other=9"),
            Spec {
                main: 5,
                aux: 2,
                aux_bytes: 3
            }
        );
        let out = Big::render(Instance {
            sections: vec![("spec".into(), "main=4 aux=2 aux-bytes=1".into())],
            ..Instance::new("01JA", "a")
        })
        .unwrap();
        assert_eq!(out.page.unwrap().main.len(), 4);
        assert_eq!(out.aux_files.len(), 2);
    }
}
