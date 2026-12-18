//! Test module `t.page` (phase 13): the module the site-build fixtures in
//! `tests/sites/` publish (02 §2.2; R6, R7, requirement M5, A3).
//!
//! `render` returns a page with the entry's title and its `body` part
//! rendered by `content.markdown` (block profile), so the entry's images
//! reach the copy plan with their dimensions. Flags in the entry's `[page]`
//! header table add, each when `true`:
//!
//! - `icon`: an `<img>` of the module asset `module:assets/icon.svg`,
//!   resolved with `assets.resolve`;
//! - `lib`: the `badge` library (a script and a style sheet);
//! - `feed`: an aux file `feed.xml`;
//! - `list`: a search index of the `t.page` entries under the page's path.
//!
//! Capabilities: `site`, `content`, `assets`.

use module_sdk::prelude::*;
use module_sdk::{assets, content, site};

/// The renderer.
#[derive(Debug)]
pub struct PageModule;

impl Renderer for PageModule {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        let title = site::get(&inst.id)
            .map(|entry| entry.title)
            .unwrap_or_default();
        let body = inst
            .sections
            .iter()
            .find(|(name, _)| name == "body")
            .map_or("", |(_, src)| src.as_str());
        let mut main = format!(
            "<article class=\"page\"><h1>{}</h1>{}",
            escape(&title),
            content::markdown(body, Profile::Block, None)?
        );
        if flag(&inst.header, "icon") {
            let icon = assets::resolve("module:assets/icon.svg").map_err(|d| vec![d])?;
            let size = match (icon.width, icon.height) {
                (Some(w), Some(h)) => format!(" width=\"{w}\" height=\"{h}\""),
                _ => String::new(),
            };
            main.push_str(&format!(
                "<p><img src=\"{}\" alt=\"\"{size}></p>",
                escape(&icon.url)
            ));
        }
        main.push_str("</article>");
        let libraries = if flag(&inst.header, "lib") {
            vec!["badge".to_owned()]
        } else {
            Vec::new()
        };
        let search_index = flag(&inst.header, "list").then(|| Query {
            modules: vec!["t.page".to_owned()],
            path_prefix: (!inst.path.is_empty()).then(|| format!("{}/", inst.path)),
            tags_all: Vec::new(),
            series: None,
            where_eq: Vec::new(),
            order_by: Vec::new(),
            limit: None,
        });
        let aux_files = if flag(&inst.header, "feed") {
            let feed = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
                 <feed xmlns=\"http://www.w3.org/2005/Atom\"><title>{}</title></feed>\n",
                escape(&title)
            );
            vec![("feed.xml".to_owned(), feed.into_bytes())]
        } else {
            Vec::new()
        };
        Ok(Output {
            page: Some(Page {
                main,
                head: HeadMeta {
                    title,
                    ..HeadMeta::default()
                },
                libraries,
                search_index,
            }),
            aux_files,
        })
    }
}

export_module!(PageModule);

/// Whether the entry's `[page]` table sets `key = true`. The header is
/// render-core's compact JSON (A7), so the flag reads as `"key":true`.
fn flag(header: &str, key: &str) -> bool {
    header.contains(&format!("\"{key}\":true"))
}

/// Escapes text for HTML element content and attribute values.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}
