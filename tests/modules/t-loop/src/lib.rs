//! Test module `t.loop` (phase 07 task 10): `render` never returns, so the
//! host's epoch deadline must interrupt it within `limits.deadline-ms`
//! (01 §4.3, 04 M9). No capabilities.

use std::hint::black_box;

use module_sdk::prelude::*;

/// The renderer.
#[derive(Debug)]
pub struct Loop;

impl Renderer for Loop {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        // `black_box` keeps the loop and its counter from being optimized
        // away.
        let mut n = black_box(inst.path.len() as u64);
        loop {
            n = black_box(n.wrapping_add(1));
        }
    }
}

export_module!(Loop);
