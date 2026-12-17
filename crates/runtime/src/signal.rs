//! Stop / wake signal for background threads (AI indexer, retention).

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Default)]
pub(crate) struct SignalState {
    stop: bool,
    kick: bool,
}

/// Wakes or stops a background thread.
#[derive(Debug, Default)]
pub(crate) struct Signal {
    state: Mutex<SignalState>,
    cv: Condvar,
}

impl Signal {
    /// Wait up to `d`; returns `true` if the thread should stop.
    pub(crate) fn wait(&self, d: Duration) -> bool {
        let guard = lock(&self.state);
        let (mut g, _) = self
            .cv
            .wait_timeout_while(guard, d, |s| !s.stop && !s.kick)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.kick = false;
        g.stop
    }
    pub(crate) fn stopped(&self) -> bool {
        lock(&self.state).stop
    }
    pub(crate) fn stop(&self) {
        lock(&self.state).stop = true;
        self.cv.notify_all();
    }
    pub(crate) fn kick(&self) {
        lock(&self.state).kick = true;
        self.cv.notify_all();
    }
}
