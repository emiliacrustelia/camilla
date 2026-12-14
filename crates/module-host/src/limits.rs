//! One budget for both hosts (01 §4.3, 04 M9; values approved 2026-12-14,
//! phase 07 decision C).

/// `limits.deadline-ms` when a module's chain sets none (01 §2.1).
pub const DEFAULT_DEADLINE_MS: u64 = 2_000;
/// The largest `limits.deadline-ms` a manifest may set (01 §2.1).
pub const MAX_DEADLINE_MS: u64 = 10_000;
/// Every linear memory, in every Store, module and render-core alike.
pub const MEMORY_LIMIT_BYTES: usize = 256 << 20;
/// Bytes the host may return to one module across all its imports during
/// one top-level call (decision C).
pub const MAX_RETURN_BYTES: u64 = 64 << 20;
/// `main` and each aux file a module returns (01 §4.3).
pub const MAX_OUTPUT_FILE_BYTES: usize = 16 << 20;
/// Wall-clock limit for one site build (decision C).
pub const BUILD_TIME_LIMIT_MS: u64 = 300_000;
/// The longest parent chain, the module itself included (01 §2.4, §4.4).
pub const MAX_CHAIN_DEPTH: usize = 8;
/// Files in one `.sitemod` (decision C).
pub const PACKAGE_MAX_FILES: usize = 4_096;
/// Uncompressed bytes of one file in a `.sitemod`, counted while reading.
pub const PACKAGE_MAX_FILE_BYTES: u64 = 32 << 20;
/// Uncompressed bytes of a whole `.sitemod`, counted while reading.
pub const PACKAGE_MAX_TOTAL_BYTES: u64 = 128 << 20;
