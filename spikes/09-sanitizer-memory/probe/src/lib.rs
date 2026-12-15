//! A wasm32 module that runs render-core's sanitizer on input the runner
//! writes into its memory (phase 09 decision D). It imports nothing.

use render_core::sanitize::{Profile, assert_policy, sanitize};

/// Reserves `len` bytes for the input and returns where they start.
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    core::mem::forget(v);
    p
}

/// Sanitizes the `len` bytes at `ptr` with profile `kind & 3` (0 module,
/// 1 excerpt, 2 svg), or runs `assert_policy` when `kind & 4` is set.
/// Returns 0 for success, 1 E-BUDGET, 2 E-POLICY, 3 E-SVG, 4 anything
/// else.
///
/// # Safety
/// `ptr` and `len` must come from [`alloc`], with the bytes written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn run(kind: u32, ptr: *mut u8, len: usize) -> u32 {
    // SAFETY: the runner passes back what `alloc` returned, filled.
    let bytes = unsafe { Vec::from_raw_parts(ptr, len, len) };
    let Ok(input) = String::from_utf8(bytes) else {
        return 4;
    };
    let profile = match kind & 3 {
        0 => Profile::Module { custom_elements: &[] },
        1 => Profile::Excerpt,
        _ => Profile::Svg,
    };
    let result = if kind & 4 != 0 {
        assert_policy(&input, &profile).map(|()| String::new())
    } else {
        sanitize(&input, &profile)
    };
    match result {
        Ok(_) => 0,
        Err(d) => match d.code.as_str() {
            "E-BUDGET" => 1,
            "E-POLICY" => 2,
            "E-SVG" => 3,
            _ => 4,
        },
    }
}
