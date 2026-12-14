//! The epoch ticker: one thread per engine, shared by module and
//! render-core Stores (01 §1.1, §4.3).
//!
//! It advances the epoch by the milliseconds that actually elapsed on the
//! monotonic clock, not by one per `sleep(1 ms)`, so a 2,000 ms deadline
//! fires at 2 s and matches the worker's watchdog (DEC-16, S04: sleeping
//! 1 ms took 1.25 ms on macOS).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use wasmtime::Engine;

use crate::HostError;

/// The running ticker; dropping it stops and joins the thread.
#[derive(Debug)]
pub struct EpochTicker {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl EpochTicker {
    /// Starts the ticker thread for `engine`.
    pub fn start(engine: Engine) -> Result<Self, HostError> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("epoch-ticker".into())
            .spawn(move || run(&engine, &flag))
            .map_err(|e| HostError::Thread(e.to_string()))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

fn run(engine: &Engine, stop: &AtomicBool) {
    let start = Instant::now();
    let mut ticks: u128 = 0;
    while !stop.load(Ordering::Acquire) {
        thread::park_timeout(Duration::from_millis(crate::engine::TICK_MS));
        let elapsed = start.elapsed().as_millis() / u128::from(crate::engine::TICK_MS);
        while ticks < elapsed {
            engine.increment_epoch();
            ticks += 1;
        }
    }
}

impl Drop for EpochTicker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            // The thread only loops and ticks; a join error would mean it
            // panicked, and there is nothing left to clean up.
            let _ = t.join();
        }
    }
}
