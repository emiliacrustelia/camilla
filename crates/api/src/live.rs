//! The addresses that are on the site now (DEC-35, 01 §5.1): an entry that
//! leaves one keeps it in its header's `aliases`, and only then.
//!
//! Nothing knows what is live before publishing exists: phase 24 fills this
//! from the published branch. Until then it is empty, so no address is ever
//! kept (the user's decision A on the DEC-35 plan, 2026-12-25).

use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

use model::{EntryId, EntryPath};

/// Each live entry's address.
#[derive(Debug, Default)]
pub struct Live(RwLock<BTreeMap<EntryId, EntryPath>>);

impl Live {
    /// Where the entry is on the site now, if it is.
    pub fn address(&self, id: &EntryId) -> Option<EntryPath> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
    }

    /// Replaces the whole list, after a publish reached the site.
    pub fn set(&self, addresses: BTreeMap<EntryId, EntryPath>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = addresses;
    }
}
