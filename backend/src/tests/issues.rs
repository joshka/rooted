//! What a scan could not read, from real folders without permissions to the API's answers.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tempfile::{TempDir, tempdir};

use super::disk::{LISTED, disk, scan_tree};
use crate::config::parse_scan_rules;
use crate::db::Repository;
use crate::db::issues::{MOST_LISTED, NewIssues};
use crate::domain::{IssueCause, IssuesResponse, ScanStatus, TreeNode};
use crate::scanner::run;

/// `a/b/locked`, `a/listed-only/inner` and `open`, each with a file inside.
///
/// `locked` cannot be read, and `listed-only` can be read but not entered.
struct Fixture {
    repository: Arc<Repository>,
    root: PathBuf,
    temp: TempDir,
}

impl Fixture {
    /// Returns `None` for root, which no permission stops.
    fn new() -> Option<Self> {
        let temp = tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("scan");
        for folder in ["a/b/locked", "a/listed-only/inner", "open"] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join("file"), vec![1; 100_000]).unwrap();
        }
        for index in 0..20 {
            fs::write(root.join(format!("a/listed-only/{index}")), b"data").unwrap();
        }
        let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
        let fixture = Self {
            repository: Arc::new(repository),
            root,
            temp,
        };
        fixture.allow("a/b/locked", 0o000);
        fixture.allow("a/listed-only", 0o400);
        fs::read_dir(fixture.root.join("a/b/locked"))
            .is_err()
            .then_some(fixture)
    }

    fn allow(&self, folder: &str, mode: u32) {
        let permissions = fs::Permissions::from_mode(mode);
        fs::set_permissions(self.root.join(folder), permissions).unwrap();
    }

    fn scan(&self, folder: Option<&str>) -> anyhow::Result<i64> {
        let folder = folder.map(|folder| self.root.join(folder));
        let scan = self.repository.start_partial_scan(
            self.root.to_str().unwrap(),
            folder.as_deref().and_then(Path::to_str),
            None,
        )?;
        let rules = parse_scan_rules(None, None).unwrap();
        let repository = Arc::clone(&self.repository);
        let root = self.root.clone();
        run(repository, scan.id, root, folder, rules, Default::default())?;
        Ok(scan.id)
    }

    fn path(&self, below: &str) -> String {
        match below {
            "" => self.root.display().to_string(),
            _ => self.root.join(below).display().to_string(),
        }
    }

    fn node(&self, path: &str, scan_id: Option<i64>) -> TreeNode {
        let (root, path) = (self.path(""), self.path(path));
        let tree = self.repository.tree(&root, &path, scan_id, None, 0);
        tree.unwrap().unwrap().node
    }

    fn issues(&self, path: &str, scan_id: Option<i64>) -> IssuesResponse {
        let (root, path) = (self.path(""), self.path(path));
        let issues = self.repository.issues(&root, &path, scan_id, None, 0);
        issues.unwrap().unwrap()
    }

    /// Unreadable paths below the root.
    fn paths(&self, path: &str, scan_id: Option<i64>) -> Vec<String> {
        let issues = self.issues(path, scan_id).issues.into_iter();
        issues
            .map(|issue| {
                assert_eq!(issue.cause, IssueCause::PermissionDenied);
                let path = Path::new(&issue.path).strip_prefix(&self.root).unwrap();
                path.display().to_string()
            })
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Otherwise the temporary folder cannot be deleted.
        for folder in ["", "a", "a/listed-only", "a/b/locked"] {
            if self.temp.path().join("scan").join(folder).exists() {
                self.allow(folder, 0o700);
            }
        }
    }
}

