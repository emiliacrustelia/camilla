//! Fuzzes the sanitizer's `excerpt` profile with any text (04 M6, M9; phase
//! 09 decision E): no panic, and whatever `sanitize` returns is its own
//! fixed point and passes `assert_policy`.

#![no_main]

use libfuzzer_sys::fuzz_target;
use render_core::sanitize::{Profile, assert_policy, sanitize};

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let profile = Profile::Excerpt;
    if let Ok(once) = sanitize(input, &profile) {
        let twice = sanitize(&once, &profile).expect("sanitized output sanitizes again");
        assert_eq!(twice, once, "not idempotent");
        assert_policy(&once, &profile).expect("sanitized output passes assert_policy");
    }
});
