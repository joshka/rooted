use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tempfile::{TempDir, tempdir};

use crate::config::parse_scan_rules;
use crate::db::search::Search;
use crate::db::{Repository, StorageRules};
use crate::domain::{Scan, TreeResponse};
use crate::scanner::{partial, run, run_scan};

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    repository: Arc<Repository>,
}

impl Fixture {
    /// `a/b/big` and `c/other`, after a first full scan. Every file is stored.
    fn new() -> Self {
        let temp = tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let root = dir.join("scan");
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::create_dir_all(root.join("c")).unwrap();
        fs::write(root.join("a/b/big"), vec![1; 100_000]).unwrap();
        fs::write(root.join("c/other"), vec![1; 50_000]).unwrap();
        let rules = StorageRules {
            small_file_bytes: 0,
            ..StorageRules::default()
        };
        let repository = Arc::new(Repository::open_with(&dir.join("rooted.db"), rules).unwrap());
        let fixture = Self {
            _temp: temp,
            root,
            repository,
        };
        fixture.full_scan();
        fixture
    }

    fn name(&self) -> &str {
        self.root.to_str().unwrap()
    }

    fn full_scan(&self) -> Scan {
        let scan = self.repository.start_scan(self.name(), None).unwrap();
        let rules = parse_scan_rules(None, None).unwrap();
        let root = self.root.clone();
        run_scan(
            Arc::clone(&self.repository),
            scan.id,
            root,
            rules,
            Default::default(),
        )
        .unwrap();
        scan
    }

    fn rescan(&self, folder: &str) -> anyhow::Result<()> {
        let folder = self.root.join(folder);
        let scan = self
            .repository
            .start_partial_scan(self.name(), folder.to_str(), None)?;
        let rules = parse_scan_rules(None, None).unwrap();
        let root = self.root.clone();
        run(
            Arc::clone(&self.repository),
            scan.id,
            root,
            Some(folder),
            rules,
            Default::default(),
        )
    }

    fn tree(&self, path: &str, scan_id: Option<i64>) -> TreeResponse {
        let path = match path {
            "" => self.root.clone(),
            path => self.root.join(path),
        };
        let tree = self
            .repository
            .tree(self.name(), path.to_str().unwrap(), scan_id, None, 0);
        tree.unwrap().unwrap()
    }
}

#[test]
fn a_rescan_updates_the_folder_and_its_parents_but_not_history() {
    let fixture = Fixture::new();
    let before = fixture.repository.list_scans(None).unwrap();
    let first = before[0].id;
    let old_size = fixture.tree("", None).node.size_bytes;

    fs::write(fixture.root.join("a/b/new"), vec![1; 200_000]).unwrap();
    // Not read, so it must not show up.
    fs::write(fixture.root.join("c/unseen"), vec![1; 200_000]).unwrap();
    fixture.rescan("a/b").unwrap();

    let now = fixture.tree("", None);
    assert_eq!(now.node.file_count, 3);
    let parts: u64 = now.node.children.iter().map(|child| child.size_bytes).sum();
    assert_eq!(now.node.size_bytes, parts);
    assert!(now.node.size_bytes >= old_size + 200_000);
    assert_eq!(fixture.tree("a", None).node.file_count, 2);
    assert_eq!(now.scan.unwrap().id, first);
    assert_eq!(now.rescans.len(), 1);

    let past = fixture.tree("", Some(first));
    assert_eq!((past.node.size_bytes, past.node.file_count), (old_size, 2));
    assert_eq!(fixture.repository.list_scans(None).unwrap().len(), 1);

    // The next full scan takes its place.
    let second = fixture.full_scan();
    let now = fixture.tree("", None);
    assert_eq!(now.node.file_count, 4);
    assert!(now.rescans.is_empty());
    assert_eq!(fixture.tree("", Some(first)).node.size_bytes, old_size);
    assert_eq!(
        fixture.tree("", Some(second.id)).node.size_bytes,
        now.node.size_bytes
    );
}

