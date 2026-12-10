use tempfile::tempdir;

use crate::db::Repository;
use crate::domain::{Entry, EntryType, Freshness, ScanProgress};

#[test]
fn merged_children_prefers_current_entries_and_marks_stale_fallbacks() {
    let temp = tempdir().unwrap();
    let repo = Repository::open(&temp.path().join("rooted.db")).unwrap();

    let first = repo.start_scan("/scan", Some("first".into())).unwrap();
    repo.save_entries(&[Entry {
        scan_id: first.id,
        path: "/scan".into(),
        parent_path: Some("/".into()),
        name: "scan".into(),
        entry_type: EntryType::Root,
        size_bytes: 30,
        apparent_size_bytes: 30,
        file_count: 2,
        child_count: 2,
        modified_at: None,
    }])
    .unwrap();
    repo.save_entries(&[Entry {
        scan_id: first.id,
        path: "/scan/a".into(),
        parent_path: Some("/scan".into()),
        name: "a".into(),
        entry_type: EntryType::Directory,
        size_bytes: 10,
        apparent_size_bytes: 10,
        file_count: 1,
        child_count: 1,
        modified_at: None,
    }])
    .unwrap();
    repo.save_entries(&[Entry {
        scan_id: first.id,
        path: "/scan/b".into(),
        parent_path: Some("/scan".into()),
        name: "b".into(),
        entry_type: EntryType::Directory,
        size_bytes: 20,
        apparent_size_bytes: 20,
        file_count: 1,
        child_count: 1,
        modified_at: None,
    }])
    .unwrap();
    repo.complete_scan(first.id).unwrap();

    let second = repo.start_scan("/scan", Some("second".into())).unwrap();
    repo.save_entries(&[Entry {
        scan_id: second.id,
        path: "/scan/a".into(),
        parent_path: Some("/scan".into()),
        name: "a".into(),
        entry_type: EntryType::Directory,
        size_bytes: 15,
        apparent_size_bytes: 15,
        file_count: 1,
        child_count: 1,
        modified_at: None,
    }])
    .unwrap();
    repo.update_progress(&ScanProgress {
        scan_id: second.id,
        current_path: Some("/scan/a/file.txt".into()),
        files_processed: 1,
        dirs_processed: 1,
        bytes_observed: 15,
        updated_at: chrono::Utc::now(),
    })
    .unwrap();

    let overview = repo.overview("/scan", None).unwrap();
    assert_eq!(overview.summary.size_bytes, 35);
    assert_eq!(overview.children.len(), 2);
    assert_eq!(overview.children[0].path, "/scan/b");
    assert_eq!(overview.children[0].freshness, Freshness::Stale);
    assert_eq!(overview.children[1].path, "/scan/a");
    assert_eq!(overview.children[1].freshness, Freshness::Fresh);
}
