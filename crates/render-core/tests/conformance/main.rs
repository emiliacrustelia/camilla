//! The annotation conformance suite against native render-core (AN6; spec
//! §5.2, §5.6, §5.8; DEC-15; 01 §3.6 item 1).
//!
//! `cargo test -p render-core --test conformance --locked -- --nocapture`
//! prints one line per case, the coverage matrix and the summary. The same
//! runner runs against `render-core.wasm` in `module-host`'s
//! `conformance_wasm` test (`cargo xtask conformance`), which also requires
//! byte-identical transcripts.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod runner;
mod selftest;

use runner::native::NativeBackend;
use runner::report;

/// Every case passes for every non-deferred check, and every deferred
/// check still fails (AN6, phase 08 decision A).
#[test]
fn an6_conformance_native() {
    let dir = runner::cases_dir(env!("CARGO_MANIFEST_DIR"));
    let report = runner::run(&mut NativeBackend::new(), &dir).unwrap();
    let eval = report::evaluate(&report);
    eprintln!("{}", eval.text);
    assert!(
        eval.problems.is_empty(),
        "{} conformance problems (native):\n{}",
        eval.problems.len(),
        eval.problems.join("\n")
    );
}
