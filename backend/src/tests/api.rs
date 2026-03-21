use std::fs;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use tempfile::tempdir;
use tower::ServiceExt;

use crate::app::{AppState, build_router};
use crate::config::Config;
use crate::db::Repository;
use crate::scanner::run_scan;

#[tokio::test]
async fn overview_endpoint_returns_json() {
    let temp = tempdir().unwrap();
    let scan_root = temp.path().join("scan");
    fs::create_dir_all(&scan_root).unwrap();
    fs::write(scan_root.join("a.txt"), b"123").unwrap();

    let repository = Arc::new(Repository::open(&temp.path().join("rooted.db")).unwrap());
    let config = Config {
        database_path: temp.path().join("rooted.db"),
        scan_roots: vec![scan_root.canonicalize().unwrap()],
        bind_addr: "127.0.0.1:0".into(),
        static_dir: None,
        scan_interval_seconds: None,
    };
    let state = Arc::new(AppState::new(config, Arc::clone(&repository)));
    let scan = repository
        .start_scan(scan_root.to_string_lossy().as_ref(), None)
        .unwrap();
    run_scan(Arc::clone(&repository), scan.id, scan_root.clone()).unwrap();

    let app = build_router(state).unwrap();
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/overview?root_path={}",
                    urlencoding::encode(scan_root.to_string_lossy().as_ref())
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(body.contains("\"summary\""));
    assert!(body.contains("\"children\""));
}
