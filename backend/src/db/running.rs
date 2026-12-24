//! Scans in progress, which exist only in memory until they finish.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use anyhow::anyhow;

use crate::domain::ScanProgress;
use crate::scanner::tree::{NodeId, ScanTree};

/// A scan in progress, shared between the scanner that fills it and the queries that show it.
#[derive(Debug)]
pub struct RunningScan {
    found: RwLock<FoundSoFar>,
    progress: Mutex<ScanProgress>,
}

/// What a running scan has found.
#[derive(Debug, Default)]
pub struct FoundSoFar {
    pub tree: ScanTree,
    /// Direct children of the root whose contents have all been found.
    pub finished: HashSet<NodeId>,
}

impl RunningScan {
    pub fn new(progress: ScanProgress) -> Self {
        Self {
            found: RwLock::default(),
            progress: Mutex::new(progress),
        }
    }

    pub fn read(&self) -> anyhow::Result<RwLockReadGuard<'_, FoundSoFar>> {
        self.found
            .read()
            .map_err(|_| anyhow!("the scan stopped unexpectedly"))
    }

    /// Hold this only for as long as it takes to add an entry, because it blocks queries.
    pub fn write(&self) -> anyhow::Result<RwLockWriteGuard<'_, FoundSoFar>> {
        self.found
            .write()
            .map_err(|_| anyhow!("the scan stopped unexpectedly"))
    }

    pub fn progress(&self) -> anyhow::Result<MutexGuard<'_, ScanProgress>> {
        self.progress
            .lock()
            .map_err(|_| anyhow!("the scan stopped unexpectedly"))
    }
}
