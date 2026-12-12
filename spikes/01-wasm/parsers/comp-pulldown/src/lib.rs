//! S13: pulldown-cmark 0.13.6 as a wasm32-unknown-unknown component.
wit_bindgen::generate!({ path: "../wit/md.wit", world: "md" });

use pulldown_cmark::{Event, Options, Parser};

struct C;

fn opts(footnotes: bool) -> Options {
    let mut o = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    if footnotes {
        o |= Options::ENABLE_FOOTNOTES;
    }
    o
}

impl Guest for C {
    fn parse(src: String, footnotes: bool) -> Vec<u32> {
        let mut v = Vec::new();
        for (ev, r) in Parser::new_ext(&src, opts(footnotes)).into_offset_iter() {
            let k = match ev {
                Event::Start(_) => 1, Event::End(_) => 2, Event::Text(_) => 3, Event::Code(_) => 4,
                Event::Html(_) | Event::InlineHtml(_) => 5, Event::SoftBreak => 6, Event::HardBreak => 7,
                Event::Rule => 8, Event::TaskListMarker(_) => 9, Event::FootnoteReference(_) => 10,
                Event::InlineMath(_) | Event::DisplayMath(_) => 11,
            };
            v.extend([r.start as u32, r.end as u32, k]);
        }
        v
    }
    #[cfg(feature = "html")]
    fn html(src: String) -> String {
        let mut s = String::new();
        pulldown_cmark::html::push_html(&mut s, Parser::new_ext(&src, opts(false)));
        s
    }
    #[cfg(not(feature = "html"))]
    fn html(_src: String) -> String {
        String::new()
    }
}

export!(C);
