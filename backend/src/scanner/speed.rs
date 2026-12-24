//! How hard a scan works the machine.

use std::thread;
use std::time::{Duration, Instant};

use anyhow::bail;

use super::cancel::CancelFlag;

/// How long a gentle scan works before it rests for about the same time.
const SLICE: Duration = Duration::from_millis(50);

/// The longest a resting scan goes without looking for a request to stop.
const NAP: Duration = Duration::from_millis(20);

/// How fast a scan reads. It never changes what a scan finds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Speed {
    /// Several threads, without pausing.
    #[default]
    Normal,
    /// One thread at low priority that rests as long as it works.
    Gentle,
}

impl Speed {
    /// Parse `normal` or `gentle`.
    pub fn parse(value: &str) -> anyhow::Result<Self> {
        match value.trim() {
            "normal" => Ok(Self::Normal),
            "gentle" => Ok(Self::Gentle),
            other => bail!("speed {other:?} is not normal or gentle"),
        }
    }
}

/// Rests a gentle scan between slices of work.
///
/// The rest is as long as the work before it, including time spent waiting for the disk, so a scan
/// slows down by itself when the disk is busy.
#[derive(Debug)]
pub struct Pacer {
    resumed: Instant,
}

impl Pacer {
    pub fn new() -> Self {
        Self {
            resumed: Instant::now(),
        }
    }

    /// Sleep if a slice of work has been done, waking early if the scan is cancelled.
    pub fn rest_if_due(&mut self, cancel: &CancelFlag) {
        let worked = self.resumed.elapsed();
        if worked < SLICE {
            return;
        }
        let rest = Instant::now();
        while !cancel.is_cancelled() {
            let Some(left) = worked.checked_sub(rest.elapsed()) else {
                break;
            };
            thread::sleep(left.min(NAP));
        }
        self.resumed = Instant::now();
    }
}

/// Lower this thread's CPU and disk priority. Threads it starts afterwards inherit both.
///
/// Only Linux can do this for one thread. Failures are ignored, because resting is what a gentle
/// scan relies on: some I/O schedulers disregard disk priority anyway.
pub fn lower_priority() {
    #[cfg(target_os = "linux")]
    // SAFETY: both calls take plain integers and change only the calling thread's scheduling.
    unsafe {
        const IOPRIO_WHO_PROCESS: libc::c_int = 1;
        /// The lowest level of the best-effort class. The idle class could stall for hours.
        const LOWEST_BEST_EFFORT: libc::c_int = (2 << 13) | 7;
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        libc::syscall(
            libc::SYS_ioprio_set,
            IOPRIO_WHO_PROCESS,
            0,
            LOWEST_BEST_EFFORT,
        );
    }
}
