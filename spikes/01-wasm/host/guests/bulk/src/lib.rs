//! `bulk`: a large synthetic component (same `rc` world, no imports) used to
//! measure S15 compile vs deserialize start-up at a render-core-like size.

use std::collections::BTreeMap;
use std::fmt::Write as _;

wit_bindgen::generate!({ path: "../../wit", world: "rc" });

use exports::spike::s04::{content, snapshot};

include!(concat!(env!("OUT_DIR"), "/generated.rs"));

struct Bulk;

impl content::Guest for Bulk {
    fn markdown(src: String) -> String {
        let i = src
            .bytes()
            .fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
        dispatch(i, &src)
    }
}

impl snapshot::Guest for Bulk {
    fn load(_data: String) {}
    fn enter_call(_caller: String) {}
    fn exit_call() {}
    fn calls() -> u64 {
        0
    }
}

export!(Bulk);
