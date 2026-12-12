//! `rc`: render-core stand-in for S04. Imports nothing; holds snapshot state
//! in its own instance (01 §3.5).

use std::cell::RefCell;

wit_bindgen::generate!({ path: "../../wit", world: "rc" });

use exports::spike::s04::{content, snapshot};

#[derive(Default)]
struct State {
    snapshot: String,
    caller: Vec<String>,
    calls: u64,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

struct Rc;

impl content::Guest for Rc {
    fn markdown(src: String) -> String {
        if src.ends_with("@loop") {
            // Deadline test (S04 b): spin until the epoch deadline fires.
            let mut i: u64 = 0;
            loop {
                i = std::hint::black_box(i.wrapping_add(1));
            }
        }
        if src.ends_with("@grow") {
            // StoreLimits test: try to grow linear memory past 256 MiB.
            let v: Vec<u8> = vec![1u8; 300 * 1024 * 1024];
            return format!("grew {}", std::hint::black_box(v).len());
        }
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.calls += 1;
            let caller = s.caller.last().map(String::as_str).unwrap_or("-");
            let mut out = String::with_capacity(src.len() + 64);
            out.push_str("<p data-caller=\"");
            out.push_str(caller);
            out.push_str("\" data-snap=\"");
            out.push_str(&s.snapshot);
            out.push_str("\">");
            out.push_str(&src);
            out.push_str("</p>");
            out
        })
    }
}

impl snapshot::Guest for Rc {
    fn load(data: String) {
        STATE.with(|s| s.borrow_mut().snapshot = data);
    }
    fn enter_call(caller: String) {
        STATE.with(|s| s.borrow_mut().caller.push(caller));
    }
    fn exit_call() {
        STATE.with(|s| {
            s.borrow_mut().caller.pop();
        });
    }
    fn calls() -> u64 {
        STATE.with(|s| s.borrow().calls)
    }
}

export!(Rc);
