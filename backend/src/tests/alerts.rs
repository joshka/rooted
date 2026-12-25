use std::fs;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::routing::post;
use jiff::{SignedDuration, Timestamp};
use tempfile::{TempDir, tempdir};
use tokio::net::TcpListener;

use crate::alerts::Alerts;
use crate::app::AppState;
use crate::capacity::Capacity;
use crate::config::Config;
use crate::db::Repository;
use crate::scanner::run_scan;

/// A server with one root and a webhook that keeps what it is sent.
struct Fixture {
    state: Arc<AppState>,
    received: Arc<Mutex<Vec<serde_json::Value>>>,
    webhook: String,
    root: String,
    temp: TempDir,
    samples: AtomicI64,
}

impl Fixture {
    async fn new() -> Self {
        let received = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&received);
        let router = Router::new().route(
            "/secret-token",
            post(move |body: Bytes| async move {
                let message = serde_json::from_slice(&body).unwrap();
                kept.lock().unwrap().push(message);
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let webhook = format!("http://{}/secret-token", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });

        let temp = tempdir().unwrap();
        fs::create_dir_all(temp.path().join("scan/films")).unwrap();
        let root = temp.path().join("scan").canonicalize().unwrap();
        let database = temp.path().join("rooted.db");
        let config = Config::from_vars(|name| match name {
            "ROOTED_DATABASE_PATH" => Some(database.display().to_string()),
            "ROOTED_SCAN_ROOTS" => Some(root.display().to_string()),
            "ROOTED_SCHEDULE" => Some("off".into()),
            _ => None,
        })
        .unwrap();
        let repository = Arc::new(Repository::open(&database).unwrap());
        Self {
            state: Arc::new(AppState::new(config, repository)),
            received,
            webhook,
            root: root.display().to_string(),
            temp,
            samples: AtomicI64::new(0),
        }
    }

    /// Alerts as they would be after a restart.
    fn alerts(&self) -> Arc<Alerts> {
        let lookup = |name: &str| match name {
            "ROOTED_WEBHOOK_URL" => Some(self.webhook.clone()),
            "ROOTED_ALERT_GROWTH_BYTES" => Some("1000000".into()),
            _ => None,
        };
        let public_url = "https://rooted.example.com".parse().unwrap();
        Arc::new(Alerts::load(lookup, Some(public_url)).unwrap().unwrap())
    }

    /// Check for alerts, and return the events that arrived.
    async fn check(&self) -> Vec<String> {
        self.alerts().check(&self.state).await.unwrap();
        let received = std::mem::take(&mut *self.received.lock().unwrap());
        received
            .iter()
            .map(|message| {
                assert_eq!(message["version"], 1);
                message["event"].as_str().unwrap().to_string()
            })
            .collect()
    }

    fn disk_is(&self, percent: u64) {
        let capacity = Capacity {
            total_bytes: 100,
            used_bytes: percent,
            available_bytes: 100 - percent,
        };
        // Newer than any sample before it.
        let now = Timestamp::now()
            + SignedDuration::from_secs(self.samples.fetch_add(1, Ordering::Relaxed));
        let repository = &self.state.repository;
        repository
            .add_disk_sample(&self.root, now, capacity)
            .unwrap();
    }

    fn scan(&self) {
        let repository = &self.state.repository;
        let scan = repository.start_scan(&self.root, None).unwrap();
        let rules = self.state.config.roots[0].rules.clone();
        let root = self.root.clone().into();
        run_scan(
            Arc::clone(repository),
            scan.id,
            root,
            rules,
            Default::default(),
        )
        .unwrap();
    }
}

#[tokio::test]
async fn a_full_disk_is_reported_once_until_it_has_been_well_below() {
    let fixture = Fixture::new().await;
    fixture.disk_is(91);
    assert_eq!(fixture.check().await, ["disk_full"]);
    for percent in [92, 89, 93, 86] {
        fixture.disk_is(percent);
        assert!(fixture.check().await.is_empty(), "at {percent}%");
    }
    fixture.disk_is(80);
    assert!(fixture.check().await.is_empty());
    fixture.disk_is(95);
    assert_eq!(fixture.check().await, ["disk_full"]);
}

#[tokio::test]
async fn growth_and_failures_are_reported_once() {
    let fixture = Fixture::new().await;
    fixture.scan();
    assert!(fixture.check().await.is_empty(), "history is not reported");

    let film = fixture.temp.path().join("scan/films/new.mkv");
    fs::write(film, vec![1; 3_000_000]).unwrap();
    fixture.scan();
    fixture.alerts().check(&fixture.state).await.unwrap();
    {
        let received = fixture.received.lock().unwrap();
        assert_eq!(received.len(), 1, "{received:?}");
        assert_eq!(received[0]["event"], "folder_grew");
        let url = received[0]["url"].as_str().unwrap();
        assert!(
            url.starts_with("https://rooted.example.com/?root_path="),
            "{url}"
        );
        assert!(url.ends_with("films"), "{url}");
    }
    fixture.received.lock().unwrap().clear();
    assert!(fixture.check().await.is_empty());

    let repository = &fixture.state.repository;
    let scan = repository.start_scan(&fixture.root, None).unwrap();
    repository.fail_scan(scan.id, "the disk went away").unwrap();
    assert_eq!(fixture.check().await, ["scan_failed"]);
    assert!(fixture.check().await.is_empty());
}

#[tokio::test]
async fn the_webhook_address_is_not_in_errors() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let webhook = format!("http://{}/secret-token", listener.local_addr().unwrap());
    drop(listener);
    let lookup = |name: &str| (name == "ROOTED_WEBHOOK_URL").then(|| webhook.clone());
    let alerts = Alerts::load(lookup, None).unwrap().unwrap();
    let error = format!("{:#}", alerts.send_test().await.unwrap_err());
    assert!(!error.contains("secret-token"), "{error}");
    assert!(!format!("{alerts:?}").contains("secret-token"));
}
