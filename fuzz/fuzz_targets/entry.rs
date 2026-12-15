//! Fuzzes render-core with any text (04 T4.6; phase 08 decision F): no
//! export panics, and a valid entry keeps AN12, RT2 and RT3
//! (`render_core::selfcheck::check`).

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(src) = std::str::from_utf8(data)
        && let Err(e) = render_core::selfcheck::check(src)
    {
        panic!("{e}");
    }
});
