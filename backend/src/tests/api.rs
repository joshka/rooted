use std::fs;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use tempfile::tempdir;
use tower::ServiceExt;

use crate::app::{AppState, build_router};
use crate::auth::{Auth, AuthSettings};
use crate::config::{Config, Root, parse_scan_rules};
use crate::db::{Repository, StorageRules};
use crate::scanner::run_scan;
use crate::scheduler::Schedule;

#[tokio::test]
async fn overview_endpoint_returns_json() {
    let temp = tempdir().unwrap();
    let scan_root = temp.path().join("scan");
    fs::create_dir_all(&scan_root).unwrap();
    fs::write(scan_root.join("a.txt"), b"123").unwrap();

    let repository = Arc::new(Repository::open(&temp.path().join("rooted.db")).unwrap());
    let config = Config {
        database_path: temp.path().join("rooted.db"),
        roots: vec![Root {
            id: "scan".into(),
            name: "Scan".into(),
            path: scan_root.canonicalize().unwrap(),
            rules: parse_scan_rules(None, None).unwrap(),
            schedule: Schedule::Off,
            scheduled_speed: Default::default(),
            manual_speed: Default::default(),
        }],
        bind_addr: "127.0.0.1:0".into(),
        static_dir: None,
        time_zone: chrono_tz::Tz::UTC,
        storage_rules: StorageRules::default(),
    };
    let state = Arc::new(AppState::new(config, Arc::clone(&repository)));
    let scan = repository
        .start_scan(scan_root.to_string_lossy().as_ref(), None)
        .unwrap();
    let rules = parse_scan_rules(None, None).unwrap();
    run_scan(
        Arc::clone(&repository),
        scan.id,
        scan_root.clone(),
        rules,
        Default::default(),
    )
    .unwrap();

    let auth = Auth::new(AuthSettings::default(), &temp.path().join("session.key")).unwrap();
    let app = build_router(state, Arc::new(auth)).unwrap();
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
