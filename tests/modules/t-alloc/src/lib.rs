//! Test module `t.alloc` (phase 07 task 10): `render` allocates and writes
//! 320 MiB, more than the 256 MiB a linear memory may have, so the host
//! must report `E-BUDGET-MEMORY` (01 §4.3, 04 M9; DEC-16, S04). No
//! capabilities.

use std::hint::black_box;

use module_sdk::prelude::*;

/// How much `render` tries to hold at once.
pub const TARGET_BYTES: usize = 320 << 20;
const CHUNK_BYTES: usize = 1 << 20;

/// The renderer.
#[derive(Debug)]
pub struct Alloc;

impl Renderer for Alloc {
    fn describe() -> Json {
        include_str!("../schema.json").into()
    }

    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
        // Every chunk is filled with a non-zero byte, so each page is
        // written, and kept alive until the end.
        let mut chunks: Vec<Vec<u8>> = Vec::with_capacity(TARGET_BYTES / CHUNK_BYTES);
        for i in 0..TARGET_BYTES / CHUNK_BYTES {
            chunks.push(black_box(vec![(i % 251 + 1) as u8; CHUNK_BYTES]));
        }
        let held: usize = black_box(&chunks).iter().map(Vec::len).sum();
        Ok(Output {
            page: Some(Page {
                main: format!("<p>{} held {held} bytes</p>", inst.path.len()),
                ..Page::default()
            }),
            aux_files: Vec::new(),
        })
    }
}

export_module!(Alloc);
