//! Suggestions, worked out when a scan is saved and kept with it.

use std::path::Path;

use rusqlite::{Connection, Transaction, params};

use super::{Repository, latest_completed_id, latest_scan};
use crate::domain::{ScanStatus, SuggestionLevel, SuggestionResponse, SuggestionView};
use crate::scanner::tree::ScanTree;
use crate::suggestions::{self, MOST, Suggestion};

/// Save the suggestions of a full scan of `root`.
pub fn save(
    transaction: &Transaction<'_>,
    scan_id: i64,
    root: &str,
    tree: &ScanTree,
) -> rusqlite::Result<()> {
    insert(
        transaction,
        scan_id,
        &suggestions::find(Path::new(root), tree),
    )
}

/// Save the suggestions after a rescan of one folder: those of the scan before, with what is inside
/// the folder looked at again. A suggestion that contains the folder changes size by as much.
pub fn save_rescan(
    transaction: &Transaction<'_>,
    scan_id: i64,
    previous_scan_id: i64,
    folder: &str,
    tree: &ScanTree,
    size_before: u64,
) -> rusqlite::Result<()> {
    let size_after = tree
        .nodes()
        .first()
        .map_or(0, |node| node.counted.allocated_bytes);
    let mut covered = false;
    let mut statement =
        transaction.prepare("SELECT path, rule, size_bytes FROM suggestion WHERE scan_id = ?1")?;
    let mut rows = statement.query([previous_scan_id])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let rule: String = row.get(1)?;
        let mut size_bytes: u64 = row.get(2)?;
        if Path::new(folder).starts_with(&path) {
            covered = true;
            size_bytes = (size_bytes + size_after).saturating_sub(size_before);
        } else if Path::new(&path).starts_with(folder) {
            continue;
        }
        if let Some(rule) = suggestions::rule(&rule)
            && size_bytes > 0
        {
            let kept = Suggestion {
                path,
                rule,
                size_bytes,
            };
            insert(transaction, scan_id, &[kept])?;
        }
    }
    if !covered {
        insert(
            transaction,
            scan_id,
            &suggestions::find(Path::new(folder), tree),
        )?;
    }
    Ok(())
}

fn insert(connection: &Connection, scan_id: i64, found: &[Suggestion]) -> rusqlite::Result<()> {
    let mut statement = connection.prepare_cached(
        "INSERT INTO suggestion (scan_id, path, rule, size_bytes) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO NOTHING",
    )?;
    for suggestion in found {
        statement.execute(params![
            scan_id,
            suggestion.path,
            suggestion.rule.id,
            suggestion.size_bytes
        ])?;
    }
    Ok(())
}

impl Repository {
    /// What the latest completed scan of a root suggests clearing, largest first.
    pub fn suggestions(&self, root_path: &str) -> anyhow::Result<SuggestionResponse> {
        self.read(|connection| {
            let scan = latest_scan(connection, root_path, ScanStatus::Completed)?;
            let mut response = SuggestionResponse {
                scan,
                suggestions: Vec::new(),
                usually_safe_bytes: 0,
                check_first_bytes: 0,
            };
            // A rescan of one folder comes after the full scan, and has newer suggestions.
            let Some(scan_id) = latest_completed_id(connection, root_path)? else {
                return Ok(response);
            };
            let mut statement = connection.prepare_cached(
                "SELECT path, rule, size_bytes FROM suggestion WHERE scan_id = ?1
                 ORDER BY size_bytes DESC, path LIMIT ?2",
            )?;
            let mut rows = statement.query(params![scan_id, MOST])?;
            while let Some(row) = rows.next()? {
                let rule: String = row.get(1)?;
                // A rule from a newer or older version of rooted is left out.
                let Some(rule) = suggestions::rule(&rule) else {
                    continue;
                };
                let size_bytes = row.get(2)?;
                let level = match rule.usually_safe {
                    true => {
                        response.usually_safe_bytes += size_bytes;
                        SuggestionLevel::UsuallySafe
                    }
                    false => {
                        response.check_first_bytes += size_bytes;
                        SuggestionLevel::CheckFirst
                    }
                };
                response.suggestions.push(SuggestionView {
                    path: row.get(0)?,
                    size_bytes,
                    level,
                    reason: rule.reason.to_string(),
                    command: rule.command.map(|(command, _)| command.to_string()),
                    command_note: rule.command.map(|(_, note)| note.to_string()),
                });
            }
            Ok(response)
        })
    }
}
