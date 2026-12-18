//! One budget for both hosts (01 §4.3, 04 M9; values approved 2026-12-14,
//! phase 07 decision C).

/// `limits.deadline-ms` when a module's chain sets none (01 §2.1).
pub const DEFAULT_DEADLINE_MS: u64 = 2_000;
/// The largest `limits.deadline-ms` a manifest may set (01 §2.1).
pub const MAX_DEADLINE_MS: u64 = 10_000;
/// Every linear memory, in every Store, module and render-core alike.
pub const MEMORY_LIMIT_BYTES: usize = 256 << 20;
/// Diagnostics one module frame may report, and may return from `render`
/// or `validate`; the rest are dropped and counted in one
/// `E-MODULE-DIAGNOSTIC` (decision C; render-core's `MAX_REPORTS_PER_CALL`).
pub const MAX_MODULE_DIAGNOSTICS: usize = 100;
/// Bytes the host may return to one module across all its imports during
/// one top-level call (decision C).
pub const MAX_RETURN_BYTES: u64 = 64 << 20;
/// The deadline for the host's `enter-call`/`exit-call` bookkeeping
/// around a module frame, so a module that used its whole budget doesn't
/// make render-core trap on the way out (DEC-16, S04).
pub const RC_BOOKKEEPING_MS: u64 = 100;
/// The largest `main` one `render` may return, checked at the render
/// boundary before render-core sees it (01 §4.3, 04 M9; plan-13 G).
pub const MAX_OUTPUT_MAIN_BYTES: usize = 16 << 20;
/// The largest aux file one `render` may return (01 §4.3, 04 M9).
pub const MAX_AUX_FILE_BYTES: usize = 16 << 20;
/// Aux files one `render` may return (04 M9; plan-13 G).
pub const MAX_AUX_FILES: usize = 64;
/// `main` and every aux file of one output together (04 M9; plan-13 G).
pub const MAX_OUTPUT_BYTES: usize = 64 << 20;
/// Wall-clock limit for one site build (decision C).
pub const BUILD_TIME_LIMIT_MS: u64 = 300_000;
/// Deltas [`crate::rc::RenderCoreHost`] keeps since the last successful
/// full load, to replay after a trap. One more is refused with
/// `E-SNAPSHOT` before render-core sees it, so a replay stays bounded in
/// memory and time (04 M9, DEC-22; phase 08 decision H).
pub const MAX_KEPT_DELTAS: usize = 256;
/// Bytes of those kept deltas; a delta that would pass it is refused the
/// same way (04 M9, DEC-22; phase 08 decision H).
pub const MAX_KEPT_DELTA_BYTES: usize = 32 << 20;
/// The longest parent chain, the module itself included (01 §2.4, §4.4).
pub const MAX_CHAIN_DEPTH: usize = 8;
/// wasmtime's `max_wasm_stack`, set explicitly: the native stack one wasm
/// call may use (04 M9).
pub const WASM_STACK_BYTES: usize = 512 << 10;
/// The native stack of a call-pool worker. A top-level call nests one
/// wasm call per chain module plus render-core on the same thread, so the
/// worker holds all of them with room for host frames; an overflow traps
/// in wasm instead of aborting the editor (04 M9).
pub const WORKER_STACK_BYTES: usize = (MAX_CHAIN_DEPTH + 2) * WASM_STACK_BYTES + (4 << 20);

// 04 M9: checked at compile time, so a change to either size can't leave
// a worker too small for a full chain plus render-core and host frames.
const _: () = assert!(WORKER_STACK_BYTES >= (MAX_CHAIN_DEPTH + 1) * WASM_STACK_BYTES + (4 << 20));
/// Files in one `.sitemod` (decision C).
pub const PACKAGE_MAX_FILES: usize = 4_096;
/// Uncompressed bytes of one file in a `.sitemod`, counted while reading.
pub const PACKAGE_MAX_FILE_BYTES: u64 = 32 << 20;
/// Uncompressed bytes of a whole `.sitemod`, counted while reading.
pub const PACKAGE_MAX_TOTAL_BYTES: u64 = 128 << 20;
