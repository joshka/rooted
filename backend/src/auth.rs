//! Optional sign-in, with an OpenID Connect provider, a shared password, or both.
//!
//! [`protect`] puts a router behind sign-in, and [`routes`] serves the sign-in pages. A route that
//! needs neither, such as `/health`, or that checks a token of its own, belongs beside them in
//! `app::build_router` and not in the protected router.
//!
//! Everyone who signs in sees the same thing, so a session records no identity. Identity headers
//! from a proxy are ignored, because anyone who reaches rooted directly could send them.

mod oidc;
mod page;
mod session;
mod settings;
mod throttle;

#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use axum::extract::{Form, Query, Request, State};
use axum::http::{HeaderMap, Method as HttpMethod, StatusCode, header};
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openidconnect::url::{Position, Url};
use serde::Deserialize;
use subtle::ConstantTimeEq;
use tracing::{info, warn};

use self::oidc::{CALLBACK_PATH, Callback, Oidc, Refusal};
use self::page::Page;
use self::session::{Method, SessionKeys};
pub use self::settings::{AuthSettings, secret};
use self::throttle::{Outcome, Throttle};

const SIGN_IN_PATH: &str = "/auth/sign-in";
const OIDC_PATH: &str = "/auth/oidc";

/// Everything needed to sign people in and recognise them afterwards.
pub struct Auth {
    /// `None` when sign-in is off, and everyone is let in.
    sessions: Option<SessionKeys>,
    public_url: Option<Url>,
    password: Option<String>,
    throttle: Throttle,
    oidc: Option<Oidc>,
}

impl Auth {
    /// Set up sign-in. `secret_path` is where the key that signs sessions is kept.
    pub fn new(settings: AuthSettings, secret_path: &Path) -> anyhow::Result<Self> {
        if !settings.enabled() {
            warn!(
                "sign-in is off, so anyone who can reach this address can see your file names. \
                 Set ROOTED_PASSWORD or ROOTED_OIDC_ISSUER to change that"
            );
            return Ok(Self {
                sessions: None,
                public_url: settings.public_url,
                password: None,
                throttle: Throttle::new(),
                oidc: None,
            });
        }

        let secret = session::load_or_create_secret(secret_path)?;
        let sessions = SessionKeys::new(&secret, &settings);
        let oidc = match (settings.oidc, &settings.public_url) {
            (Some(oidc), Some(public_url)) => {
                info!("people can sign in with {}", oidc.issuer);
                if oidc.allowed_emails.is_none() && oidc.allowed_groups.is_none() {
                    info!("anyone the provider lets through can sign in");
                }
                Some(Oidc::new(oidc, public_url, sessions.flow.clone())?)
            }
            _ => None,
        };
        if settings.password.is_some() {
            info!("people can sign in with the shared password");
        }
        Ok(Self {
            sessions: Some(sessions),
            public_url: settings.public_url,
            password: settings.password,
            throttle: Throttle::new(),
            oidc,
        })
    }

    fn is_allowed_in(&self, headers: &HeaderMap) -> bool {
        self.sessions
            .as_ref()
            .is_none_or(|sessions| sessions.is_signed_in(headers))
    }

    /// Where to start signing in with OIDC.
    ///
    /// This is always on the public address, because that is where the provider sends people back to
    /// and where the cookies have to be.
    fn oidc_url(&self, next: &str) -> Option<String> {
        self.oidc.as_ref()?;
        let mut url = self.public_url.as_ref()?.join(OIDC_PATH).ok()?;
        url.query_pairs_mut().append_pair("next", next);
        Some(url.into())
    }

    /// Whether a cookie set in answer to this request should be limited to HTTPS.
    ///
    /// Browsers name the page's address when they submit the form. That is right even if a proxy
    /// handles HTTPS, or if some people use the public address and others a local one.
    fn is_https(&self, headers: &HeaderMap) -> bool {
        match headers
            .get(header::ORIGIN)
            .and_then(|origin| origin.to_str().ok())
        {
            Some(origin) if origin != "null" => origin.starts_with("https://"),
            _ => self
                .public_url
                .as_ref()
                .is_some_and(|url| url.scheme() == "https"),
        }
    }
}

