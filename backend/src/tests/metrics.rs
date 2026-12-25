use std::fs;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use jiff::Timestamp;
use tempfile::tempdir;
use tower::ServiceExt;

use crate::app::AppState;
use crate::config::Config;
use crate::db::Repository;
use crate::metrics::{self, MetricsSettings};
use crate::scanner::run_scan;

#[tokio::test]
async fn metrics_report_the_disk_and_the_last_scan() {
    let temp = tempdir().unwrap();
    let scan_root = temp.path().join("scan");
    fs::create_dir_all(&scan_root).unwrap();
    fs::write(scan_root.join("a.txt"), b"123").unwrap();
    let scan_root = scan_root.canonicalize().unwrap();
    let database = temp.path().join("rooted.db");

    let config = Config::from_vars(|name| match name {
        "ROOTED_DATABASE_PATH" => Some(database.display().to_string()),
        "ROOTED_SCAN_ROOTS" => Some(scan_root.display().to_string()),
        "ROOTED_SCHEDULE" => Some("off".into()),
        _ => None,
    })
    .unwrap();
    let repository = Arc::new(Repository::open(&database).unwrap());
    let rules = config.roots[0].rules.clone();
    let state = Arc::new(AppState::new(config, Arc::clone(&repository)));

    let body = fetch(&state).await;
    assert_eq!(body, "", "nothing is known before the first scan or sample");

    crate::capacity::sample(&repository, &state.config.roots, Timestamp::now());
    let scan = repository
        .start_scan(&scan_root.to_string_lossy(), None)
        .unwrap();
    run_scan(
        Arc::clone(&repository),
        scan.id,
        scan_root.clone(),
        rules,
        Default::default(),
    )
    .unwrap();

    let body = fetch(&state).await;
    let root = format!("{{root=\"{}\"}}", scan_root.display());
    assert!(
        body.contains(&format!("rooted_scanned_files{root} 1\n")),
        "{body}"
    );
    assert!(
        body.contains(&format!("rooted_last_scan_success{root} 1\n")),
        "{body}"
    );
    assert!(
        body.contains("# TYPE rooted_disk_size_bytes gauge\n"),
        "{body}"
    );
}

async fn fetch(state: &Arc<AppState>) -> String {
    let settings = MetricsSettings::load(
        |name| (name == "ROOTED_METRICS").then(|| "true".into()),
        false,
    )
    .unwrap()
    .unwrap();
    let response = metrics::routes(Arc::clone(state), settings)
        .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}
