//! Application entry point for the rooted backend.
//!
//! The binary owns startup concerns only: configuration loading, repository initialization,
//! background scan scheduling, and Axum server bootstrap. Domain logic stays in nearby modules so
//! the startup path remains readable top-to-bottom.

mod alerts;
mod api;
mod app;
mod auth;
mod capacity;
mod config;
mod db;
mod domain;
mod frontend;
mod health;
mod live;
mod metrics;
mod scanner;
mod scheduler;
mod suggestions;
mod time;

#[cfg(test)]
mod tests;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing::info;

use crate::alerts::Alerts;
use crate::app::AppState;
use crate::auth::{Auth, AuthSettings};
use crate::config::Config;
use crate::db::Repository;
use crate::metrics::MetricsSettings;

/// Start the HTTP server after wiring configuration, storage, and background jobs together.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("health") {
        return health::probe(&config::bind_addr(|name| std::env::var(name).ok())).await;
    }
    install_tracing();

    if std::env::args().nth(1).as_deref() == Some("test-alert") {
        let var = |name: &str| std::env::var(name).ok();
        let public_url = AuthSettings::load(var)?.public_url;
        return alerts::test(var, public_url).await;
    }

    let config = Config::from_env().context("load configuration")?;
    let auth_settings = AuthSettings::load(|name| std::env::var(name).ok())
        .context("load sign-in configuration")?;
    let metrics = MetricsSettings::load(|name| std::env::var(name).ok(), auth_settings.enabled())
        .context("load metrics configuration")?;
    let alerts = Alerts::load(
        |name| std::env::var(name).ok(),
        auth_settings.public_url.clone(),
    )
    .context("load alert configuration")?;
    let repository = Repository::open_with(&config.database_path, config.storage_rules)
        .context("open database")?;
    let repository = Arc::new(repository);
    repository
        .mark_running_scans_abandoned()
        .context("mark abandoned scans")?;
    let paths: Vec<_> = config
        .roots
        .iter()
        .map(|root| (root.id.as_str(), root.path.to_string_lossy()))
        .collect();
    let paths: Vec<_> = paths.iter().map(|(id, path)| (*id, &**path)).collect();
    repository
        .follow_roots(&paths)
        .context("move history to where each root is now")?;
    let auth = Auth::new(auth_settings, &auth::secret_path(&config.database_path)?)
        .context("set up sign-in")?;
    let state = Arc::new(AppState::new(config.clone(), repository));

    state.spawn_scheduler();
    state.spawn_disk_sampler();
    if let Some(alerts) = alerts {
        alerts.spawn(Arc::clone(&state));
    }

    let queue = Arc::clone(&state.queue);
    let mut router = app::build_router(Arc::clone(&state), Arc::new(auth))?;
    if let Some(metrics) = metrics {
        router = router.merge(metrics::routes(state, metrics));
    }
    let addr: SocketAddr = config
        .bind_addr
        .parse()
        .with_context(|| format!("parse bind address {}", config.bind_addr))?;
    let listener = TcpListener::bind(addr).await.context("bind listener")?;

    info!("serving rooted on http://{}", addr);
    let shutdown = shutdown_signal().context("listen for shutdown signals")?;
    // The runtime then waits for the scan threads to record that they stopped.
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown.await;
            info!("shutting down");
            queue.stop_all();
        })
        .await
        .context("run server")
}

/// Resolve on `SIGTERM`, which `docker stop` sends, or Ctrl-C.
fn shutdown_signal() -> std::io::Result<impl Future<Output = ()>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

/// Install a small tracing setup suited to both local development and container deployment.
fn install_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "rooted=info,tower_http=info".into());

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .compact()
        .init();
}
