//! Search by name, and the largest files under a folder, in one completed scan.
//!
//! Both look at every stored name, held in memory for the latest scan of each root. Reading a
//! million entries from the database takes about a second, and looking through them in memory a
//! few tens of milliseconds, so there is no full-text index to keep up to date.

use std::cmp::Reverse;
use std::sync::Arc;

use anyhow::anyhow;
use jiff::Timestamp;
use rusqlite::Connection;

use super::items::{ItemId, Kind, NO_PARENT};
use super::{Repository, get_scan, latest_completed_id, latest_scan};
use crate::domain::{EntryType, ScanStatus, SearchHit, SearchResponse};

/// The most results returned.
const LIMIT: usize = 100;

/// What to look for below `path`.
#[derive(Debug, Default)]
pub struct Search {
    /// Part of a name, in any case. Without it, only files are listed.
    pub text: String,
    pub min_size_bytes: u64,
    /// The end of a file name after its last dot, in any case, with or without the dot.
    pub extension: String,
}

/// Everything a search of one scan looks at.
pub(super) struct Index {
    scan_id: i64,
    names: Names,
    states: Vec<Option<Found>>,
}

impl Index {
    fn read(connection: &Connection, scan_id: i64) -> rusqlite::Result<Self> {
        let names = Names::read(connection)?;
        let states = read_states(connection, names.items.len(), scan_id)?;
        Ok(Self {
            scan_id,
            names,
            states,
        })
    }
}

/// An item's latest state at the scan searched.
#[derive(Clone, Copy)]
struct Found {
    kind: Kind,
    size_bytes: u64,
    modified_at: Option<i64>,
}

/// Every stored name, indexed by item.
#[derive(Default)]
struct Names {
    /// All names end to end, to avoid an allocation each.
    text: String,
    items: Vec<Name>,
}

#[derive(Clone, Copy, Default)]
struct Name {
    parent: ItemId,
    start: usize,
    end: usize,
}

impl Names {
    fn read(connection: &Connection) -> rusqlite::Result<Self> {
        let mut names = Self::default();
        let mut statement = connection.prepare_cached("SELECT id, parent_id, name FROM item")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let id = row.get::<_, ItemId>(0)? as usize;
            let start = names.text.len();
            names.text.push_str(row.get_ref(2)?.as_str()?);
            if names.items.len() <= id {
                names.items.resize(id + 1, Name::default());
            }
            names.items[id] = Name {
                parent: row.get(1)?,
                start,
                end: names.text.len(),
            };
        }
        Ok(names)
    }

    fn get(&self, id: ItemId) -> &str {
        let name = self.items[id as usize];
        &self.text[name.start..name.end]
    }

    fn parent(&self, id: ItemId) -> ItemId {
        self.items[id as usize].parent
    }
}

impl Repository {
    /// Read the present state of a root into memory, so that the next search of it is quick.
    pub fn prepare_search(&self, root_path: &str) -> anyhow::Result<()> {
        self.read(|connection| {
            if let Some(id) = latest_completed_id(connection, root_path)? {
                self.index(connection, root_path, id, true)?;
            }
            Ok(())
        })
    }

    /// The names and states of a scan, kept if it is the latest one of its root.
    fn index(
        &self,
        connection: &Connection,
        root_path: &str,
        scan_id: i64,
        is_latest: bool,
    ) -> anyhow::Result<Arc<Index>> {
        // Held while reading, so that two searches do not both read everything.
        let mut indexes = self
            .search_indexes
            .lock()
            .map_err(|_| anyhow!("search index lock poisoned"))?;
        if let Some(index) = indexes.get(root_path)
            && index.scan_id == scan_id
        {
            return Ok(Arc::clone(index));
        }
        if is_latest {
            // Let go of the old one first, so that two are not held at once.
            indexes.remove(root_path);
        }
        let index = Arc::new(Index::read(connection, scan_id)?);
        if is_latest {
            indexes.insert(root_path.to_string(), Arc::clone(&index));
        }
        Ok(index)
    }

