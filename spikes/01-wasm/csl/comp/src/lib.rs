//! S14: Hayagriva 0.10.1 (archive + csl-json, no biblatex) as a wasm32-unknown-unknown
//! component with no imports.
wit_bindgen::generate!({ path: "../wit/csl.wit", world: "csl" });

mod core;

struct C;

impl Guest for C {
    fn render(style: String, references: String, clusters: Vec<Vec<Cite>>, notes: bool)
        -> Result<Vec<String>, String> {
        let refs = core::parse_refs(&references)?;
        let cl: Vec<Vec<(&str, &str)>> = clusters.iter()
            .map(|c| c.iter().map(|x| (x.key.as_str(), x.locator.as_str())).collect()).collect();
        let out = core::render(&style, &refs, &cl, notes)?;
        let mut lines: Vec<String> = out.clusters.into_iter()
            .map(|c| format!("{}\tmembers={:?}\tglue={:?}", c.html, c.members, c.glue)).collect();
        lines.extend(out.bibliography.into_iter().map(|(k, b)| format!("{k}: {b}")));
        Ok(lines)
    }
}

export!(C);
