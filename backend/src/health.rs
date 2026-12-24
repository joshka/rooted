//! The health check: `GET /health`, and `rooted health` to call it from inside the container.
//!
//! It says only that the process is up and answering. It deliberately avoids the database, which a
//! scan can keep busy, so a slow disk never makes Docker report a working container as unhealthy.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use anyhow::{Context, bail};
use axum::Json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// How long `rooted health` waits for an answer.
const TIMEOUT: Duration = Duration::from_secs(3);

/// Answer `GET /health`.
pub async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok" }))
}

/// Ask the server listening on `bind_addr` whether it is healthy.
///
/// This saves the image from needing an HTTP client such as curl.
pub async fn probe(bind_addr: &str) -> anyhow::Result<()> {
    let address = loopback_for(
        bind_addr
            .parse()
            .with_context(|| format!("parse bind address {bind_addr}"))?,
    );
    tokio::time::timeout(TIMEOUT, request(address))
        .await
        .with_context(|| format!("{address} did not answer in time"))?
}

async fn request(address: SocketAddr) -> anyhow::Result<()> {
    let mut stream = TcpStream::connect(address)
        .await
        .with_context(|| format!("connect to {address}"))?;
    let request = format!("GET /health HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await?;
    if !response.starts_with(b"HTTP/1.1 200 ") {
        let status = response.split(|byte| *byte == b'\r').next().unwrap_or(b"");
        bail!("unhealthy: {}", String::from_utf8_lossy(status));
    }
    Ok(())
}

/// The address to connect to for a server bound to `bind_addr`, which may be every interface.
fn loopback_for(bind_addr: SocketAddr) -> SocketAddr {
    let ip = match bind_addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    SocketAddr::new(ip, bind_addr.port())
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::routing::get;
    use tokio::net::TcpListener;

    use super::*;

    async fn serve(router: Router) -> SocketAddr {
        let listener = TcpListener::bind("0.0.0.0:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await });
        address
    }

    #[tokio::test]
    async fn probe_accepts_a_healthy_server() {
        let address = serve(Router::new().route("/health", get(health))).await;
        probe(&address.to_string()).await.unwrap();
    }

    #[tokio::test]
    async fn probe_rejects_an_error_and_a_closed_port() {
        let address = serve(Router::new()).await;
        let error = probe(&address.to_string()).await.unwrap_err().to_string();
        assert!(error.contains("404"), "{error}");

        let unused = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed = unused.local_addr().unwrap();
        drop(unused);
        assert!(probe(&closed.to_string()).await.is_err());
    }
}
