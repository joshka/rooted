//! The stored figures that metrics and alerts report about a root.

use anyhow::Context;
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};

use super::{Repository, latest_scan};
use crate::domain::ScanStatus;

/// How a root's scans stand.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScanFigures {
    /// The last completed scan, if any.
    pub completed: Option<CompletedScan>,
    /// The last full scan that ended, however it ended.
    pub last_ended: Option<EndedScan>,
}

#[derive(Clone, Copy, Debug)]
pub struct CompletedScan {
    pub size_bytes: u64,
    pub file_count: u64,
    pub unreadable_paths: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct EndedScan {
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub completed: bool,
}

impl Repository {
    /// Read how a root's scans stand, without looking below its top folder.
    pub fn scan_figures(&self, root_path: &str) -> anyhow::Result<ScanFigures> {
        let completed = self.read(|connection| {
            let Some(scan) = latest_scan(connection, root_path, ScanStatus::Completed)? else {
                return Ok(None);
            };
            let view = self.saved_view(connection, root_path, scan.id);
            let Some(root) = view.root()? else {
                return Ok(None);
            };
            // Only a full scan has looked everywhere for unreadable paths.
            let unreadable_paths = connection.query_row(
                "SELECT count(*) FROM scan_issue WHERE scan_id = (
                     SELECT max(id) FROM scan
                     WHERE root_path = ?1 AND status = ?2 AND partial_path IS NULL
                 )",
                params![root_path, ScanStatus::Completed.as_str()],
                |row| row.get(0),
            )?;
            Ok(Some(CompletedScan {
                size_bytes: root.node.size_bytes,
                file_count: root.node.file_count,
                unreadable_paths,
            }))
        })?;
        let last_ended = self.read(|connection| {
            connection
                .query_row(
                    "SELECT started_at, completed_at, status FROM scan
                     WHERE root_path = ?1 AND status != ?2 AND partial_path IS NULL
                     ORDER BY id DESC LIMIT 1",
                    params![root_path, ScanStatus::Running.as_str()],
                    |row| {
                        Ok(EndedScan {
                            started_at: row.get(0)?,
                            completed_at: row.get(1)?,
                            completed: ScanStatus::from_db(&row.get::<_, String>(2)?)
                                == ScanStatus::Completed,
                        })
                    },
                )
                .optional()
                .context("find the last scan that ended")
        })?;
        Ok(ScanFigures {
            completed,
            last_ended,
        })
    }
}
