//! What is happening to a root right now, for `GET /api/status` and `GET /api/events`.

use std::convert::Infallible;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::response::sse::{Event, Sse};
use futures_util::Stream;
use futures_util::stream::unfold;
use serde::Serialize;
use tokio::time::{Instant, sleep};
use tracing::warn;

use crate::db::Repository;
use crate::domain::{Scan, ScanProgress, ScanStatus};
use crate::scanner::queue::ScanQueue;

/// How often a root is checked for changes, which limits events to two a second.
const CHECK_INTERVAL: Duration = Duration::from_millis(500);

/// An unchanged status is sent again after this long, so clients can tell a quiet stream from one
/// that a proxy is holding back.
const REPEAT_INTERVAL: Duration = Duration::from_secs(10);

/// The state of a root's scans.
#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub root_path: String,
    pub running_scan: Option<Scan>,
    /// Counters for `running_scan`.
    pub progress: Option<ScanProgress>,
    /// How much of `running_scan` is done, from 0 to 99, or `None` on a first scan.
    pub estimated_percent: Option<u8>,
    /// Whether a scan of this root is waiting for another root's scan to finish.
    pub queued: bool,
    /// The newest scan that completed.
    pub completed_scan: Option<Scan>,
    /// The newest scan that ended, if it failed or was interrupted.
    pub failed_scan: Option<Scan>,
    /// The newest rescan of one folder that ended, so that screens can tell when to reload.
    pub last_rescan: Option<Scan>,
}

/// Reads the status of one root.
pub struct StatusReader {
    repository: Arc<Repository>,
    queue: Arc<ScanQueue>,
    root_path: String,
    /// The number of files in a completed scan, which does not change.
    files_in: Option<(i64, u64)>,
}

impl StatusReader {
    pub fn new(repository: Arc<Repository>, queue: Arc<ScanQueue>, root_path: String) -> Self {
        Self {
            repository,
            queue,
            root_path,
            files_in: None,
        }
    }

    pub fn read(&mut self) -> anyhow::Result<Status> {
        let scans = self.repository.list_scans(Some(&self.root_path))?;
        let newest = |status| scans.iter().find(|scan| scan.status == status).cloned();
        let running_scan = newest(ScanStatus::Running);
        let completed_scan = newest(ScanStatus::Completed);
        let progress = match &running_scan {
            Some(scan) => {
                let progress = self.repository.progress(&self.root_path, Some(scan.id))?;
                progress.effective_scan.progress
            }
            None => None,
        };
        // The last full scan says nothing about how long a rescan of one folder takes.
        let is_full = running_scan
            .as_ref()
            .is_some_and(|scan| scan.partial_path.is_none());
        let estimated_percent = match (&progress, &completed_scan) {
            (Some(progress), Some(completed)) if is_full => {
                estimate_percent(progress.files_processed, self.files_in(completed.id)?)
            }
            _ => None,
        };
        let last_rescan = self.repository.last_rescan(&self.root_path)?;
        let ended = scans.iter().find(|scan| scan.status != ScanStatus::Running);
        let ended = last_rescan
            .as_ref()
            .filter(|rescan| ended.is_none_or(|scan| scan.id < rescan.id))
            .or(ended);
        Ok(Status {
            root_path: self.root_path.clone(),
            progress,
            estimated_percent,
            running_scan,
            queued: self.queue.is_queued(Path::new(&self.root_path)),
            failed_scan: ended
                .filter(|scan| matches!(scan.status, ScanStatus::Failed | ScanStatus::Abandoned))
                .cloned(),
            completed_scan,
            last_rescan,
        })
    }

    fn files_in(&mut self, scan_id: i64) -> anyhow::Result<u64> {
        if let Some((id, files)) = self.files_in
            && id == scan_id
        {
            return Ok(files);
        }
        let files = self
            .repository
            .view(&self.root_path, Some(scan_id), |_, view| {
                Ok(view.root()?.map_or(0, |root| root.node.file_count))
            })?;
        self.files_in = Some((scan_id, files));
        Ok(files)
    }
}

/// Estimate how much of a scan is done from how many files the previous one found.
///
/// It stops at 99, because the root may have grown and saving takes time too. It cannot go
/// backwards, since the count only rises.
fn estimate_percent(files: u64, previous_files: u64) -> Option<u8> {
    let percent = files.saturating_mul(100).checked_div(previous_files)?;
    Some(percent.min(99) as u8)
}

/// Send the status when it changes. The first one is sent at once.
pub fn events(reader: StatusReader) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    struct Sent {
        status: String,
        at: Instant,
    }
    let stream = unfold((reader, None::<Sent>), |(mut reader, sent)| async move {
        loop {
            if sent.is_some() {
                sleep(CHECK_INTERVAL).await;
            }
            // An open stream would keep the server from shutting down.
            if reader.queue.is_stopping() {
                return None;
            }
            // End the stream if this fails. The browser will connect again.
            let status = reader
                .read()
                .and_then(|status| Ok(serde_json::to_string(&status)?))
                .inspect_err(|error| warn!("unable to read the scan status: {error:#}"))
                .ok()?;
            if let Some(sent) = &sent
                && sent.status == status
                && sent.at.elapsed() < REPEAT_INTERVAL
            {
                continue;
            }
            let event = Event::default().data(&status);
            let at = Instant::now();
            return Some((Ok(event), (reader, Some(Sent { status, at }))));
        }
    });
    Sse::new(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_stops_at_99_and_needs_a_previous_scan() {
        assert_eq!(estimate_percent(0, 200), Some(0));
        assert_eq!(estimate_percent(50, 200), Some(25));
        assert_eq!(estimate_percent(200, 200), Some(99));
        assert_eq!(estimate_percent(900, 200), Some(99));
        assert_eq!(estimate_percent(900, 0), None);
    }
}
