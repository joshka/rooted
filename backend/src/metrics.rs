//! `GET /metrics`, for Prometheus.
//!
//! It is off unless `ROOTED_METRICS` is `true`, and it only reads what has already been stored, so
//! asking never touches a disk or starts a scan. It sits beside the sign-in pages rather than behind
//! them, and checks its own token.

use std::fmt::Write;
use std::sync::Arc;

use anyhow::bail;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use jiff::{SignedDuration, Timestamp};
use subtle::ConstantTimeEq;
use tracing::error;

use crate::app::AppState;
use crate::auth;

/// The content type of the Prometheus text format.
const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// Disk figures older than this are not reported.
const OUT_OF_DATE: SignedDuration = SignedDuration::from_hours(1);

/// How `/metrics` is served.
#[derive(Debug)]
pub struct MetricsSettings {
    /// What a scraper sends as `Authorization: Bearer`, or `None` to let anyone read.
    token: Option<String>,
}

impl MetricsSettings {
    /// Read the settings by name, or `None` when metrics are off.
    ///
    /// With sign-in on, a token is required, because metrics would otherwise be the one thing left
    /// open.
    pub fn load(
        lookup: impl Fn(&str) -> Option<String>,
        sign_in: bool,
    ) -> anyhow::Result<Option<Self>> {
        let enabled = match lookup("ROOTED_METRICS").as_deref().map(str::trim) {
            None | Some("" | "false" | "0") => false,
            Some("true" | "1") => true,
            Some(value) => bail!("ROOTED_METRICS must be true or false, not {value:?}"),
        };
        if !enabled {
            return Ok(None);
        }
        let token = auth::secret(&lookup, "ROOTED_METRICS_TOKEN")?;
        if sign_in && token.is_none() {
            bail!("set ROOTED_METRICS_TOKEN: metrics need their own token when sign-in is on");
        }
        Ok(Some(Self { token }))
    }

    fn allows(&self, headers: &HeaderMap) -> bool {
        let Some(token) = &self.token else {
            return true;
        };
        headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
            .is_some_and(|(scheme, given)| {
                scheme.eq_ignore_ascii_case("bearer")
                    && bool::from(given.as_bytes().ct_eq(token.as_bytes()))
            })
    }
}

/// The `/metrics` route.
pub fn routes(state: Arc<AppState>, settings: MetricsSettings) -> Router {
    let settings = Arc::new(settings);
    Router::new()
        .route("/metrics", get(metrics))
        .with_state((state, settings))
}

async fn metrics(
    State((state, settings)): State<(Arc<AppState>, Arc<MetricsSettings>)>,
    headers: HeaderMap,
) -> Response {
    if !settings.allows(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response();
    }
    match render(&state, Timestamp::now()) {
        Ok(body) => ([(header::CONTENT_TYPE, CONTENT_TYPE)], body).into_response(),
        Err(error) => {
            error!("unable to gather metrics: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The names and meanings of the metrics. These are stable: see `docs/metrics.md`.
const FAMILIES: [(&str, &str); 9] = [
    (
        "rooted_disk_size_bytes",
        "Size of the disk holding the root.",
    ),
    ("rooted_disk_used_bytes", "Space used on that disk."),
    (
        "rooted_disk_available_bytes",
        "Space an ordinary user can still write.",
    ),
    (
        "rooted_scanned_size_bytes",
        "Allocated size found by the last completed scan.",
    ),
    (
        "rooted_scanned_files",
        "Files found by the last completed scan.",
    ),
    (
        "rooted_unreadable_paths",
        "Problems reading paths in the last completed scan.",
    ),
    (
        "rooted_last_scan_timestamp_seconds",
        "When the last scan ended.",
    ),
    (
        "rooted_last_scan_duration_seconds",
        "How long the last scan took.",
    ),
    (
        "rooted_last_scan_success",
        "1 if the last scan to end completed, otherwise 0.",
    ),
];

/// One gauge for each root that has it, labelled by the root's ID and nothing else.
fn render(state: &AppState, now: Timestamp) -> anyhow::Result<String> {
    let mut samples: [Vec<(String, f64)>; FAMILIES.len()] = Default::default();
    for root in &state.config.roots {
        let path = root.path.to_string_lossy();
        let label = escape(&root.id);
        let disk = state
            .repository
            .latest_disk_sample(&path)?
            .filter(|sample| now - sample.taken_at <= OUT_OF_DATE)
            .map(|sample| sample.capacity);
        let scans = state.repository.scan_figures(&path)?;
        let last = scans.last_ended.as_ref();
        let values = [
            disk.map(|disk| disk.total_bytes as f64),
            disk.map(|disk| disk.used_bytes as f64),
            disk.map(|disk| disk.available_bytes as f64),
            scans.completed.map(|scan| scan.size_bytes as f64),
            scans.completed.map(|scan| scan.file_count as f64),
            scans.completed.map(|scan| scan.unreadable_paths as f64),
            last.and_then(|scan| scan.completed_at).map(seconds),
            last.and_then(|scan| Some(seconds(scan.completed_at?) - seconds(scan.started_at))),
            last.map(|scan| f64::from(u8::from(scan.completed))),
        ];
        for (family, value) in samples.iter_mut().zip(values) {
            family.extend(value.map(|value| (label.clone(), value)));
        }
    }

    let mut body = String::new();
    for ((name, help), samples) in FAMILIES.iter().zip(samples) {
        if samples.is_empty() {
            continue;
        }
        writeln!(body, "# HELP {name} {help}\n# TYPE {name} gauge")?;
        for (root, value) in samples {
            writeln!(body, "{name}{{root=\"{root}\"}} {value}")?;
        }
    }
    Ok(body)
}

fn seconds(time: Timestamp) -> f64 {
    time.as_millisecond() as f64 / 1000.0
}

fn escape(label: &str) -> String {
    label
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(vars: &[(&str, &str)], sign_in: bool) -> anyhow::Result<Option<MetricsSettings>> {
        let lookup = |name: &str| {
            vars.iter()
                .find(|var| var.0 == name)
                .map(|var| var.1.to_string())
        };
        MetricsSettings::load(lookup, sign_in)
    }

    #[test]
    fn metrics_are_off_by_default_and_need_a_token_with_sign_in() {
        assert!(load(&[], true).unwrap().is_none());
        assert!(load(&[("ROOTED_METRICS", "yes")], false).is_err());
        assert!(load(&[("ROOTED_METRICS", "true")], true).is_err());
        assert!(
            load(&[("ROOTED_METRICS", "true")], false)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn a_token_is_checked() {
        let vars = [("ROOTED_METRICS", "true"), ("ROOTED_METRICS_TOKEN", "abc")];
        let settings = load(&vars, true).unwrap().unwrap();
        let with = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::AUTHORIZATION, value.parse().unwrap());
            settings.allows(&headers)
        };
        assert!(with("Bearer abc"));
        assert!(with("bearer abc"));
        assert!(!with("Bearer abcd"));
        assert!(!with("Basic abc"));
        assert!(!settings.allows(&HeaderMap::new()));
    }
}
