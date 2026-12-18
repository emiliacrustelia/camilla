//! The change feed (01 §6.3, §7.2): one versioned in-memory log that
//! `GET /api/v1/changes?since=<rev>&wait=25` reads, waiting up to 25 s for
//! the next event.
//!
//! - A `rev` is `<epoch>-<n>`: the epoch is random per process start, so a
//!   `since` from before a restart is recognized and answered
//!   `{reset: true}`, as is one older than the window of the last
//!   [`WINDOW`] events, or one that is malformed or ahead of the log.
//! - Without `since`, the answer is the current `rev` and no events, at once.
//! - Events are JSON objects with a `type` (`snapshot.delta`,
//!   `diagnostics`, `module.changed`, `job`, `auth`, `setup`,
//!   `permissions`) and the `rev` the log gives them.
//!
//! Events never carry secrets (04 M2): they are written by the service from
//! entry ids, paths, diagnostics and states.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::watch;

/// Events kept for clients that fall behind.
pub const WINDOW: usize = 1000;
/// The longest wait for the next event (01 §6.3).
pub const MAX_WAIT: Duration = Duration::from_secs(25);

#[derive(Debug, Default)]
struct Inner {
    /// The rev of the last event (0: none yet).
    last: u64,
    events: VecDeque<(u64, Value)>,
}

/// The log.
#[derive(Debug)]
pub struct ChangeLog {
    epoch: String,
    inner: Mutex<Inner>,
    tx: watch::Sender<u64>,
}

/// One answer of the feed.
#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    /// The events after `since`, possibly none.
    Events {
        /// The rev to ask from next.
        rev: String,
        /// The events, oldest first.
        events: Vec<Value>,
    },
    /// The client must reload the snapshot (01 §7.2).
    Reset {
        /// The current rev.
        rev: String,
    },
}

impl Page {
    /// The JSON body: `{rev, events}` or `{reset: true, rev}`.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Events { rev, events } => json!({ "rev": rev, "events": events }),
            Self::Reset { rev } => json!({ "reset": true, "rev": rev }),
        }
    }
}

impl ChangeLog {
    /// An empty log with a fresh random epoch.
    pub fn new() -> std::io::Result<Self> {
        let mut raw = [0u8; 8];
        getrandom::fill(&mut raw).map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(Self::with_epoch(format!(
            "{:016x}",
            u64::from_be_bytes(raw)
        )))
    }

