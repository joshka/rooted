//! Reading stored files and folders as they were at a scan.
//!
//! Each item has a row only for the scans in which it changed, so its state at any scan is its
//! latest row at or before that scan. A folder also has a row whenever something inside it changed,
//! even if its own figures came out the same.

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, OptionalExtension, Row, params};

/// Identifies a path, whatever its state.
pub type ItemId = i64;

/// The parent of every scan root.
pub const NO_PARENT: ItemId = 0;

/// What an item is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// It no longer exists. Everything that was inside it has its own row saying so.
    Removed = 0,
    Folder = 1,
    File = 2,
    Symlink = 3,
    /// A socket, pipe or device.
    Other = 4,
}

impl FromSql for Kind {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_i64()? {
            0 => Ok(Self::Removed),
            1 => Ok(Self::Folder),
            2 => Ok(Self::File),
            3 => Ok(Self::Symlink),
            4 => Ok(Self::Other),
            other => Err(FromSqlError::OutOfRange(other)),
        }
    }
}

/// The stored figures for an item. A folder's cover everything inside it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    pub kind: Kind,
    pub size_bytes: u64,
    pub apparent_size_bytes: u64,
    pub file_count: u64,
    pub child_count: u64,
    /// How many files and folders inside could not be read.
    pub unreadable_count: u64,
    /// Milliseconds since 1970.
    pub modified_at: Option<i64>,
}

impl State {
    /// The state of something that no longer exists.
    pub const REMOVED: Self = Self {
        kind: Kind::Removed,
        size_bytes: 0,
        apparent_size_bytes: 0,
        file_count: 0,
        child_count: 0,
        unreadable_count: 0,
        modified_at: None,
    };

    pub fn exists(&self) -> bool {
        self.kind != Kind::Removed
    }

    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            kind: row.get("kind")?,
            size_bytes: row.get("size_bytes")?,
            apparent_size_bytes: row.get("apparent_size_bytes")?,
            file_count: row.get("file_count")?,
            child_count: row.get("child_count")?,
            unreadable_count: row.get("unreadable_count")?,
            modified_at: row.get("modified_at")?,
        })
    }
}

/// An item and its state at the scan asked for.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: ItemId,
    pub name: String,
    pub state: State,
    /// The scan in which it last changed. For a folder, that includes anything inside it.
    pub changed_in: i64,
}

/// Find an item's identifier by name, whether or not it still exists.
pub fn id(connection: &Connection, parent: ItemId, name: &str) -> rusqlite::Result<Option<ItemId>> {
    connection
        .prepare_cached("SELECT id FROM item WHERE parent_id = ?1 AND name = ?2")?
        .query_row(params![parent, name], |row| row.get(0))
        .optional()
}

/// Every scan in which an item changed, oldest first, with what it became.
pub fn states(connection: &Connection, item: ItemId) -> rusqlite::Result<Vec<(i64, State)>> {
    connection
        .prepare_cached("SELECT * FROM item_change WHERE item_id = ?1 ORDER BY scan_id")?
        .query_map([item], |row| Ok((row.get("scan_id")?, State::read(row)?)))?
        .collect()
}

/// Find an item by name, including one that has been removed by then.
pub fn child(
    connection: &Connection,
    parent: ItemId,
    name: &str,
    scan_id: i64,
) -> rusqlite::Result<Option<Item>> {
    connection
        .prepare_cached(&select("item.parent_id = ?1 AND item.name = ?3"))?
        .query_row(params![parent, scan_id, name], read_item)
        .optional()
}

/// List a folder's items, including those that have been removed by then.
pub fn children(
    connection: &Connection,
    parent: ItemId,
    scan_id: i64,
) -> rusqlite::Result<Vec<Item>> {
    connection
        .prepare_cached(&select("item.parent_id = ?1"))?
        .query_map(params![parent, scan_id], read_item)?
        .collect()
}

fn select(condition: &str) -> String {
    format!(
        "SELECT item.id, item.name, item_change.*
         FROM item JOIN item_change ON item_change.item_id = item.id
         WHERE {condition} AND item_change.scan_id = (
             SELECT max(scan_id) FROM item_change WHERE item_id = item.id AND scan_id <= ?2
         )"
    )
}

fn read_item(row: &Row<'_>) -> rusqlite::Result<Item> {
    Ok(Item {
        id: row.get("id")?,
        name: row.get("name")?,
        state: State::read(row)?,
        changed_in: row.get("scan_id")?,
    })
}
