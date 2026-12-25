use tempfile::tempdir;

use crate::db::Repository;
use crate::domain::ScanProgress;

#[test]
fn progress_endpoint_context_returns_live_counters() {
    let temp = tempdir().unwrap();
    let repo = Repository::open(&temp.path().join("rooted.db")).unwrap();
    let scan = repo.start_scan("/scan", None).unwrap();

    let running = repo.running_scan(scan.id).unwrap();
    *running.progress().unwrap() = ScanProgress {
        scan_id: scan.id,
        current_path: Some("/scan/a".into()),
        files_processed: 2,
        dirs_processed: 1,
        bytes_observed: 99,
        updated_at: jiff::Timestamp::now(),
    };

    let progress = repo.progress("/scan", Some(scan.id)).unwrap();
    let scan_progress = progress.effective_scan.progress.unwrap();
    assert_eq!(scan_progress.current_path.as_deref(), Some("/scan/a"));
    assert_eq!(scan_progress.files_processed, 2);
    assert_eq!(scan_progress.bytes_observed, 99);
}
