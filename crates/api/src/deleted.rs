//! The entries deleted in the last 30 days (D13, DEC-35; 02 §2.1; 04 T6.9).
//!
//! | Key | What |
//! |---|---|
//! | `state/deleted/<id>/<time>/files/entry.md` | the entry, with its files beside it as in a draft's folder |
//! | `state/deleted/<id>/<time>/record.json` | its title and module; written when the copy is complete |
//!
//! `<time>` is when it was deleted, in milliseconds since 1970, so an entry
//! deleted twice is kept twice. The `state/` namespace is never part of a
//! site or a commit.
//!
//! **Order:** a deletion copies the files, writes the record, then deletes
//! the entry. A restore copies the files back, deletes the record, then the
//! files. So a folder without a record is always a leftover of a step that
//! didn't finish, and the entry is still in the workspace: it isn't listed,
//! and [`prune`] removes it. For that the record is taken away only when the
//! entry is certainly there. Callers hold
//! [`Workspace::relocate`](crate::workspace::Workspace::relocate), or have
//! the data folder to themselves at the service's start.
//!
//! Logs name ids and paths, never titles.

use std::collections::BTreeMap;

use engine::relocate::{self, NotDeleted};
use model::EntryId;
use serde::{Deserialize, Serialize};
use store::{ETag, Key, Precondition, Store};

const ROOT: &str = "state/deleted";
const RECORD: &str = "record.json";
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// How many days a deleted entry is kept (D13).
pub const DAYS: u64 = 30;

/// What the record says about a deleted entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Its title, as plain text.
    pub title: Option<String>,
    /// Its header's `module`.
    pub module: Option<String>,
}

/// One deleted entry's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The entry's id.
    pub id: EntryId,
    /// When it was deleted, in milliseconds since 1970.
    pub at: u64,
}

impl Kept {
    fn key(&self, name: &str) -> store::Result<Key> {
        let Self { id, at } = self;
        Ok(Key::parse(&format!("{ROOT}/{id}/{at}/{name}"))?)
    }

    /// The folder of the entry and its files.
    pub fn files(&self) -> store::Result<Key> {
        self.key("files")
    }

    /// Marks the copy as complete.
    pub async fn write_record(&self, store: &dyn Store, record: &Record) -> store::Result<()> {
        let body = serde_json::to_vec_pretty(record).unwrap_or_default();
        store
            .put(&self.key(RECORD)?, body.into(), Precondition::IfNoneMatch)
            .await
            .map(drop::<ETag>)
    }

    /// Takes the mark away, before the files go.
    pub async fn delete_record(&self, store: &dyn Store) -> Result<(), NotDeleted> {
        let key = self
            .key(RECORD)
            .map_err(|why| NotDeleted { why, unsure: false })?;
        relocate::delete(store, &key, Precondition::None).await
    }

    /// Deletes everything that is left after [`Kept::delete_record`]. A
    /// failure is logged: [`prune`] removes the rest.
    pub async fn delete_files(&self, store: &dyn Store) {
        let result = async {
            for meta in store.list(&self.key("files")?).await? {
                store.delete(&meta.key, Precondition::None).await?;
            }
            Ok::<_, store::Error>(())
        }
        .await;
        if let Err(e) = result {
            tracing::warn!(id = %self.id, error = %e, "restored files are still kept");
        }
    }

    /// The days left, a started one included; `None` when its time is up.
    /// A clock set back doesn't end it early.
    pub fn days_left(&self, now: u64) -> Option<u64> {
        let left = (DAYS * DAY_MS).saturating_sub(now.saturating_sub(self.at));
        (left > 0).then(|| left.div_ceil(DAY_MS))
    }
}

/// Every folder of a deleted entry and the names in it. Anything else under
/// `state/deleted/` isn't the editor's, and is left alone.
async fn folders(store: &dyn Store) -> store::Result<BTreeMap<(EntryId, u64), Vec<Key>>> {
    let mut out: BTreeMap<(EntryId, u64), Vec<Key>> = BTreeMap::new();
    for meta in store.list(&Key::parse(ROOT)?).await? {
        let mut parts = meta.key.as_str().splitn(5, '/').skip(2);
        let (Some(id), Some(at), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        // Only as `Kept` writes it: `007` is no folder of the editor's.
        let time = at.parse::<u64>().ok().filter(|t| t.to_string() == at);
        if let (Ok(id), Some(at)) = (EntryId::parse(id), time) {
            out.entry((id, at)).or_default().push(meta.key);
        }
    }
    Ok(out)
}

/// The deleted entries that can be restored, each id's latest, the newest
/// first.
pub async fn list(store: &dyn Store) -> store::Result<Vec<(Kept, Record)>> {
    let mut latest: BTreeMap<EntryId, u64> = BTreeMap::new();
    for ((id, at), keys) in folders(store).await? {
        let kept = Kept { id, at };
        let (record, entry) = (kept.key(RECORD)?, kept.key("files/entry.md")?);
        if keys.contains(&record) && keys.contains(&entry) {
            latest.insert(kept.id, at); // in the order of their times
        }
    }
    let mut out = Vec::new();
    for (id, at) in latest {
        let kept = Kept { id, at };
        // A record that can't be read still marks the copy as complete.
        let record = store
            .get(&kept.key(RECORD)?)
            .await?
            .and_then(|o| serde_json::from_slice(&o.body).ok())
            .unwrap_or_default();
        out.push((kept, record));
    }
    out.sort_by(|(a, _), (b, _)| (b.at, &b.id).cmp(&(a.at, &a.id)));
    Ok(out)
}

/// The latest deletion of `id`, if it can be restored.
pub async fn find(store: &dyn Store, id: &EntryId) -> store::Result<Option<Kept>> {
    Ok(list(store)
        .await?
        .into_iter()
        .map(|(kept, _)| kept)
        .find(|k| k.id == *id))
}

/// Removes what was deleted 30 days ago or more, and what a step that
/// didn't finish left behind. A failure is logged and tried again the next
/// time.
pub async fn prune(store: &dyn Store, now: u64) {
    let result = async {
        for ((id, at), mut keys) in folders(store).await? {
            let kept = Kept { id, at };
            let record = kept.key(RECORD)?;
            if keys.contains(&record) && kept.days_left(now).is_some() {
                continue;
            }
            // The record first: without it the rest is a leftover.
            keys.sort_by_key(|k| *k != record);
            for key in keys {
                store.delete(&key, Precondition::None).await?;
            }
            tracing::info!(id = %kept.id, at = kept.at, "deleted entry removed for good");
        }
        Ok::<_, store::Error>(())
    }
    .await;
    if let Err(e) = result {
        tracing::warn!(error = %e, "old deleted entries couldn't be removed");
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// D13: 30 days, counted from the deletion; a started day counts.
    #[test]
    fn d13_days_left() {
        let kept = Kept {
            id: EntryId::parse("a").unwrap(),
            at: 100 * DAY_MS,
        };
        let left = |now| kept.days_left(now);
        assert_eq!(left(100 * DAY_MS), Some(30));
        assert_eq!(left(100 * DAY_MS + 1), Some(30));
        assert_eq!(left(101 * DAY_MS), Some(29));
        assert_eq!(left(130 * DAY_MS - 1), Some(1));
        assert_eq!(left(130 * DAY_MS), None);
        assert_eq!(left(0), Some(30), "a clock set back");
    }
}
