//! `parent`: module guest for S04. Imports `content` and `parent`, exports
//! `renderer` (01 §4.1) and the spike-only `bench`.

wit_bindgen::generate!({ path: "../../wit", world: "module" });

use exports::spike::s04::{bench, renderer};
use spike::s04::{content, parent};

const ROLE: &str = "parent";

struct Module;

impl renderer::Guest for Module {
    fn render(input: String, depth: u32) -> Result<String, String> {
        if input == "@spin" {
            // Deadline test: a loop in the module itself.
            let mut i: u64 = 0;
            loop {
                i = std::hint::black_box(i.wrapping_add(1));
            }
        }
        let own = content::markdown(&format!("{ROLE}:{input}"));
        match parent::render(&input, depth + 1) {
            Ok(up) => Ok(format!("<{ROLE} depth=\"{depth}\">{own}{up}</{ROLE}>")),
            // The root of the chain: the host's error stub (01 §4.2 `parent`).
            Err(e) if e.starts_with("E-NO-PARENT") => {
                Ok(format!("<{ROLE} depth=\"{depth}\" root>{own}</{ROLE}>"))
            }
            Err(e) => Err(e),
        }
    }
}

impl bench::Guest for Module {
    fn run(src: String, n: u32, target: u8) -> u64 {
        let mut total = 0u64;
        for _ in 0..n {
            total += match target {
                0 => content::markdown(&src).len() as u64,
                _ => match parent::render(&src, 1) {
                    Ok(s) | Err(s) => s.len() as u64,
                },
            };
        }
        total
    }
}

export!(Module);
