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
async fn endpoints_return_json() {
    let temp = tempdir().unwrap();
    let scan_root = temp.path().canonicalize().unwrap().join("scan");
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
        time_zone: jiff::tz::TimeZone::UTC,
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
    let root = urlencoding::encode(scan_root.to_str().unwrap()).into_owned();
    let get = async |path_and_query: &str| {
        let separator = if path_and_query.contains('?') {
            "&"
        } else {
            "?"
        };
        let uri = format!("{path_and_query}{separator}root_path={root}");
        let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = serde_json::from_slice::<serde_json::Value>(&bytes);
        (status, body.unwrap_or_default())
    };

    let (status, body) = get("/api/overview").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["summary"].is_object() && body["children"].is_array());

    let (status, body) = get("/api/tree").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["scan"]["id"], scan.id);
    assert_eq!(body["node"]["other"]["count"], 1);
    assert_eq!(
        get("/api/tree?path=/nowhere").await.0,
        StatusCode::NOT_FOUND
    );

    let compare = format!("/api/changes?compare_scan_id={}", scan.id);
    let (status, body) = get(&compare).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["changes"], serde_json::json!([]));
    assert_eq!(get("/api/changes").await.0, StatusCode::NOT_FOUND);

    for query in ["/api/history", "/api/history?range=1y"] {
        let (status, body) = get(query).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["points"][0]["scan_id"], scan.id);
    }
    let (status, _) = get("/api/history?range=2d").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
