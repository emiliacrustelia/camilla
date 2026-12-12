//! S13: comrak 1.4.0 (default features off) as a wasm32-unknown-unknown component.
wit_bindgen::generate!({ path: "../wit/md.wit", world: "md" });

use comrak::{Arena, Options};

struct C;

fn opts(footnotes: bool) -> Options<'static> {
    let mut o = Options::default();
    o.extension.table = true;
    o.extension.strikethrough = true;
    o.extension.tasklist = true;
    o.extension.footnotes = footnotes;
    o
}

impl Guest for C {
    fn parse(src: String, footnotes: bool) -> Vec<u32> {
        let arena = Arena::new();
        let root = comrak::parse_document(&arena, &src, &opts(footnotes));
        let mut v = Vec::new();
        for n in root.descendants() {
            let d = n.data();
            let p = d.sourcepos;
            v.extend([p.start.line as u32, p.start.column as u32, p.end.line as u32, p.end.column as u32]);
        }
        v
    }
    #[cfg(feature = "html")]
    fn html(src: String) -> String {
        comrak::markdown_to_html(&src, &opts(false))
    }
    #[cfg(not(feature = "html"))]
    fn html(_src: String) -> String {
        String::new()
    }
}

export!(C);
