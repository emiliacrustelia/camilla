//! The bounded pool that runs wasmtime calls (01 §1.1; DEC-22 "Process
//! model").
//!
//! wasmtime's sync API blocks, so the service hands each top-level call to
//! one of a few worker threads. The queue is bounded: when it is full,
//! [`CallPool::submit`] refuses at once instead of piling up work.
//!
//! Only workers have a native stack sized for a full chain of nested
//! Stores plus render-core ([`WORKER_STACK_BYTES`]), so every top-level
//! module call runs here: [`crate::linker::ModuleHost`] submits its own
//! calls and waits for them (04 M9).

use std::cell::Cell;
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

thread_local! {
    /// Set on every worker thread, whichever pool it belongs to.
    static ON_WORKER: Cell<bool> = const { Cell::new(false) };
}

/// Whether the current thread is a call-pool worker, and so has the
/// worker's native stack (04 M9). A top-level call made on a worker runs
/// there rather than wait for another worker, which could be itself.
pub(crate) fn on_worker() -> bool {
    ON_WORKER.with(Cell::get)
}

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
    ON_WORKER.with(|w| w.set(true));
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
        let me = thread::current().id();
        for t in self.workers.drain(..) {
            // A job holding the last owner of its own pool drops it on a
            // worker, which can't join itself; that worker ends on its own
            // once the queue is closed and empty.
            if t.thread().id() != me {
                let _ = t.join();
            }
        }
    }
}