    /// An empty log with this epoch (tests: a restart is a new epoch).
    pub fn with_epoch(epoch: String) -> Self {
        let (tx, _) = watch::channel(0);
        Self {
            epoch,
            inner: Mutex::new(Inner::default()),
            tx,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // Every change below is a push and a trim under the lock; a panic
        // can't leave the log half written, so poisoning is ignored.
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn rev_string(&self, n: u64) -> String {
        format!("{}-{n}", self.epoch)
    }

    /// The current rev.
    pub fn rev(&self) -> String {
        let last = self.lock().last;
        self.rev_string(last)
    }

    /// Appends an event, gives it the next rev and wakes the waiting
    /// clients. Returns that rev.
    pub fn push(&self, mut event: Value) -> String {
        let n = {
            let mut inner = self.lock();
            inner.last += 1;
            let n = inner.last;
            if let Value::Object(o) = &mut event {
                o.insert("rev".into(), json!(self.rev_string(n)));
            }
            inner.events.push_back((n, event));
            while inner.events.len() > WINDOW {
                inner.events.pop_front();
            }
            n
        };
        self.tx.send_replace(n);
        self.rev_string(n)
    }

    /// Makes every client reload the snapshot (01 §7.2): the window is
    /// emptied and the rev moves on, so any older `since` gets
    /// `{reset: true}` and waiting clients wake.
    pub fn reset(&self) {
        let n = {
            let mut inner = self.lock();
            inner.last += 1;
            inner.events.clear();
            inner.last
        };
        self.tx.send_replace(n);
    }

    /// `since` as a number in this epoch, or `None` when the client must
    /// reset.
    fn parse(&self, since: &str) -> Option<u64> {
        let (epoch, n) = since.rsplit_once('-')?;
        if epoch != self.epoch || n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        n.parse().ok()
    }

    /// The page for `since` right now, or `None` when there is nothing new.
    fn page(&self, since: u64) -> Option<Page> {
        let inner = self.lock();
        if since > inner.last {
            return Some(Page::Reset {
                rev: self.rev_string(inner.last),
            });
        }
        if since == inner.last {
            return None;
        }
        let first = inner.events.front().map_or(inner.last + 1, |(n, _)| *n);
        if since + 1 < first {
            return Some(Page::Reset {
                rev: self.rev_string(inner.last),
            });
        }
        let events = inner
            .events
            .iter()
            .filter(|(n, _)| *n > since)
            .map(|(_, e)| e.clone())
            .collect();
        Some(Page::Events {
            rev: self.rev_string(inner.last),
            events,
        })
    }

    /// Answers `GET /changes?since=&wait=` (01 §6.3): the events after
    /// `since`, waiting up to `wait` (at most [`MAX_WAIT`]) when there are
    /// none yet.
    pub async fn wait(&self, since: Option<&str>, wait: Duration) -> Page {
        let Some(since) = since else {
            return Page::Events {
                rev: self.rev(),
                events: Vec::new(),
            };
        };
        let Some(since) = self.parse(since) else {
            return Page::Reset { rev: self.rev() };
        };
        // Subscribe before looking, so an event pushed in between wakes us.
        let mut rx = self.tx.subscribe();
        if let Some(page) = self.page(since) {
            return page;
        }
        let wait = wait.min(MAX_WAIT);
        let _ = tokio::time::timeout(wait, rx.wait_for(|n| *n > since)).await;
        self.page(since).unwrap_or_else(|| Page::Events {
            rev: self.rev_string(since),
            events: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;

    use super::*;

    fn log() -> ChangeLog {
        ChangeLog::with_epoch("e1".into())
    }

    fn types(p: &Page) -> Vec<String> {
        match p {
            Page::Events { events, .. } => events
                .iter()
                .map(|e| e["type"].as_str().unwrap().to_owned())
                .collect(),
            Page::Reset { .. } => vec!["RESET".into()],
        }
    }

    /// 01 §6.3: without `since`, the current rev at once.
    #[tokio::test]
    async fn long_poll_without_since_answers_at_once() {
        let l = log();
        l.push(json!({"type": "auth"}));
        let p = l.wait(None, MAX_WAIT).await;
        assert_eq!(
            p,
            Page::Events {
                rev: "e1-1".into(),
                events: vec![]
            }
        );
    }

    /// 01 §6.3: events after `since`, each with its rev.
    #[tokio::test]
    async fn long_poll_returns_the_events_after_since() {
        let l = log();
        l.push(json!({"type": "auth"}));
        l.push(json!({"type": "module.changed"}));
        let p = l.wait(Some("e1-1"), MAX_WAIT).await;
        assert_eq!(types(&p), ["module.changed"]);
        let Page::Events { rev, events } = p else {
            unreachable!()
        };
        assert_eq!(rev, "e1-2");
        assert_eq!(events[0]["rev"], "e1-2");
    }

    /// 01 §6.3: a client that is up to date waits, and a push wakes it.
    #[tokio::test(start_paused = true)]
    async fn long_poll_waits_and_wakes() {
        let l = Arc::new(log());
        let waiter = {
            let l = Arc::clone(&l);
            tokio::spawn(async move { l.wait(Some("e1-0"), MAX_WAIT).await })
        };
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(!waiter.is_finished());
        l.push(json!({"type": "auth"}));
        assert_eq!(types(&waiter.await.unwrap()), ["auth"]);
    }

    /// 01 §6.3: after `wait` with nothing new, an empty page at the same rev.
    #[tokio::test(start_paused = true)]
    async fn long_poll_times_out_empty() {
        let l = log();
        let p = l.wait(Some("e1-0"), Duration::from_secs(60)).await;
        assert_eq!(
            p,
            Page::Events {
                rev: "e1-0".into(),
                events: vec![]
            }
        );
    }

    /// 01 §6.3, §7.2: past the window, after a restart, malformed or ahead:
    /// `{reset: true}`.
    #[tokio::test]
    async fn long_poll_resets() {
        let l = log();
        for _ in 0..WINDOW + 2 {
            l.push(json!({"type": "auth"}));
        }
        for since in ["e1-0", "e1-1", "e0-5", "e1-99999", "x", "e1-", "e1-+1"] {
            assert_eq!(
                types(&l.wait(Some(since), MAX_WAIT).await),
                ["RESET"],
                "{since}"
            );
        }
        // The oldest kept event is rev 3, so a client at 2 still catches up.
        let p = l.wait(Some("e1-2"), MAX_WAIT).await;
        assert_eq!(types(&p).len(), WINDOW);
        l.reset();
        let now = l.rev();
        assert_eq!(types(&l.wait(Some("e1-1002"), MAX_WAIT).await), ["RESET"]);
        assert_eq!(
            l.wait(Some(&now), Duration::ZERO).await,
            Page::Events {
                rev: now.clone(),
                events: vec![]
            }
        );
        let restarted = ChangeLog::with_epoch("e2".into());
        assert_eq!(
            types(&restarted.wait(Some("e1-2"), MAX_WAIT).await),
            ["RESET"]
        );
        assert!(Page::Reset { rev: "e1-0".into() }.to_json()["reset"] == true);
    }
}