/// Require a session for every route in `router`, including its fallback.
pub fn protect(router: Router, auth: Arc<Auth>) -> Router {
    router
        .layer(from_fn_with_state(auth, require_session))
        .layer(from_fn(refuse_other_sites))
}

/// The pages for signing in and out, which work without a session.
pub fn routes(auth: Arc<Auth>) -> Router {
    Router::new()
        .route(SIGN_IN_PATH, get(sign_in_page).post(sign_in_with_password))
        .route(OIDC_PATH, get(start_oidc))
        .route(CALLBACK_PATH, get(finish_oidc))
        .route("/auth/sign-out", post(sign_out))
        .route("/auth/session", get(session_status))
        .layer(from_fn(refuse_other_sites))
        .with_state(auth)
}

async fn require_session(State(auth): State<Arc<Auth>>, request: Request, next: Next) -> Response {
    if auth.is_allowed_in(request.headers()) {
        return next.run(request).await;
    }
    let wants_page = request
        .headers()
        .get(header::ACCEPT)
        .and_then(|accept| accept.to_str().ok())
        .is_some_and(|accept| accept.contains("text/html"));
    let is_get = matches!(*request.method(), HttpMethod::GET | HttpMethod::HEAD);
    let path = request.uri().path();
    if is_get && wants_page && path != "/api" && !path.starts_with("/api/") {
        let next = request
            .uri()
            .path_and_query()
            .map_or("/", |next| next.as_str());
        return Redirect::to(&sign_in_url(next)).into_response();
    }
    (
        StatusCode::UNAUTHORIZED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({ "error": "sign in first" })),
    )
        .into_response()
}

fn sign_in_url(next: &str) -> String {
    format!("{SIGN_IN_PATH}?next={}", urlencoding::encode(next))
}

/// Refuse requests that change something when a page on another site sent them.
///
/// `Sec-Fetch-Site` is reliable but browsers only send it over HTTPS or to localhost. Otherwise,
/// compare the page's address with the one it is calling. Without either header, the request is not
/// from a browser, so there is no signed-in person to take advantage of.
async fn refuse_other_sites(request: Request, next: Next) -> Response {
    let is_safe = matches!(
        *request.method(),
        HttpMethod::GET | HttpMethod::HEAD | HttpMethod::OPTIONS
    );
    if is_safe || is_same_site(request.headers()) {
        return next.run(request).await;
    }
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({
            "error": "this request came from another site. If you use a proxy, it must pass on the \
                      Host header",
        })),
    )
        .into_response()
}

fn is_same_site(headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get("sec-fetch-site") {
        return site == "same-origin" || site == "none";
    }
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let origin = origin.to_str().unwrap_or_default();
    let origin_host = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"));
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    match (origin_host, host) {
        (Some(origin_host), Some(host)) => origin_host.eq_ignore_ascii_case(host),
        _ => false,
    }
}

#[derive(Deserialize)]
struct SignInQuery {
    next: Option<String>,
    /// Present after signing out, to stop the provider from signing the person straight back in.
    signed_out: Option<String>,
}

async fn sign_in_page(
    State(auth): State<Arc<Auth>>,
    headers: HeaderMap,
    Query(query): Query<SignInQuery>,
) -> Response {
    let next = local_path(query.next.as_deref());
    if auth.is_allowed_in(&headers) {
        return Redirect::to(&next).into_response();
    }
    let oidc_url = auth.oidc_url(&next);
    if let Some(oidc_url) = &oidc_url
        && auth.password.is_none()
        && query.signed_out.is_none()
    {
        return Redirect::to(oidc_url).into_response();
    }
    Page::SignIn {
        message: query.signed_out.map(|_| "You have signed out."),
        oidc_url: oidc_url.as_deref(),
        password: auth.password.is_some(),
        next: &next,
    }
    .respond(StatusCode::OK)
}

#[derive(Deserialize)]
struct PasswordForm {
    password: String,
    next: Option<String>,
}

