//! The bounded pool that runs wasmtime calls (01 §1.1).
//!
//! wasmtime's sync API blocks, so the service hands each top-level call to
//! one of a few worker threads. The queue is bounded: when it is full,
//! [`CallPool::submit`] refuses at once instead of piling up work.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crate::HostError;
use crate::limits::WORKER_STACK_BYTES;

type Job = Box<dyn FnOnce() + Send + 'static>;

/// At most this many worker threads, whatever the core count.
pub const MAX_WORKERS: usize = 4;
/// Calls that may wait for a worker before `submit` refuses.
pub const QUEUE_CAPACITY: usize = 64;

/// A fixed set of worker threads with a bounded queue.
#[derive(Debug)]
pub struct CallPool {
    sender: Option<SyncSender<Job>>,
    workers: Vec<JoinHandle<()>>,
}

/// The result of a submitted call; [`CallHandle::join`] waits for it.
#[derive(Debug)]
pub struct CallHandle<T> {
    rx: Receiver<T>,
}

impl<T> CallHandle<T> {
    /// Blocks until the call finishes. `Err` if it panicked.
    pub fn join(self) -> Result<T, HostError> {
        self.rx.recv().map_err(|_| HostError::CallPanicked)
    }
}

impl CallPool {
    /// `min(available cores, MAX_WORKERS)` workers.
    pub fn new() -> Result<Self, HostError> {
        let n = thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1)
            .clamp(1, MAX_WORKERS);
        Self::with_workers(n)
    }

    /// A pool with `n` (at least one) workers.
    pub fn with_workers(n: usize) -> Result<Self, HostError> {
        let (sender, rx) = mpsc::sync_channel::<Job>(QUEUE_CAPACITY);
        let rx = Arc::new(Mutex::new(rx));
        let mut workers = Vec::new();
        for i in 0..n.max(1) {
            let rx = Arc::clone(&rx);
            let t = thread::Builder::new()
                .name(format!("wasm-call-{i}"))
                .stack_size(WORKER_STACK_BYTES)
                .spawn(move || worker(&rx))
                .map_err(|e| HostError::Thread(e.to_string()))?;
            workers.push(t);
        }
        Ok(Self {
            sender: Some(sender),
            workers,
        })
    }

    /// The number of worker threads.
    pub fn workers(&self) -> usize {
        self.workers.len()
    }

    /// Queues `f`. Refuses with [`HostError::PoolBusy`] when the queue is
    /// full.
    pub fn submit<T, F>(&self, f: F) -> Result<CallHandle<T>, HostError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let (tx, rx) = mpsc::sync_channel(1);
        let job: Job = Box::new(move || {
            // The receiver may be gone if the caller stopped waiting.
            let _ = tx.send(f());
        });
        let sender = self.sender.as_ref().ok_or(HostError::PoolBusy)?;
        match sender.try_send(job) {
            Ok(()) => Ok(CallHandle { rx }),
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => Err(HostError::PoolBusy),
        }
    }
}

fn worker(rx: &Mutex<Receiver<Job>>) {
    loop {
        let job = {
            let Ok(guard) = rx.lock() else { return };
            match guard.recv() {
                Ok(job) => job,
                Err(_) => return,
            }
        };
        // A panic in host code must not shrink the pool; the caller sees
        // `CallPanicked` because the job's sender is dropped unsent.
        let _ = catch_unwind(AssertUnwindSafe(job));
    }
}

impl Drop for CallPool {
    fn drop(&mut self) {
        self.sender.take();
        for t in self.workers.drain(..) {
            let _ = t.join();
        }
    }
}
