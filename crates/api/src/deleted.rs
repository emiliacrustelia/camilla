//! The entries deleted in the last 30 days (D13, DEC-35; 02 §2.1; 04 T6.9).
//!
//! | Key | What |
//! |---|---|
//! | `state/deleted/<id>/<time>/files/entry.md` | the entry, with its files beside it as in a draft's folder |
//! | `state/deleted/<id>/<time>/record.json` | its title and module; written when the copy is complete |
//! | `state/deleted/<id>/<time>/overdue.json` | on how many days [`prune`] found its 30 days over |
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
//! **A wrong clock:** nothing here can tell 30 days from a clock that is set
//! 30 days ahead. So an entry whose time is up is only hidden at first, and
//! [`prune`] removes it after it was overdue on [`WAIT_DAYS`] more days. A
//! jump of the clock counts as one day. Once a clock that was ahead is right
//! again, the entry is listed as before (04 M8). A clock that was wrong when
//! the entry was deleted isn't noticed: its 30 days start at that time.
//!
//! Logs name ids and paths, never titles.

use std::collections::BTreeMap;

use engine::relocate::{self, NotDeleted};
use model::EntryId;
use serde::{Deserialize, Serialize};
use store::{ETag, Key, Precondition, Store};

const ROOT: &str = "state/deleted";
const RECORD: &str = "record.json";
const OVERDUE: &str = "overdue.json";
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// How many days a deleted entry is kept (D13).
pub const DAYS: u64 = 30;
/// On how many days more it must be found overdue before its files go, in
/// case the clock is wrong.
pub const WAIT_DAYS: u64 = 7;

/// What the record says about a deleted entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Its title, as plain text.
    pub title: Option<String>,
    /// Its header's `module`.
    pub module: Option<String>,
}

