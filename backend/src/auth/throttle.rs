//! Slows down password guessing.
//!
//! There are no accounts, and behind a proxy everyone has the same address, so the limit applies to
//! all attempts together. Someone who keeps guessing can therefore delay others who sign in with the
//! password. Existing sessions and signing in with OIDC are not affected.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::Semaphore;
use tokio::time::Instant;

/// Attempts that can be waiting at once. More are turned away.
const CONCURRENT: usize = 4;
/// Longest wait after a wrong password. The first is one second, and each one doubles it.
const MAX_DELAY: Duration = Duration::from_secs(16);
/// Wrong passwords are forgotten after this long without another.
const FORGET_AFTER: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Rejected,
    /// Too many other attempts are being held back, so this one was not checked.
    Busy,
}

pub struct Throttle {
    slots: Arc<Semaphore>,
    failures: Mutex<(u32, Instant)>,
}

impl Throttle {
    pub fn new() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(CONCURRENT)),
            failures: Mutex::new((0, Instant::now())),
        }
    }

    /// Run `check`, and hold back the answer if it fails.
    pub async fn attempt(&self, check: impl FnOnce() -> bool) -> Outcome {
        let Ok(slot) = Arc::clone(&self.slots).try_acquire_owned() else {
            return Outcome::Busy;
        };
        if check() {
            return Outcome::Accepted;
        }
        let delay = self.record_failure();
        // The wait runs in its own task, so hanging up does not free the slot early.
        let wait = tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            drop(slot);
        });
        let _ = wait.await;
        Outcome::Rejected
    }

    fn record_failure(&self) -> Duration {
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let (count, last) = *failures;
        let count = if last.elapsed() > FORGET_AFTER {
            0
        } else {
            count
        };
        *failures = (count.saturating_add(1), Instant::now());
        Duration::from_secs(1 << count.min(10)).min(MAX_DELAY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn wrong_passwords_wait_longer_each_time_until_forgotten() {
        let throttle = Throttle::new();
        for expected in [1, 2, 4, 8, 16, 16] {
            let start = Instant::now();
            assert_eq!(throttle.attempt(|| false).await, Outcome::Rejected);
            assert_eq!(start.elapsed().as_secs(), expected);
        }

        let start = Instant::now();
        assert_eq!(throttle.attempt(|| true).await, Outcome::Accepted);
        assert_eq!(start.elapsed().as_secs(), 0);

        tokio::time::sleep(FORGET_AFTER + Duration::from_secs(1)).await;
        let start = Instant::now();
        throttle.attempt(|| false).await;
        assert_eq!(start.elapsed().as_secs(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn hanging_up_does_not_free_a_slot() {
        let throttle = Throttle::new();
        for _ in 0..CONCURRENT {
            let hung_up =
                tokio::time::timeout(Duration::from_millis(1), throttle.attempt(|| false));
            assert!(hung_up.await.is_err());
        }
        assert_eq!(throttle.attempt(|| true).await, Outcome::Busy);

        tokio::time::sleep(MAX_DELAY).await;
        assert_eq!(throttle.attempt(|| true).await, Outcome::Accepted);
    }
}
