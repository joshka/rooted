//! Messages to a webhook when a disk is nearly full, a folder jumps in size, or a scan fails.
//!
//! This runs beside the scans and only reads what they have stored, so a slow or broken webhook
//! cannot hold them up. What has been sent is remembered in the database, so restarting does not
//! send it again. The webhook address often holds a secret, so it is never logged or shown.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use chrono::{DateTime, Utc};
use openidconnect::url::Url;
use serde::Serialize;
use tracing::{error, info, warn};

use crate::app::AppState;
use crate::auth;
use crate::capacity::{self, Disk};
use crate::config::Root;
use crate::db::Repository;
use crate::domain::{Change, EntryType, Scan, ScanStatus};

/// The version of the JSON message. Raise it when a field changes meaning or goes away.
const VERSION: u32 = 1;

/// How often to look for something to report.
const CHECK_EVERY: Duration = Duration::from_secs(30);

/// How long to wait before each further attempt.
const RETRY_AFTER: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(120),
];

const TIMEOUT: Duration = Duration::from_secs(10);

/// A disk must fall this many points below the limit before passing it counts again.
const CLEARLY_BELOW: f64 = 5.0;

/// The most folders reported for one scan.
const FOLDERS_PER_SCAN: usize = 5;

/// The shape of the body that is posted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Json,
    /// Plain text, with a title and link in the headers that ntfy reads.
    Ntfy,
}

/// Where alerts go and what causes them.
pub struct Alerts {
    webhook: Url,
    format: Format,
    public_url: Option<Url>,
    disk_percent: f64,
    growth_bytes: u64,
    retry_after: &'static [Duration],
    client: reqwest::Client,
}

impl fmt::Debug for Alerts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Alerts")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

/// One thing to tell someone.
#[derive(Debug, Serialize)]
pub struct Message {
    version: u32,
    event: Event,
    /// What happened, in a sentence.
    message: String,
    root: String,
    /// The folder or file responsible.
    folder: String,
    /// Where to see it, if `ROOTED_PUBLIC_URL` is set.
    url: Option<String>,
    time: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Event {
    DiskFull,
    FolderGrew,
    ScanFailed,
    Test,
}

/// What to remember once the messages for one event have been dealt with.
struct Pending {
    messages: Vec<Message>,
    key: String,
    value: i64,
}

impl Alerts {
    /// Read the settings by name, or `None` when there is no webhook.
    pub fn load(
        lookup: impl Fn(&str) -> Option<String>,
        public_url: Option<Url>,
    ) -> anyhow::Result<Option<Self>> {
        let Some(webhook) = auth::secret(&lookup, "ROOTED_WEBHOOK_URL")? else {
            return Ok(None);
        };
        // Parse errors do not repeat the value, which may be secret.
        let webhook = Url::parse(webhook.trim()).context("ROOTED_WEBHOOK_URL is not a URL")?;
        if !matches!(webhook.scheme(), "http" | "https") {
            bail!("ROOTED_WEBHOOK_URL must start with https:// or http://");
        }
        let format = match lookup("ROOTED_WEBHOOK_FORMAT").as_deref().map(str::trim) {
            None | Some("" | "json") => Format::Json,
            Some("ntfy") => Format::Ntfy,
            Some(value) => bail!("ROOTED_WEBHOOK_FORMAT must be json or ntfy, not {value:?}"),
        };
        let number = |name: &str, default: u64| match lookup(name) {
            Some(value) if !value.trim().is_empty() => value
                .trim()
                .parse()
                .with_context(|| format!("parse {name}={value}")),
            _ => Ok(default),
        };
        let disk_percent = number("ROOTED_ALERT_DISK_PERCENT", 90)?;
        if !(1..=100).contains(&disk_percent) {
            bail!("ROOTED_ALERT_DISK_PERCENT must be from 1 to 100");
        }
        Ok(Some(Self {
            webhook,
            format,
            public_url,
            disk_percent: disk_percent as f64,
            growth_bytes: number("ROOTED_ALERT_GROWTH_BYTES", 50 << 30)?,
            retry_after: &RETRY_AFTER,
            client: reqwest::Client::builder()
                .timeout(TIMEOUT)
                // A redirected POST would arrive as a GET without the message.
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .context("set up the webhook client")?,
        }))
    }