#[test]
fn a_deleted_folder_is_shown_as_removed() {
    let fixture = Fixture::new();
    fs::remove_dir_all(fixture.root.join("a")).unwrap();
    // Its parent is gone too, so that is what is recorded.
    fixture.rescan("a/b").unwrap();

    let now = fixture.tree("", None);
    assert_eq!(now.node.file_count, 1);
    assert_eq!(now.node.child_count, 1);
    assert_eq!(
        now.rescans[0].path,
        fixture.root.join("a").to_str().unwrap()
    );
}

#[test]
fn a_new_folder_is_read_through_the_nearest_known_one() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.root.join("a/fresh/deeper")).unwrap();
    fs::write(fixture.root.join("a/fresh/deeper/file"), b"data").unwrap();
    fixture.rescan("a/fresh/deeper").unwrap();
    assert_eq!(fixture.tree("a/fresh", None).node.file_count, 1);
}

#[test]
fn search_finds_what_a_rescan_found() {
    let fixture = Fixture::new();
    fs::write(fixture.root.join("a/b/fresh-file"), vec![1; 2 << 20]).unwrap();
    let total = || {
        let search = Search {
            text: "fresh-file".into(),
            ..Search::default()
        };
        let name = fixture.name();
        let found = fixture.repository.search(name, name, None, &search);
        found.unwrap().unwrap().total
    };
    assert_eq!(total(), 0);
    fixture.rescan("a/b").unwrap();
    assert_eq!(total(), 1);
}

#[test]
fn a_rescan_cannot_leave_the_root() {
    let fixture = Fixture::new();
    symlink("/", fixture.root.join("out")).unwrap();
    let check = |path: &Path| partial::check_path(&fixture.root, path);
    assert!(check(&fixture.root.join("a/b")).is_ok());
    assert!(check(&fixture.root.join("a/../..")).is_err());
    assert!(check(&fixture.root.join("out/etc")).is_err());
    assert!(check(Path::new("/etc")).is_err());
    assert!(fixture.rescan("out/etc").is_err());
}

#[test]
fn a_move_found_by_a_rescan_shows_in_the_next_comparison() {
    let fixture = Fixture::new();
    let first = fixture.repository.list_scans(None).unwrap()[0].id;
    fs::rename(fixture.root.join("a/b/big"), fixture.root.join("a/b/moved")).unwrap();
    fixture.rescan("a/b").unwrap();
    let second = fixture.full_scan().id;

    let changes = fixture
        .repository
        .changes(fixture.name(), fixture.name(), Some(second), Some(first))
        .unwrap()
        .unwrap();
    assert!(!changes.changes.is_empty());
}

#[test]
fn a_rescan_keeps_suggestions_up_to_date() {
    let fixture = Fixture::new();
    let trash = fixture.root.join("a/.Trash");
    fs::create_dir(&trash).unwrap();
    fs::write(trash.join("old"), vec![1; 2 << 20]).unwrap();
    fs::create_dir(fixture.root.join("c/__pycache__")).unwrap();
    fs::write(fixture.root.join("c/__pycache__/m.pyc"), vec![1; 2 << 20]).unwrap();
    fixture.full_scan();
    let sizes = |fixture: &Fixture| {
        let response = fixture.repository.suggestions(fixture.name()).unwrap();
        (
            response.usually_safe_bytes >> 20,
            response.check_first_bytes >> 20,
        )
    };
    assert_eq!(sizes(&fixture), (2, 2));

    // Inside a suggestion, which grows, beside one that is left as it was.
    fs::write(trash.join("more"), vec![1; 1 << 20]).unwrap();
    fixture.rescan("a/.Trash").unwrap();
    assert_eq!(sizes(&fixture), (2, 3));

    // Above a suggestion that has gone.
    fs::remove_dir_all(trash).unwrap();
    fixture.rescan("a").unwrap();
    assert_eq!(sizes(&fixture), (2, 0));
}
