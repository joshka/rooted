//! Application entry point for the rooted backend.
//!
//! The binary owns startup concerns only: configuration loading, repository initialization,
//! background scan scheduling, and Axum server bootstrap. Domain logic stays in nearby modules so
//! the startup path remains readable top-to-bottom.

mod api;
mod app;
mod config;
mod db;
mod domain;
mod frontend;
mod scanner;

#[cfg(test)]
mod tests;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use tokio::net::TcpListener;
use tracing::info;

use crate::app::AppState;
use crate::config::Config;
use crate::db::Repository;

/// Start the HTTP server after wiring configuration, storage, and background jobs together.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    install_tracing();

    let config = Config::from_env().context("load configuration")?;
    let repository = Arc::new(Repository::open(&config.database_path).context("open database")?);
    repository
        .mark_running_scans_abandoned()
        .context("mark abandoned scans")?;
    let state = Arc::new(AppState::new(config.clone(), repository));

    state.spawn_scheduler();

    let router = app::build_router(state)?;
    let addr: SocketAddr = config
        .bind_addr
        .parse()
        .with_context(|| format!("parse bind address {}", config.bind_addr))?;
    let listener = TcpListener::bind(addr).await.context("bind listener")?;

    info!("serving rooted on http://{}", addr);
    axum::serve(listener, router).await.context("run server")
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
