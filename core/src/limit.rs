//! The speed that all downloads share.

use std::{
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// Bytes per second, 0 for no limit.
pub struct Limiter {
    rate: AtomicU64,
    /// When the bytes that were taken so far will have been paid for.
    until: Mutex<Instant>,
}

impl Limiter {
    pub fn new(rate: u64) -> Self {
        Self { rate: AtomicU64::new(rate), until: Mutex::new(Instant::now()) }
    }

    pub fn set(&self, rate: u64) {
        self.rate.store(rate, Relaxed);
        *self.until.lock().unwrap() = Instant::now();
    }

    /// How much to read at once, so that a slow limit does not come in bursts.
    pub fn step(&self) -> usize {
        match self.rate.load(Relaxed) {
            0 => 128 * 1024,
            rate => (rate / 20).clamp(1024, 64 * 1024) as usize,
        }
    }

    /// Waits until these bytes fit in, or until `stop` says so.
    pub fn pay(&self, bytes: usize, stop: impl Fn() -> bool) {
        let rate = self.rate.load(Relaxed);
        if rate == 0 {
            return;
        }
        let ready = {
            let mut until = self.until.lock().unwrap();
            *until = (*until).max(Instant::now()) + Duration::from_secs_f64(bytes as f64 / rate as f64);
            *until
        };
        while let Some(left) = ready.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
            if stop() || self.rate.load(Relaxed) != rate {
                return;
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
    }
}
