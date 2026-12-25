//! Keeping a root's history with its ID when it is mounted somewhere else.
//!
//! Scans are stored by path. The `root` table remembers which path each configured ID had, so that a
//! changed path can be followed by renaming what was stored.

use std::collections::HashMap;

use anyhow::Context;
use rusqlite::{Transaction, params};
use tracing::{info, warn};

use super::Repository;
use super::items::NO_PARENT;

impl Repository {
    /// Move each root's history to the path it is configured with now, given `(id, path)` pairs.
    ///
    /// A path that already has history of its own is left alone, and so is the history at the old
    /// path: merging two would make comparisons meaningless.
    pub fn follow_roots(&self, roots: &[(&str, &str)]) -> anyhow::Result<()> {
        let mut writer = self.writer()?;
        let transaction = writer.transaction()?;
        let stored: HashMap<String, String> = transaction
            .prepare("SELECT id, path FROM root")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;

        // Move everything out of the way first, so that two roots can swap paths.
        let mut moves = Vec::new();
        for (index, &(id, path)) in roots.iter().enumerate() {
            if let Some(old) = stored.get(id).filter(|old| *old != path) {
                // No path contains a NUL, so this cannot be taken.
                let aside = format!("\0{index}");
                rename(&transaction, old, &aside)?;
                moves.push((id, old.as_str(), aside, path));
            }
        }
        for (id, old, aside, path) in moves {
            if has_history(&transaction, path)? {
                warn!(
                    "root {id:?} moved to {path}, which already has history, so the history of \
                     {old} was not moved there"
                );
                if !has_history(&transaction, old)? {
                    rename(&transaction, &aside, old)?;
                }
            } else {
                rename(&transaction, &aside, path)?;
                info!("root {id:?} moved from {old} to {path}, and its history with it");
            }
        }

        for (id, path) in roots {
            transaction.execute("DELETE FROM root WHERE path = ?1 AND id <> ?2", [path, id])?;
            transaction.execute(
                "INSERT INTO root (id, path) VALUES (?1, ?2)
                 ON CONFLICT (id) DO UPDATE SET path = excluded.path",
                [id, path],
            )?;
        }
        transaction
            .commit()
            .context("record where each root is mounted")
    }
}

fn has_history(transaction: &Transaction<'_>, path: &str) -> rusqlite::Result<bool> {
    transaction
        .prepare("SELECT 1 FROM scan WHERE root_path = ?1")?
        .exists([path])
}

/// Change a root's path everywhere it is stored.
fn rename(transaction: &Transaction<'_>, from: &str, to: &str) -> anyhow::Result<()> {
    // Replace `from` at the start of a path, but not where it is only the start of a longer name.
    let replace = |table: &str, column: &str| {
        format!(
            "UPDATE {table} SET {column} = ?2 || substr({column}, length(?1) + 1)
             WHERE ({column} = ?1 OR substr({column}, 1, length(?1) + 1) = ?1 || '/')
                 AND scan_id IN (SELECT id FROM scan WHERE root_path = ?1)"
        )
    };
    transaction.execute(
        "UPDATE OR REPLACE disk_sample SET root_path = ?2 WHERE root_path = ?1",
        [from, to],
    )?;
    // Keys are `scan:<root>` and `disk:<root>`.
    transaction.execute(
        "UPDATE OR REPLACE alert_state SET key = substr(key, 1, 5) || ?2
         WHERE key IN ('scan:' || ?1, 'disk:' || ?1)",
        [from, to],
    )?;
    transaction.execute(&replace("scan_issue", "path"), [from, to])?;
    transaction.execute(
        "UPDATE scan SET partial_path = ?2 || substr(partial_path, length(?1) + 1)
         WHERE root_path = ?1 AND partial_path IS NOT NULL",
        [from, to],
    )?;
    transaction.execute(
        "UPDATE scan SET root_path = ?2 WHERE root_path = ?1",
        [from, to],
    )?;
    transaction.execute(
        "UPDATE item SET name = ?3 WHERE parent_id = ?1 AND name = ?2",
        params![NO_PARENT, from, to],
    )?;
    Ok(())
}
