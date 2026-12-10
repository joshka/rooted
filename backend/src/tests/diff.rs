use tempfile::tempdir;

use crate::db::Repository;
use crate::domain::{Entry, EntryType};

#[test]
fn diff_reports_size_and_file_count_changes() {
    let temp = tempdir().unwrap();
    let repo = Repository::open(&temp.path().join("rooted.db")).unwrap();

    let first = repo.start_scan("/scan", None).unwrap();
    repo.save_entries(&[Entry {
        scan_id: first.id,
        path: "/scan".into(),
        parent_path: Some("/".into()),
        name: "scan".into(),
        entry_type: EntryType::Root,
        size_bytes: 12,
        apparent_size_bytes: 12,
        file_count: 1,
        child_count: 1,
        modified_at: None,
    }])
    .unwrap();
    repo.save_entries(&[Entry {
        scan_id: first.id,
        path: "/scan/file-a".into(),
        parent_path: Some("/scan".into()),
        name: "file-a".into(),
        entry_type: EntryType::File,
        size_bytes: 12,
        apparent_size_bytes: 12,
        file_count: 1,
        child_count: 0,
        modified_at: None,
    }])
    .unwrap();
    repo.complete_scan(first.id).unwrap();

    let second = repo.start_scan("/scan", None).unwrap();
    repo.save_entries(&[Entry {
        scan_id: second.id,
        path: "/scan".into(),
        parent_path: Some("/".into()),
        name: "scan".into(),
        entry_type: EntryType::Root,
        size_bytes: 20,
        apparent_size_bytes: 20,
        file_count: 2,
        child_count: 2,
        modified_at: None,
    }])
    .unwrap();
    repo.save_entries(&[Entry {
        scan_id: second.id,
        path: "/scan/file-a".into(),
        parent_path: Some("/scan".into()),
        name: "file-a".into(),
        entry_type: EntryType::File,
        size_bytes: 8,
        apparent_size_bytes: 8,
        file_count: 1,
        child_count: 0,
        modified_at: None,
    }])
    .unwrap();
    repo.save_entries(&[Entry {
        scan_id: second.id,
        path: "/scan/file-b".into(),
        parent_path: Some("/scan".into()),
        name: "file-b".into(),
        entry_type: EntryType::File,
        size_bytes: 12,
        apparent_size_bytes: 12,
        file_count: 1,
        child_count: 0,
        modified_at: None,
    }])
    .unwrap();
    repo.complete_scan(second.id).unwrap();

    let diff = repo.diff_between(first.id, second.id, "/scan").unwrap();
    assert_eq!(diff.summary.size_delta_bytes, 8);
    assert_eq!(diff.summary.file_count_delta, 1);
    assert_eq!(diff.children.len(), 2);
}
