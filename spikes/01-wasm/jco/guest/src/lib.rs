//! S05 probe component (01 §3.5, §3.6 item 4c). Throwaway spike code.
//!
//! One component, no imports, exporting:
//! - `render-pulldown` / `render-comrak`: Markdown -> HTML with both S13
//!   parser candidates, GFM extensions on (tables, strikethrough, task lists,
//!   footnotes), so the string paths are exercised hard;
//! - `float-probe`: NaN-sensitive float operations whose raw bit patterns are
//!   returned as `u64`s. Floats never enter the HTML output (01 §3.6 item 4).
// 0/0 and inf-inf are the point of the probe: they produce NaN at run time.
#![allow(clippy::eq_op)]
use std::hint::black_box;

wit_bindgen::generate!({
    path: "../wit",
    world: "probe",
});

struct Probe;

/// Names of the float probes, same order as `float_probe` returns them.
const NAMES: &[&str] = &[
    // Scalar f64: NaN generated from non-NaN inputs (wasm spec: canonical
    // NaN, sign nondeterministic).
    "f64 0/0",
    "f64 inf-inf",
    "f64 sqrt(-1)",
    "f64 0*inf",
    // Scalar f64: NaN propagation with a non-canonical payload (wasm spec:
    // arithmetic NaN, payload nondeterministic).
    "f64 snan(payload)+1",
    "f64 -qnan(payload)*2",
    "f64 qnan(payload)+qnan(other)",
    "f64 ceil(snan)",
    "f64 nearest(-qnan payload)",
    "f64 canonical-nan*1",
    // Bitwise ops on NaN (wasm spec: deterministic; controls).
    "f64 neg(qnan payload) [control]",
    "f64 abs(-qnan payload) [control]",
    "f64 copysign(qnan payload,-1) [control]",
    // Scalar f32 and conversions.
    "f32 0/0",
    "f32 snan(payload)*1",
    "f64->f32 demote(qnan payload)",
    "f32->f64 promote(snan payload)",
    // NaN-free controls (fully deterministic in wasm).
    "f64 0.1+0.2 [control]",
    "f64 sqrt(seed) [control]",
    "f64 seed/3 [control]",
    "i64 trunc_sat(nan) [control]",
    // v128 (simd128, not relaxed): NaN from non-NaN inputs, lanes lo/hi.
    "f64x2 0/0 lo",
    "f64x2 0/0 hi",
    "f32x4 snan(payload)+1 lo",
    "f32x4 snan(payload)+1 hi",
    // Relaxed SIMD (implementation-defined results per the proposal).
    "f32x4 relaxed_madd fused-vs-unfused lo",
    "f32x4 relaxed_madd fused-vs-unfused hi",
    "f64x2 relaxed_madd fused-vs-unfused lo",
    "f64x2 relaxed_madd fused-vs-unfused hi",
    "i32x4 relaxed_trunc_f32x4(nan,3e9,-3e9,1.5) lo",
    "i32x4 relaxed_trunc_f32x4(nan,3e9,-3e9,1.5) hi",
    "i32x4 relaxed_trunc_f64x2_zero(nan,-1e10) lo",
    "i32x4 relaxed_trunc_f64x2_zero(nan,-1e10) hi",
    "f32x4 relaxed_min(nan,+0/-0) lo",
    "f32x4 relaxed_min(nan,+0/-0) hi",
    "f32x4 relaxed_max(nan,+0/-0) lo",
    "f32x4 relaxed_max(nan,+0/-0) hi",
    "i8x16 relaxed_swizzle(out-of-range idx) lo",
    "i8x16 relaxed_swizzle(out-of-range idx) hi",
    "i8x16 relaxed_laneselect(partial mask) lo",
    "i8x16 relaxed_laneselect(partial mask) hi",
    "i16x8 relaxed_q15mulr(MIN*MIN) lo",
    "i16x8 relaxed_q15mulr(MIN*MIN) hi",
    "i16x8 relaxed_dot_i8x16_i7x16(b>127) lo",
    "i16x8 relaxed_dot_i8x16_i7x16(b>127) hi",
];

fn f64b(x: f64) -> u64 {
    x.to_bits()
}

fn f32b(x: f32) -> u64 {
    u64::from(x.to_bits())
}

impl Guest for Probe {
    fn render_pulldown(src: String) -> String {
        use pulldown_cmark::{Options, Parser, html};
        let mut opts = Options::empty();
        opts.insert(Options::ENABLE_TABLES);
        opts.insert(Options::ENABLE_STRIKETHROUGH);
        opts.insert(Options::ENABLE_TASKLISTS);
        opts.insert(Options::ENABLE_FOOTNOTES);
        let parser = Parser::new_ext(&src, opts);
        let mut out = String::with_capacity(src.len() * 3 / 2);
        html::push_html(&mut out, parser);
        out
    }

    fn render_comrak(src: String) -> String {
        let mut opts = comrak::Options::default();
        opts.extension.table = true;
        opts.extension.strikethrough = true;
        opts.extension.tasklist = true;
        opts.extension.footnotes = true;
        comrak::markdown_to_html(&src, &opts)
    }

