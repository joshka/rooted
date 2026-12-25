//! What alerts have already been sent.

use rusqlite::{OptionalExtension, params};

use super::Repository;

impl Repository {
    pub fn alert_state(&self, key: &str) -> anyhow::Result<Option<i64>> {
        self.read(|connection| {
            let sql = "SELECT value FROM alert_state WHERE key = ?1";
            Ok(connection
                .query_row(sql, [key], |row| row.get(0))
                .optional()?)
        })
    }

    /// Remember a value, or forget the key with `None`.
    pub fn set_alert_state(&self, key: &str, value: Option<i64>) -> anyhow::Result<()> {
        let writer = self.writer()?;
        match value {
            Some(value) => writer.execute(
                "INSERT OR REPLACE INTO alert_state (key, value) VALUES (?1, ?2)",
                params![key, value],
            )?,
            None => writer.execute("DELETE FROM alert_state WHERE key = ?1", [key])?,
        };
        Ok(())
    }
}