async fn sign_in_with_password(
    State(auth): State<Arc<Auth>>,
    headers: HeaderMap,
    Form(form): Form<PasswordForm>,
) -> Response {
    let next = local_path(form.next.as_deref());
    let (Some(sessions), Some(password)) = (&auth.sessions, &auth.password) else {
        return Redirect::to(&sign_in_url(&next)).into_response();
    };
    let is_correct = || password.as_bytes().ct_eq(form.password.as_bytes()).into();
    let (status, message) = match auth.throttle.attempt(is_correct).await {
        Outcome::Accepted => {
            let cookies = sessions.sign_in(Method::Password, auth.is_https(&headers));
            return (cookies, Redirect::to(&next)).into_response();
        }
        Outcome::Rejected => {
            warn!("someone entered a wrong password");
            (StatusCode::UNAUTHORIZED, "That password is not right.")
        }
        Outcome::Busy => (
            StatusCode::TOO_MANY_REQUESTS,
            "Too many wrong passwords. Try again in a moment.",
        ),
    };
    Page::SignIn {
        message: Some(message),
        oidc_url: auth.oidc_url(&next).as_deref(),
        password: true,
        next: &next,
    }
    .respond(status)
}

async fn start_oidc(State(auth): State<Arc<Auth>>, Query(query): Query<SignInQuery>) -> Response {
    let next = local_path(query.next.as_deref());
    let Some(oidc) = &auth.oidc else {
        return Redirect::to(&sign_in_url(&next)).into_response();
    };
    match oidc.start(next).await {
        Ok((cookies, url)) => (cookies, Redirect::to(url.as_str())).into_response(),
        Err(error) => refuse(Refusal::Provider(error)),
    }
}

async fn finish_oidc(
    State(auth): State<Arc<Auth>>,
    headers: HeaderMap,
    Query(callback): Query<Callback>,
) -> Response {
    let (Some(sessions), Some(oidc)) = (&auth.sessions, &auth.oidc) else {
        return Redirect::to(SIGN_IN_PATH).into_response();
    };
    match oidc.finish(&headers, callback).await {
        Ok((clear_flow, next)) => {
            let cookies = sessions.sign_in(Method::Oidc, oidc.secure);
            (clear_flow, cookies, Redirect::to(&next)).into_response()
        }
        Err(refusal) => refuse(refusal),
    }
}

fn refuse(refusal: Refusal) -> Response {
    let (status, title, message) = match refusal {
        Refusal::NotAllowed => {
            warn!("refused someone who is not on the allowed list");
            (
                StatusCode::FORBIDDEN,
                "Not allowed",
                "You signed in, but your account is not allowed to use rooted.",
            )
        }
        Refusal::StartAgain => (
            StatusCode::BAD_REQUEST,
            "Please try again",
            "This sign-in took too long or was started in another browser.",
        ),
        Refusal::Provider(error) => {
            warn!("signing in with OIDC failed: {error:#}");
            (
                StatusCode::BAD_GATEWAY,
                "Sign-in failed",
                "The sign-in provider could not be reached or refused. The log has the details.",
            )
        }
    };
    Page::Message { title, message }.respond(status)
}

async fn sign_out() -> Response {
    let page = format!("{SIGN_IN_PATH}?signed_out=1");
    (session::sign_out(), Redirect::to(&page)).into_response()
}

/// Tell the app whether to offer signing out.
async fn session_status(State(auth): State<Arc<Auth>>, headers: HeaderMap) -> Response {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({
            "sign_in_required": auth.sessions.is_some(),
            "signed_in": auth.sessions.is_some() && auth.is_allowed_in(&headers),
        })),
    )
        .into_response()
}

/// Reduce the page to continue to after signing in to a path here, so that a link cannot use the
/// sign-in page to send people to another site.
fn local_path(next: Option<&str>) -> String {
    let path = || {
        let base = Url::parse("http://rooted.invalid").ok()?;
        // This parses like a browser does, so tricks such as `/\example.com` are recognised.
        let url = base.join(next?).ok()?;
        let path = &url[Position::BeforePath..];
        let is_local = url.origin() == base.origin() && !path.starts_with("//");
        (is_local && !path.starts_with("/auth/")).then(|| path.to_string())
    };
    path().unwrap_or_else(|| "/".into())
}

/// Where the signing secret is kept: beside the database, which is on a private, writable volume.
pub fn secret_path(database_path: &Path) -> anyhow::Result<std::path::PathBuf> {
    let folder = database_path
        .parent()
        .context("ROOTED_DATABASE_PATH has no folder")?;
    Ok(folder.join("session.key"))
}