    /// Search a completed scan of a root, by default the latest one.
    ///
    /// Returns `None` if the scan or the folder does not exist. A root that has not been scanned
    /// yet has no results.
    pub fn search(
        &self,
        root_path: &str,
        path: &str,
        scan_id: Option<i64>,
        search: &Search,
    ) -> anyhow::Result<Option<SearchResponse>> {
        let small_file_bytes = self.rules.small_file_bytes;
        self.read(|connection| {
            let latest = latest_scan(connection, root_path, ScanStatus::Completed)?;
            // Rescans of single folders come after the latest full scan, and are part of the present.
            let present = latest_completed_id(connection, root_path)?;
            let scan = match scan_id {
                Some(id) => get_scan(connection, id)?.filter(|scan| {
                    scan.root_path == root_path && scan.status == ScanStatus::Completed
                }),
                None => latest,
            };
            let mut response = SearchResponse {
                scan,
                path: path.to_string(),
                results: Vec::new(),
                total: 0,
                small_file_bytes,
            };
            let chosen = response.scan.as_ref().map(|scan| scan.id);
            let Some(id) = chosen.and_then(|chosen| scan_id.or(present).or(Some(chosen))) else {
                return Ok((scan_id.is_none() && path == root_path).then_some(response));
            };
            let view = self.saved_view(connection, root_path, id);
            let Some(folder) = view.find(path)?.and_then(|node| node.item_id()) else {
                return Ok(None);
            };
            let index = self.index(connection, root_path, id, Some(id) == present)?;
            let Index { names, states, .. } = &*index;
            let mut matches = matches(&index, folder, search);
            response.total = matches.len() as u64;
            let order = |&id: &ItemId| {
                let found = states[id as usize].map_or(0, |found| found.size_bytes);
                (Reverse(found), id)
            };
            if matches.len() > LIMIT {
                matches.select_nth_unstable_by_key(LIMIT, order);
                matches.truncate(LIMIT);
            }
            matches.sort_unstable_by_key(order);
            response.results = matches
                .into_iter()
                .filter_map(|id| {
                    let found = states[id as usize]?;
                    Some(SearchHit {
                        path: full_path(names, id, root_path),
                        name: names.get(id).to_string(),
                        entry_type: match found.kind {
                            Kind::Folder => EntryType::Directory,
                            Kind::Symlink => EntryType::Symlink,
                            Kind::Other => EntryType::Other,
                            Kind::File | Kind::Removed => EntryType::File,
                        },
                        size_bytes: found.size_bytes,
                        modified_at: found
                            .modified_at
                            .and_then(|time| Timestamp::from_millisecond(time).ok()),
                    })
                })
                .collect();
            Ok(Some(response))
        })
    }
}

/// The state of every item at a scan.
fn read_states(
    connection: &Connection,
    items: usize,
    scan_id: i64,
) -> rusqlite::Result<Vec<Option<Found>>> {
    let mut states: Vec<Option<Found>> = vec![None; items];
    // In primary key order, so each item's latest change comes last.
    let mut statement = connection.prepare_cached(
        "SELECT item_id, kind, size_bytes, modified_at FROM item_change WHERE scan_id <= ?1",
    )?;
    let mut rows = statement.query([scan_id])?;
    while let Some(row) = rows.next()? {
        let id = row.get::<_, ItemId>(0)? as usize;
        states[id] = Some(Found {
            kind: row.get(1)?,
            size_bytes: row.get(2)?,
            modified_at: row.get(3)?,
        });
    }
    Ok(states)
}

/// The matching items below `folder`.
fn matches(index: &Index, folder: ItemId, search: &Search) -> Vec<ItemId> {
    let Index { names, states, .. } = index;
    let text = search.text.to_lowercase();
    let extension = search.extension.trim_start_matches('.').to_lowercase();
    let suffix = (!extension.is_empty()).then(|| format!(".{extension}"));
    let files_only = text.is_empty() || suffix.is_some();
    let mut below = Below::new(names.items.len(), folder);
    let mut matches = Vec::new();
    for (index, found) in states.iter().enumerate() {
        let Some(found) = found else { continue };
        let id = index as ItemId;
        let wanted = match found.kind {
            Kind::Removed => false,
            Kind::Folder => !files_only,
            _ => true,
        };
        if wanted
            && found.size_bytes >= search.min_size_bytes
            && contains(names.get(id), &text)
            && suffix
                .as_deref()
                .is_none_or(|suffix| ends_with(names.get(id), suffix))
            && below.check(names, id)
        {
            matches.push(id);
        }
    }
    matches
}

/// Whether `name` contains `text`, which is in lower case.
fn contains(name: &str, text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    if name.is_ascii() {
        let text = text.as_bytes();
        return name
            .as_bytes()
            .windows(text.len())
            .any(|window| window.eq_ignore_ascii_case(text));
    }
    name.to_lowercase().contains(text)
}

fn ends_with(name: &str, suffix: &str) -> bool {
    if name.is_ascii() {
        let start = name.len().checked_sub(suffix.len());
        return start
            .is_some_and(|start| name.as_bytes()[start..].eq_ignore_ascii_case(suffix.as_bytes()));
    }
    name.to_lowercase().ends_with(suffix)
}

/// Which items are somewhere inside one folder, remembering the answers.
struct Below {
    folder: ItemId,
    known: Vec<Option<bool>>,
}

impl Below {
    fn new(items: usize, folder: ItemId) -> Self {
        Self {
            folder,
            known: vec![None; items],
        }
    }

    fn check(&mut self, names: &Names, id: ItemId) -> bool {
        let mut visited = Vec::new();
        let mut next = names.parent(id);
        let answer = loop {
            if next == self.folder {
                break true;
            }
            if next == NO_PARENT {
                break false;
            }
            if let Some(answer) = self.known[next as usize] {
                break answer;
            }
            visited.push(next);
            next = names.parent(next);
        };
        for id in visited {
            self.known[id as usize] = Some(answer);
        }
        answer
    }
}

fn full_path(names: &Names, id: ItemId, root_path: &str) -> String {
    let mut parts = Vec::new();
    let mut id = id;
    while names.parent(id) != NO_PARENT {
        parts.push(names.get(id));
        id = names.parent(id);
    }
    parts.reverse();
    format!("{}/{}", root_path.trim_end_matches('/'), parts.join("/"))
}