    /// Look for things to report now and then, for as long as the server runs.
    pub fn spawn(self, state: Arc<AppState>) {
        info!("alerts are on");
        let alerts = Arc::new(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(CHECK_EVERY);
            loop {
                ticker.tick().await;
                if let Err(error) = alerts.check(&state).await {
                    warn!("unable to check for alerts: {error:#}");
                }
            }
        });
    }

    /// Send what is new, and remember it.
    pub(crate) async fn check(self: &Arc<Self>, state: &Arc<AppState>) -> anyhow::Result<()> {
        let (alerts, shared) = (Arc::clone(self), Arc::clone(state));
        let pending = tokio::task::spawn_blocking(move || {
            alerts.pending(&shared.repository, &shared.config.roots, Utc::now())
        })
        .await??;
        for event in pending {
            for message in &event.messages {
                // One that cannot be delivered is dropped, so that later ones still go out.
                if let Err(error) = self.send(message).await {
                    error!("unable to send an alert: {error:#}");
                }
            }
            state
                .repository
                .set_alert_state(&event.key, Some(event.value))?;
        }
        Ok(())
    }

    fn pending(
        &self,
        repository: &Repository,
        roots: &[Root],
        now: DateTime<Utc>,
    ) -> anyhow::Result<Vec<Pending>> {
        let mut pending = Vec::new();
        for root in roots {
            self.ended_scans(repository, &root.path.to_string_lossy(), now, &mut pending)?;
        }
        for disk in capacity::disks(repository, roots, now)? {
            self.full_disk(repository, &disk, now, &mut pending)?;
        }
        Ok(pending)
    }

    /// Scans of a root that have ended since the last one looked at.
    fn ended_scans(
        &self,
        repository: &Repository,
        root: &str,
        now: DateTime<Utc>,
        pending: &mut Vec<Pending>,
    ) -> anyhow::Result<()> {
        let key = format!("scan:{root}");
        // Newest first.
        let scans = repository.list_scans(Some(root))?;
        let mut ended = scans.iter().filter(|s| s.status != ScanStatus::Running);
        let Some(seen) = repository.alert_state(&key)? else {
            // Turning alerts on does not report the history.
            let latest = ended.next().map_or(0, |scan| scan.id);
            return repository.set_alert_state(&key, Some(latest));
        };
        let new: Vec<&Scan> = ended.take_while(|scan| scan.id > seen).collect();
        for scan in new.into_iter().rev() {
            let messages = match scan.status {
                ScanStatus::Failed => vec![self.failed(scan, now)],
                ScanStatus::Completed => self.grown(repository, scan, now)?,
                _ => Vec::new(),
            };
            pending.push(Pending {
                messages,
                key: key.clone(),
                value: scan.id,
            });
        }
        Ok(())
    }

    fn failed(&self, scan: &Scan, now: DateTime<Utc>) -> Message {
        let error = scan.error_message.as_deref().unwrap_or("unknown error");
        let folder = scan.partial_path.as_deref().unwrap_or(&scan.root_path);
        let text = format!("The scan of {folder} failed: {error}");
        self.message(Event::ScanFailed, text, &scan.root_path, folder, now)
    }

    /// What grew by more than the limit between the scan before and this one.
    fn grown(
        &self,
        repository: &Repository,
        scan: &Scan,
        now: DateTime<Utc>,
    ) -> anyhow::Result<Vec<Message>> {
        let root = &scan.root_path;
        let Some(found) = repository.changes(root, root, Some(scan.id), None)? else {
            return Ok(Vec::new());
        };
        Ok(found
            .changes
            .iter()
            .filter(|change| growth(change) > self.growth_bytes)
            .take(FOLDERS_PER_SCAN)
            .map(|change| {
                let text = format!(
                    "{} grew by {} to {}",
                    change.path,
                    bytes(growth(change)),
                    bytes(change.size_bytes)
                );
                self.message(Event::FolderGrew, text, root, folder_of(change), now)
            })
            .collect())
    }

