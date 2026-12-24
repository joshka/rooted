//! Stopping a scan on purpose.
//!
//! One [`CancelFlag`] is shared by the walk, the save and whoever may ask the scan to stop. The last
//! step goes through [`CancelFlag::finish`], so that a request to stop either wins and the scan is
//! discarded, or is refused because the results are already in place.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The error a scan ends with when it was asked to stop.
#[derive(Debug)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the scan was cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Asks one scan to stop. Clones share the request.
#[derive(Clone, Debug, Default)]
pub struct CancelFlag(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    cancelled: AtomicBool,
    finished: Mutex<bool>,
}

impl CancelFlag {
    /// Ask the scan to stop. Returns `false` if it has already finished.
    pub fn cancel(&self) -> bool {
        let finished = lock(&self.0.finished);
        if !*finished {
            self.0.cancelled.store(true, Ordering::Relaxed);
        }
        !*finished
    }

    /// Whether the scan has been asked to stop.
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    /// Fail with [`Cancelled`] if the scan has been asked to stop.
    pub fn check(&self) -> anyhow::Result<()> {
        if self.is_cancelled() {
            return Err(Cancelled.into());
        }
        Ok(())
    }

    /// Run the step that makes the results count, unless the scan has been asked to stop.
    pub fn finish(&self, commit: impl FnOnce() -> anyhow::Result<()>) -> anyhow::Result<()> {
        let mut finished = lock(&self.0.finished);
        self.check()?;
        commit()?;
        *finished = true;
        Ok(())
    }
}

/// Lock state made of plain values, which stay usable after a panic.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
