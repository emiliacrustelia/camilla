//! Fuzzes media-meta with any bytes (04 M12(b), M9 spirit; phase 13): no
//! panic or endless loop in `scan`, `orientation` or `strip`, and a strip
//! that succeeds leaves nothing it removes, keeps the orientation, is
//! idempotent, and never fails its own self-check.

#![no_main]

use libfuzzer_sys::fuzz_target;
use media_meta::{MetaError, StripOptions, orientation, scan, strip};

fuzz_target!(|data: &[u8]| {
    let _ = scan(data);
    let before = orientation(data);
    for author_credit in [false, true] {
        let opts = StripOptions { author_credit };
        match strip(data, opts) {
            Ok(out) => {
                let left = scan(&out).expect("a strip's output scans");
                assert!(
                    left.iter().all(|f| !opts.removes(f.kind)),
                    "{left:?} left after the strip"
                );
                assert_eq!(orientation(&out), before, "orientation changed");
                let again = strip(&out, opts).expect("a strip's output strips again");
                assert_eq!(again, out, "strip is not idempotent");
            }
            Err(MetaError::StripCheck(what)) => panic!("strip failed its own check: {what}"),
            Err(_) => {}
        }
    }
});
