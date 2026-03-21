//! Frontend asset serving for production deployments.
//!
//! The server can run without built frontend assets during backend-focused development. In that
//! case it serves a tiny HTML note at `/` instead of failing startup.

use std::path::PathBuf;

use axum::Router;
use axum::http::{StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use tower_http::services::{ServeDir, ServeFile};

/// Attach SPA static serving to an existing router when a build directory is available.
pub fn attach_frontend(router: Router, static_dir: Option<PathBuf>) -> Router {
    match static_dir {
        Some(static_dir) if static_dir.exists() => {
            let index = static_dir.join("index.html");
            let service = ServeDir::new(static_dir).not_found_service(ServeFile::new(index));
            router.fallback_service(service)
        }
        _ => router.fallback(get(dev_placeholder)),
    }
}

async fn dev_placeholder(uri: Uri) -> Response {
    let body = format!(
        "<!doctype html><html><body style=\"font-family: ui-sans-serif, system-ui; padding: 2rem;\">\
         <h1>rooted backend</h1>\
         <p>No built frontend assets were found for <code>{}</code>.</p>\
         <p>Run <code>npm install</code> and <code>npm run build</code> in <code>frontend/</code>, or use the Vite dev server during development.</p>\
         </body></html>",
        uri
    );
    (StatusCode::OK, Html(body)).into_response()
}