/// The note on an overdue entry.
#[derive(Debug, Serialize, Deserialize)]
struct Overdue {
    /// When it was last counted, in milliseconds since 1970.
    last: u64,
    /// The days counted since it was first found overdue.
    days: u64,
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
            let Self { id, at } = self;
            let folder = Key::parse(&format!("{ROOT}/{id}/{at}"))?;
            for meta in store.list(&folder).await? {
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

    /// Whether [`prune`] may remove this complete copy: it was overdue on
    /// [`WAIT_DAYS`] days after the first time. Counts them in a note, and
    /// deletes the note when the clock turns out to have been ahead.
    async fn is_over(&self, store: &dyn Store, now: u64, noted: bool) -> store::Result<bool> {
        let note = self.key(OVERDUE)?;
        if self.days_left(now).is_some() {
            if noted {
                store.delete(&note, Precondition::None).await?;
            }
            return Ok(false);
        }
        let old = match store.get(&note).await? {
            Some(o) => serde_json::from_slice::<Overdue>(&o.body).ok(),
            None => None,
        };
        let new = match old {
            None => {
                tracing::info!(id = %self.id, at = self.at, "a deleted entry's time is up");
                Overdue { last: now, days: 0 }
            }
            // The clock was further ahead then.
            Some(o) if o.last > now => Overdue { last: now, ..o },
            Some(o) if now - o.last < DAY_MS => return Ok(false),
            // However far the clock went, it counts as one day.
            Some(o) => Overdue {
                last: now,
                days: o.days.saturating_add(1),
            },
        };
        if new.days >= WAIT_DAYS {
            return Ok(true);
        }
        let body = serde_json::to_vec(&new).unwrap_or_default();
        store.put(&note, body.into(), Precondition::None).await?;
        Ok(false)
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

/// Removes the entries that were overdue on [`WAIT_DAYS`] days, and what a
/// step that didn't finish left behind. A failure is logged and tried again
/// the next time; it doesn't stop the others.
pub async fn prune(store: &dyn Store, now: u64) {
    let folders = match folders(store).await {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!(error = %e, "the deleted entries couldn't be read");
            return;
        }
    };
    for ((id, at), keys) in folders {
        let kept = Kept { id, at };
        if let Err(e) = prune_one(store, &kept, keys, now).await {
            tracing::warn!(id = %kept.id, at, error = %e, "a deleted entry couldn't be checked or removed");
        }
    }
}

async fn prune_one(
    store: &dyn Store,
    kept: &Kept,
    mut keys: Vec<Key>,
    now: u64,
) -> store::Result<()> {
    let record = kept.key(RECORD)?;
    let noted = keys.contains(&kept.key(OVERDUE)?);
    if keys.contains(&record) && !kept.is_over(store, now, noted).await? {
        return Ok(());
    }
    // The record first: without it the rest is a leftover.
    keys.sort_by_key(|k| *k != record);
    for key in keys {
        store.delete(&key, Precondition::None).await?;
    }
    tracing::info!(id = %kept.id, at = kept.at, "deleted entry removed for good");
    Ok(())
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

    /// A data folder with the entry `id` deleted on `day`.
    async fn deleted(store: &store::LocalFs, id: &str, day: u64) -> Kept {
        let kept = Kept {
            id: EntryId::parse(id).unwrap(),
            at: day * DAY_MS,
        };
        let entry = kept.key("files/entry.md").unwrap();
        store
            .put(&entry, "x".into(), Precondition::IfNoneMatch)
            .await
            .unwrap();
        kept.write_record(store, &Record::default()).await.unwrap();
        kept
    }

    /// The names in every kept folder.
    async fn names(store: &store::LocalFs) -> Vec<String> {
        let all = store.list(&Key::parse(ROOT).unwrap()).await.unwrap();
        all.iter()
            .map(|m| m.key.as_str().splitn(5, '/').last().unwrap().to_owned())
            .collect()
    }

    const KEPT: [&str; 2] = ["files/entry.md", RECORD];
    const HIDDEN: [&str; 3] = ["files/entry.md", OVERDUE, RECORD];

    /// 04 M8, D13: a clock that is ahead for a while removes nothing, however
    /// often the entries are looked at, and however often it jumps on.
    #[tokio::test]
    async fn m8_a_clock_ahead_removes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = store::LocalFs::open(dir.path()).unwrap();
        let kept = deleted(&store, "a", 100).await;
        for ahead in [140, 140, 146, 200, 5000, 140, 150] {
            prune(&store, ahead * DAY_MS).await;
            assert_eq!(names(&store).await, HIDDEN, "day {ahead}");
        }
        // Right again: it is as it was, and the week starts anew.
        prune(&store, 101 * DAY_MS).await;
        assert_eq!(names(&store).await, KEPT);
        assert_eq!(kept.days_left(101 * DAY_MS), Some(29));
        prune(&store, 150 * DAY_MS).await;
        assert_eq!(names(&store).await, HIDDEN);
    }

    /// D13: an entry whose time is really up goes a week after that was
    /// first noticed, not before.
    #[tokio::test]
    async fn d13_overdue_entries_go_a_week_later() {
        let dir = tempfile::tempdir().unwrap();
        let store = store::LocalFs::open(dir.path()).unwrap();
        deleted(&store, "a", 100).await;
        prune(&store, 130 * DAY_MS - 1).await;
        assert_eq!(names(&store).await, KEPT);
        for day in 130..137 {
            prune(&store, day * DAY_MS).await;
            prune(&store, (day + 1) * DAY_MS - 1).await;
            assert_eq!(names(&store).await, HIDDEN, "day {day}");
        }
        prune(&store, 137 * DAY_MS).await;
        assert!(names(&store).await.is_empty());
    }

    /// 04 M8: a note from a clock that was far ahead, or one that can't be
    /// read, is written again. Neither removes the entry now nor keeps it
    /// for good.
    #[tokio::test]
    async fn m8_a_useless_note_is_written_again() {
        for note in [
            serde_json::to_vec(&Overdue {
                last: 9000 * DAY_MS,
                days: 0,
            })
            .unwrap(),
            b"not json".to_vec(),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = store::LocalFs::open(dir.path()).unwrap();
            let kept = deleted(&store, "a", 100).await;
            let key = kept.key(OVERDUE).unwrap();
            store
                .put(&key, note.into(), Precondition::None)
                .await
                .unwrap();
            for day in 200..207 {
                prune(&store, day * DAY_MS).await;
            }
            assert_eq!(names(&store).await, HIDDEN);
            prune(&store, 207 * DAY_MS).await;
            assert!(names(&store).await.is_empty());
        }
    }

    /// 04 M8: an entry that can't be noted as overdue stays, and the others
    /// are still looked at.
    #[tokio::test]
    async fn m8_one_failure_doesnt_stop_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let store = store::LocalFs::open(dir.path()).unwrap();
        let a = deleted(&store, "a", 100).await;
        // A folder where the note should be.
        let blocked = a.key(&format!("{OVERDUE}/x")).unwrap();
        store
            .put(&blocked, "x".into(), Precondition::None)
            .await
            .unwrap();
        deleted(&store, "b", 100).await;
        for day in 130..=137 {
            prune(&store, day * DAY_MS).await;
        }
        assert_eq!(
            names(&store).await,
            ["files/entry.md", "overdue.json/x", RECORD],
            "all of a, nothing of b"
        );
    }
}