    /// Report a disk once when it passes the limit, and again only after it has been well below.
    fn full_disk(
        &self,
        repository: &Repository,
        disk: &Disk,
        now: DateTime<Utc>,
        pending: &mut Vec<Pending>,
    ) -> anyhow::Result<()> {
        let Some(root) = disk.roots.first().and_then(|root| root.to_str()) else {
            return Ok(());
        };
        let capacity = disk.capacity;
        // As `df` counts it, leaving out what is reserved for root.
        let room = capacity.used_bytes.saturating_add(capacity.available_bytes);
        let percent = capacity.used_bytes as f64 / room.max(1) as f64 * 100.0;
        let key = format!("disk:{root}");
        let sent = repository.alert_state(&key)?.is_some();
        if sent && percent < self.disk_percent - CLEARLY_BELOW {
            return repository.set_alert_state(&key, None);
        }
        if sent || percent < self.disk_percent {
            return Ok(());
        }
        // Blame whatever grew most in the last scan, if anything did.
        let grew = repository
            .changes(root, root, None, None)?
            .and_then(|found| found.changes.into_iter().find(|c| growth(c) > 0));
        let folder = grew.as_ref().map_or(root, folder_of);
        let text = format!(
            "The disk of {root} is {percent:.0}% full, with {} free. {}",
            bytes(capacity.available_bytes),
            grew.as_ref().map_or_else(
                || "Nothing stands out in the last scan".to_string(),
                |change| format!(
                    "{} grew the most, by {}",
                    change.path,
                    bytes(growth(change))
                ),
            )
        );
        pending.push(Pending {
            messages: vec![self.message(Event::DiskFull, text, root, folder, now)],
            key,
            value: 1,
        });
        Ok(())
    }

    fn message(
        &self,
        event: Event,
        message: String,
        root: &str,
        folder: &str,
        time: DateTime<Utc>,
    ) -> Message {
        let url = self.public_url.clone().map(|mut url| {
            url.query_pairs_mut().append_pair("root_path", root);
            if folder != root {
                url.query_pairs_mut().append_pair("path", folder);
            }
            url.into()
        });
        Message {
            version: VERSION,
            event,
            message,
            root: root.into(),
            folder: folder.into(),
            url,
            time,
        }
    }

    /// Send a message that only shows the webhook works.
    pub async fn send_test(&self) -> anyhow::Result<()> {
        let text = "This is a test alert from rooted".to_string();
        let message = self.message(Event::Test, text, "", "", Utc::now());
        self.attempt(&message).await
    }

    /// Post a message, trying again after growing delays.
    async fn send(&self, message: &Message) -> anyhow::Result<()> {
        for delay in self.retry_after {
            match self.attempt(message).await {
                Ok(()) => return Ok(()),
                Err(error) => warn!("an alert was not delivered, trying again: {error:#}"),
            }
            tokio::time::sleep(*delay).await;
        }
        self.attempt(message).await
    }

    async fn attempt(&self, message: &Message) -> anyhow::Result<()> {
        let request = self.client.post(self.webhook.as_str());
        let request = match self.format {
            Format::Json => request
                .header("content-type", "application/json")
                .body(serde_json::to_vec(message)?),
            Format::Ntfy => {
                let request = request
                    .header("Title", "rooted")
                    .body(message.message.clone());
                match &message.url {
                    Some(url) => request.header("Click", url),
                    None => request,
                }
            }
        };
        let response = request
            .send()
            .await
            // Errors name the address, which may be secret.
            .map_err(reqwest::Error::without_url)
            .context("call the webhook")?;
        if !response.status().is_success() {
            bail!("the webhook answered {}", response.status());
        }
        Ok(())
    }
}

/// Check that the webhook can be reached, for `rooted test-alert`.
pub async fn test(
    lookup: impl Fn(&str) -> Option<String>,
    public_url: Option<Url>,
) -> anyhow::Result<()> {
    let alerts = Alerts::load(lookup, public_url)?.context("set ROOTED_WEBHOOK_URL first")?;
    alerts.send_test().await?;
    println!("The test alert was delivered");
    Ok(())
}

fn growth(change: &Change) -> u64 {
    change.size_bytes.saturating_sub(change.previous_size_bytes)
}

/// The folder to show for a change: itself, or the one holding a file.
fn folder_of(change: &Change) -> &str {
    match change.entry_type {
        EntryType::Root | EntryType::Directory => &change.path,
        _ => change
            .path
            .rsplit_once('/')
            .map_or(change.path.as_str(), |(parent, _)| parent),
    }
}

fn bytes(value: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut scaled = value as f64;
    let mut unit = 0;
    while scaled >= 1024.0 && unit < UNITS.len() - 1 {
        scaled /= 1024.0;
        unit += 1;
    }
    format!("{scaled:.*} {}", usize::from(unit > 0), UNITS[unit])
}