    fn float_probe(seed: u32) -> Vec<u64> {
        // Every operand passes through black_box so the operations run in the
        // engine under test rather than being folded by rustc/LLVM.
        let s = black_box(seed);
        let zero = black_box(0.0f64);
        let one = black_box(1.0f64);
        let inf = black_box(f64::INFINITY);
        let snan = black_box(f64::from_bits(
            0x7FF0_0000_0000_0000 | 0x1_2345 | u64::from(s),
        ));
        let qnan_p = black_box(f64::from_bits(0x7FF8_0000_DEAD_BEEF ^ u64::from(s)));
        let nqnan_p = black_box(f64::from_bits(0xFFF8_0000_0BAD_F00D ^ u64::from(s)));
        let qnan_q = black_box(f64::from_bits(0x7FFC_0000_0000_0042));
        let canon = black_box(f64::from_bits(0x7FF8_0000_0000_0000));
        let zero32 = black_box(0.0f32);
        let snan32 = black_box(f32::from_bits(0x7F80_0001 | (s & 0xFF)));

        let v = [
            f64b(zero / zero),
            f64b(inf - inf),
            f64b(black_box(-1.0f64).sqrt()),
            f64b(zero * inf),
            f64b(snan + one),
            f64b(nqnan_p * black_box(2.0f64)),
            f64b(qnan_p + qnan_q),
            f64b(snan.ceil()),
            f64b(libm_nearest(nqnan_p)),
            f64b(canon * one),
            f64b(-qnan_p),
            f64b(nqnan_p.abs()),
            f64b(qnan_p.copysign(black_box(-1.0))),
            f32b(zero32 / zero32),
            f32b(snan32 * black_box(1.0f32)),
            f32b(qnan_p as f32),
            f64b(f64::from(snan32)),
            f64b(black_box(0.1f64) + black_box(0.2f64)),
            f64b(f64::from(s).sqrt()),
            f64b(f64::from(s) / black_box(3.0)),
            // `as` is saturating in Rust and lowers to i64.trunc_sat_f64_s.
            (canon as i64) as u64,
        ];
        let mut out = v.to_vec();
        // On wasm32, calling a `#[target_feature]` fn is safe: a module that
        // uses simd128/relaxed-simd either validates in the engine or fails
        // to load as a whole (all three browsers and wasmtime accept it).
        #[cfg(target_arch = "wasm32")]
        simd_probe(s, &mut out);
        out
    }

    fn float_probe_names() -> Vec<String> {
        NAMES.iter().map(|n| n.to_string()).collect()
    }
}

/// SIMD and relaxed-SIMD probes; each v128 result is pushed as two u64s (lo, hi).
#[cfg(target_arch = "wasm32")]
#[target_feature(enable = "simd128,relaxed-simd")]
fn simd_probe(s: u32, out: &mut Vec<u64>) {
    use core::arch::wasm32::*;
    fn push(out: &mut Vec<u64>, v: v128) {
        out.push(u64x2_extract_lane::<0>(v));
        out.push(u64x2_extract_lane::<1>(v));
    }
    let z = black_box(f64x2_splat(0.0));
    push(out, f64x2_div(z, z));
    let snan = black_box(u32x4_splat(0x7F80_0001 | (s & 0xFF)));
    push(out, f32x4_add(snan, black_box(f32x4_splat(1.0))));
    // a*b = 1 + 2^-11 + 2^-24 exactly; fused keeps 2^-24, unfused rounds it away.
    let a32 = black_box(f32x4_splat(f32::from_bits(0x3F80_0800))); // 1 + 2^-12
    let c32 = black_box(f32x4_splat(-f32::from_bits(0x3F80_1000))); // -(1 + 2^-11)
    push(out, f32x4_relaxed_madd(a32, a32, c32));
    let a64 = black_box(f64x2_splat(f64::from_bits(0x3FF0_0000_0400_0000))); // 1 + 2^-26
    let c64 = black_box(f64x2_splat(-f64::from_bits(0x3FF0_0000_0800_0000))); // -(1 + 2^-25)
    push(out, f64x2_relaxed_madd(a64, a64, c64));
    let tf = black_box(f32x4(f32::NAN, 3.0e9, -3.0e9, 1.5));
    push(out, i32x4_relaxed_trunc_f32x4(tf));
    let td = black_box(f64x2(f64::NAN, -1.0e10));
    push(out, i32x4_relaxed_trunc_f64x2_zero(td));
    let ma = black_box(f32x4(f32::NAN, 0.0, -0.0, 1.0));
    let mb = black_box(f32x4(1.0, -0.0, 0.0, f32::NAN));
    push(out, f32x4_relaxed_min(ma, mb));
    push(out, f32x4_relaxed_max(ma, mb));
    let tbl = black_box(u8x16(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16));
    let idx = black_box(u8x16(
        0, 15, 16, 17, 31, 32, 64, 127, 128, 129, 200, 255, 0x8F, 0x90, 0x7F, 3,
    ));
    push(out, i8x16_relaxed_swizzle(tbl, idx));
    let la = black_box(u8x16_splat(0xAA));
    let lb = black_box(u8x16_splat(0x55));
    let mask = black_box(u8x16(
        0xFF, 0x00, 0x0F, 0xF0, 0x80, 0x7F, 0x01, 0xFE, 0xFF, 0, 0xFF, 0, 0x33, 0xCC, 0x80, 0x01,
    ));
    push(out, i8x16_relaxed_laneselect(la, lb, mask));
    let q = black_box(i16x8_splat(i16::MIN));
    push(out, i16x8_relaxed_q15mulr(q, q));
    let da = black_box(i8x16_splat(-128));
    let db = black_box(u8x16(
        0xFF, 0x80, 0x81, 0xC0, 0x7F, 0x01, 0xFF, 0xFF, 0x80, 0x80, 0, 0, 0x90, 0xA0, 0x7F, 0x7F,
    ));
    push(out, i16x8_relaxed_dot_i8x16_i7x16(da, db));
}

/// `f64.nearest` (round half to even): `round_ties_even` lowers to it on wasm32.
fn libm_nearest(x: f64) -> f64 {
    x.round_ties_even()
}

export!(Probe);
