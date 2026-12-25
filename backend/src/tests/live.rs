use std::fs;
use std::sync::Arc;
use std::time::Duration;

use axum::body::to_bytes;
use axum::response::IntoResponse;
use serde_json::Value;
use tempfile::tempdir;
use tokio::time::timeout;

use crate::db::Repository;
use crate::live::{Status, StatusReader, events};
use crate::scanner::cancel::CancelFlag;
use crate::scanner::queue::ScanQueue;
use crate::scanner::run_scan;

/// Start a scan that has found some files so far.
fn start(repository: &Repository, root_path: &str, files: u64) -> i64 {
    let id = repository.start_scan(root_path, None).unwrap().id;
    let running = repository.running_scan(id).unwrap();
    running.progress().unwrap().files_processed = files;
    id
}

#[tokio::test]
async fn status_follows_a_scan_from_start_to_failure() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("scan");
    fs::create_dir_all(&root).unwrap();
    for name in ["a", "b", "c", "d"] {
        fs::write(root.join(name), name).unwrap();
    }
    let root_path = root.to_string_lossy().to_string();
    let repository = Arc::new(Repository::open(&temp.path().join("rooted.db")).unwrap());
    let queue = Arc::new(ScanQueue::new(Arc::clone(&repository)));
    let mut reader = StatusReader::new(Arc::clone(&repository), queue, root_path.clone());

    let first = start(&repository, &root_path, 1);
    let status: Status = reader.read().unwrap();
    assert_eq!(status.running_scan.unwrap().id, first);
    assert_eq!(status.estimated_percent, None);

    let rules = crate::config::parse_scan_rules(None, None).unwrap();
    let cancel = CancelFlag::default();
    run_scan(Arc::clone(&repository), first, root, rules, cancel).unwrap();
    let second = start(&repository, &root_path, 1);
    let status = reader.read().unwrap();
    assert_eq!(status.completed_scan.unwrap().id, first);
    assert_eq!(status.estimated_percent, Some(25));

    repository.fail_scan(second, "disk went away").unwrap();
    let status = reader.read().unwrap();
    assert!(status.running_scan.is_none());
    assert_eq!(status.completed_scan.unwrap().id, first);
    assert_eq!(status.failed_scan.unwrap().id, second);
}

#[tokio::test]
async fn events_send_the_status_and_end_when_the_server_stops() {
    let temp = tempdir().unwrap();
    let repository = Arc::new(Repository::open(&temp.path().join("rooted.db")).unwrap());
    let queue = Arc::new(ScanQueue::new(Arc::clone(&repository)));
    let reader = StatusReader::new(repository, Arc::clone(&queue), "/scan".into());
    let response = events(reader).into_response();
    assert_eq!(response.headers()["content-type"], "text/event-stream");

    let stop = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        queue.stop_all();
    };
    let read = timeout(
        Duration::from_secs(5),
        to_bytes(response.into_body(), 10_000),
    );
    let (body, ()) = tokio::join!(read, stop);
    let body = String::from_utf8(body.unwrap().unwrap().to_vec()).unwrap();
    let status: Value = serde_json::from_str(body.trim().strip_prefix("data: ").unwrap()).unwrap();
    assert_eq!(status["root_path"], "/scan");
}