#[test]
fn every_total_above_an_unreadable_folder_is_marked() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let first = fixture.scan(None).unwrap();
    let marked = |path| fixture.node(path, None).unreadable_count;
    assert_eq!(marked(""), 2);
    assert_eq!(marked("a"), 2);
    assert_eq!(marked("a/b"), 1);
    assert_eq!(marked("a/b/locked"), 1);
    // Its 21 entries are not reported one by one.
    assert_eq!(marked("a/listed-only"), 1);
    assert_eq!(marked("open"), 0);

    let paths = fixture.paths("", None);
    assert_eq!(paths, ["a/b/locked", "a/listed-only"]);
    assert_eq!(fixture.paths("a/b", None), ["a/b/locked"]);
    assert!(fixture.paths("open", None).is_empty());
    let causes = fixture.issues("", None).causes;
    assert_eq!(causes.len(), 1);
    assert_eq!(causes[0].count, 2);

    // A rescan corrects the present, and the first scan still says what it did.
    fixture.allow("a/b/locked", 0o700);
    fixture.scan(Some("a/b")).unwrap();
    assert_eq!(marked(""), 1);
    assert_eq!(marked("a/b"), 0);
    assert_eq!(fixture.paths("", None), ["a/listed-only"]);
    assert_eq!(fixture.issues("", None).causes[0].count, 1);
    assert_eq!(fixture.node("", Some(first)).unreadable_count, 2);
    assert_eq!(fixture.paths("", Some(first)).len(), 2);

    let second = fixture.scan(None).unwrap();
    assert_eq!(fixture.paths("", Some(second)), ["a/listed-only"]);
    let points = fixture.repository.history(
        &fixture.path(""),
        &fixture.path("a"),
        chrono::DateTime::UNIX_EPOCH,
    );
    let points = points.unwrap().unwrap().points.into_iter();
    let counts: Vec<_> = points.map(|point| point.unreadable_count).collect();
    assert_eq!(counts, [2, 1]);
}

#[test]
fn a_root_that_cannot_be_read_fails_the_scan() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let first = fixture.scan(None).unwrap();
    let size = fixture.node("", None).size_bytes;
    // Without the right to enter it, its entries have names but nothing else.
    for mode in [0o000, 0o400] {
        fixture.allow("", mode);
        let error = fixture.scan(None).unwrap_err();
        fixture.allow("", 0o700);
        let error = format!("{error:#}");
        assert!(error.contains(&fixture.path("")), "{error}");
        assert!(error.contains("ermission denied"), "{error}");
        let failed = &fixture.repository.list_scans(None).unwrap()[0];
        assert_eq!(failed.status, ScanStatus::Failed);
        assert!(failed.error_message.is_some());
    }
    let now = fixture.node("", None);
    assert_eq!(now.size_bytes, size);
    let shown = fixture.issues("", None).scan.unwrap();
    assert_eq!(shown.id, first);
}

#[test]
fn many_issues_are_counted_but_not_all_stored() {
    const UNREADABLE: usize = 100_000;
    let temp = tempdir().unwrap();
    let path = temp.path().join("rooted.db");
    let repository = Repository::open(&path).unwrap();
    let id = repository.start_scan("/scan", None).unwrap().id;
    let mut issues = NewIssues::default();
    for index in 0..UNREADABLE {
        let add = |issues: &mut NewIssues, cause| {
            issues.add(|| format!("/scan/a/{index}"), cause, "message".into());
        };
        add(&mut issues, IssueCause::Disappeared);
        add(&mut issues, IssueCause::PermissionDenied);
        if index % 10_000 == 0 {
            repository.save_issues(id, &mut issues).unwrap();
        }
    }
    repository.save_issues(id, &mut issues).unwrap();
    let mut tree = scan_tree(&disk(&[("a/x", LISTED)]));
    for _ in 0..UNREADABLE {
        tree.add_unreadable(1).unwrap();
    }
    repository.running_scan(id).unwrap().write().unwrap().tree = tree;
    // While it runs, the root is already marked.
    let page = |cause, from| {
        let page = repository.issues("/scan", "/scan", None, cause, from);
        page.unwrap().unwrap()
    };
    assert_eq!(page(None, 0).unreadable_count, UNREADABLE as u64);
    repository.complete_scan(id, &Default::default()).unwrap();

    let all = page(None, 0);
    assert_eq!(all.unreadable_count, UNREADABLE as u64);
    assert_eq!(all.listed_count, MOST_LISTED);
    let counts: Vec<_> = all.causes.iter().map(|cause| cause.count).collect();
    assert_eq!(counts, [UNREADABLE as u64; 2]);

    let denied = Some(IssueCause::PermissionDenied);
    let last = page(denied, 850);
    assert_eq!(last.listed_count, 900);
    assert_eq!(last.issues.len(), 50);
    assert_eq!(page(denied, 0).issues.len(), 100);
    // Things that disappeared are normal, so the other endpoints leave them out.
    let recent = repository.progress("/scan", None).unwrap().issues;
    assert_eq!(recent.len(), 20);
    let is_denied = |cause| cause == IssueCause::PermissionDenied;
    assert!(recent.iter().all(|issue| is_denied(issue.cause)));

    drop(repository);
    let size = fs::metadata(&path).unwrap().len();
    assert!(size < 512 * 1024, "{size}");
}
