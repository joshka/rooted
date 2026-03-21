use std::fs;
use std::sync::Arc;

use tempfile::tempdir;

use crate::db::Repository;
use crate::scanner::run_scan;

#[test]
fn scanner_persists_files_and_directories() {
    let temp = tempdir().unwrap();
    let scan_root = temp.path().join("scan");
    fs::create_dir_all(scan_root.join("nested")).unwrap();
    fs::write(scan_root.join("top.txt"), b"1234").unwrap();
    fs::write(scan_root.join("nested").join("child.txt"), b"123456").unwrap();

    let repo = Arc::new(Repository::open(&temp.path().join("rooted.db")).unwrap());
    let scan = repo
        .start_scan(scan_root.to_string_lossy().as_ref(), Some("manual".into()))
        .unwrap();
    run_scan(Arc::clone(&repo), scan.id, scan_root.clone()).unwrap();

    let overview = repo
        .overview(scan_root.to_string_lossy().as_ref(), Some(scan.id))
        .unwrap();
    assert_eq!(overview.summary.size_bytes, 10);
    assert_eq!(overview.summary.file_count, 2);
    assert_eq!(overview.children.len(), 2);
}
