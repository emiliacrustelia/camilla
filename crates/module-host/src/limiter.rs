//! The memory limiter every Store gets (01 §4.3 "Memory"; 04 M9;
//! DEC-16, S04).
//!
//! It refuses growth past [`MEMORY_LIMIT_BYTES`] and records that it did,
//! so the host can report `E-BUDGET-MEMORY` rather than the generic trap
//! the guest's allocator turns a failed `memory.grow` into.

use wasmtime::ResourceLimiter;

use crate::limits::MEMORY_LIMIT_BYTES;

/// Table elements one Store may hold; far above what Rust output uses.
pub const MAX_TABLE_ELEMENTS: usize = 1 << 20;
/// Core instances one Store may hold. A component built by wit-component
/// instantiates a handful (the module, its shims and adapters).
pub const MAX_INSTANCES: usize = 32;
/// Linear memories one Store may hold, so the per-memory cap also bounds
/// the Store: a Rust component has one (04 M9).
pub const MAX_MEMORIES: usize = 2;
/// Tables one Store may hold.
pub const MAX_TABLES: usize = 8;

/// A `ResourceLimiter` that remembers when the memory cap was hit.
#[derive(Debug, Clone)]
pub struct Limiter {
    memory_limit: usize,
    hit: bool,
}

impl Limiter {
    /// The standard limiter: 256 MiB per linear memory.
    pub fn new() -> Self {
        Self {
            memory_limit: MEMORY_LIMIT_BYTES,
            hit: false,
        }
    }

    /// A limiter with another cap. Only tests use this.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn with_memory_limit(memory_limit: usize) -> Self {
        Self {
            memory_limit,
            hit: false,
        }
    }

    /// Whether a growth was refused since the last [`Limiter::reset`].
    pub fn hit(&self) -> bool {
        self.hit
    }

    /// Clears the flag at the start of a top-level call.
    pub fn reset(&mut self) {
        self.hit = false;
    }
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourceLimiter for Limiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.memory_limit {
            self.hit = true;
            return Ok(false);
        }
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= MAX_TABLE_ELEMENTS)
    }

    fn instances(&self) -> usize {
        MAX_INSTANCES
    }

    fn memories(&self) -> usize {
        MAX_MEMORIES
    }

    fn tables(&self) -> usize {
        MAX_TABLES
    }
}
