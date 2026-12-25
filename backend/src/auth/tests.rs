//! Tests of sign-in as a browser sees it, with a small OIDC provider that can be told to lie.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::body::{Body, to_bytes};
use axum::extract::{Form, State};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use ed25519_dalek::SigningKey;
use ed25519_dalek::pkcs8::EncodePrivateKey;
use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;
use jiff::{SignedDuration, Timestamp};
use openidconnect::core::{
    CoreEdDsaPrivateSigningKey, CoreGenderClaim, CoreJsonWebKeySet,
    CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm,
};
use openidconnect::url::Url;
use openidconnect::{
    Audience, EndUserEmail, IdToken, IdTokenClaims, IssuerUrl, JsonWebKeyId, Nonce,
    PkceCodeChallenge, PkceCodeVerifier, PrivateSigningKey, StandardClaims, SubjectIdentifier,
};
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};
use tokio::net::TcpListener;
use tower::ServiceExt;

use super::oidc::ExtraClaims;
use super::session::{Method, SessionKeys, load_or_create_secret};
use super::{Auth, AuthSettings, local_path};
use crate::app::{AppState, build_router};
use crate::config::Config;
use crate::db::Repository;

const PUBLIC_URL: &str = "https://rooted.test";

/// Every route that must not answer without a session.
const PRIVATE: &[(&str, &str)] = &[
    ("GET", "/"),
    ("GET", "/overview"),
    ("GET", "/assets/index.js"),
    ("GET", "/api/scans"),
    ("POST", "/api/scans/run"),
    ("POST", "/api/scans/1/cancel"),
    ("GET", "/api/scans/1/progress"),
    ("GET", "/api/overview"),
    ("GET", "/api/path"),
    ("GET", "/api/treemap"),
    ("GET", "/api/diff"),
    ("GET", "/api/unknown"),
    ("GET", "/metrics"),
    ("GET", "//health"),
    ("GET", "/health/"),
    ("DELETE", "/api/scans"),
];

fn settings(entries: &[(&str, &str)]) -> anyhow::Result<AuthSettings> {
    AuthSettings::load(|name| {
        let entry = entries.iter().find(|(candidate, _)| *candidate == name)?;
        Some(entry.1.to_string())
    })
}

fn app(folder: &TempDir, settings: AuthSettings) -> Router {
    let path = folder.path().canonicalize().unwrap();
    let database_path = path.join("rooted.db");
    let config = Config::from_vars(|name| match name {
        "ROOTED_DATABASE_PATH" => Some(database_path.display().to_string()),
        "ROOTED_SCAN_ROOTS" => Some(path.display().to_string()),
        _ => None,
    })
    .unwrap();
    let repository = Arc::new(Repository::open(&database_path).unwrap());
    let auth = Auth::new(settings, &super::secret_path(&database_path).unwrap()).unwrap();
    build_router(Arc::new(AppState::new(config, repository)), Arc::new(auth)).unwrap()
}

/// A request builder for the public address.
fn request(method: &str, uri: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "rooted.test")
}

async fn send(app: &Router, request: axum::http::request::Builder, body: &str) -> Response {
    let request = request.body(Body::from(body.to_string())).unwrap();
    app.clone().oneshot(request).await.unwrap()
}

/// The cookies that a response sets, as a browser would send them back.
fn cookies(response: &Response) -> String {
    let cookies: Vec<&str> = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|cookie| cookie.to_str().unwrap().split(';').next().unwrap())
        .collect();
    cookies.join("; ")
}

fn location(response: &Response) -> &str {
    response.headers()[header::LOCATION].to_str().unwrap()
}

async fn text(response: Response) -> String {
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

async fn enter_password(app: &Router, password: &str, next: &str) -> Response {
    let form = format!(
        "password={}&next={}",
        urlencoding::encode(password),
        urlencoding::encode(next)
    );
    let request = request("POST", "/auth/sign-in")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ORIGIN, PUBLIC_URL);
    send(app, request, &form).await
}

/// Assert that every private route refuses this cookie, both as an API call and as a page.
async fn assert_locked_out(app: &Router, cookie: &str) {
    for (method, uri) in PRIVATE {
        let call = request(method, uri).header(header::COOKIE, cookie);
        let response = send(app, call, "").await;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {uri}"
        );
    }
    let page = request("GET", "/path?path=/scan/a%26b")
        .header(header::COOKIE, cookie)
        .header(header::ACCEPT, "text/html,*/*");
    let response = send(app, page, "").await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        location(&response),
        "/auth/sign-in?next=%2Fpath%3Fpath%3D%2Fscan%2Fa%2526b"
    );
}

async fn is_signed_in(app: &Router, cookie: &str) -> bool {
    let call = request("GET", "/api/scans").header(header::COOKIE, cookie);
    send(app, call, "").await.status() == StatusCode::OK
}

#[tokio::test]
async fn without_settings_everyone_is_let_in() {
    let folder = tempdir().unwrap();
    let app = app(&folder, AuthSettings::default());
    assert!(is_signed_in(&app, "").await);
    let status = send(&app, request("GET", "/auth/session"), "").await;
    assert_eq!(
        text(status).await,
        r#"{"sign_in_required":false,"signed_in":false}"#
    );
    let page = send(&app, request("GET", "/auth/sign-in"), "").await;
    assert_eq!(location(&page), "/");
    assert!(!folder.path().join("session.key").exists());
}

#[tokio::test]
async fn every_route_needs_a_genuine_and_current_session() {
    let folder = tempdir().unwrap();
    let load = || settings(&[("ROOTED_PASSWORD", "correct horse")]).unwrap();
    let app = app(&folder, load());
    assert_locked_out(&app, "").await;

    let secret = load_or_create_secret(&folder.path().join("session.key")).unwrap();
    let expiry = Timestamp::now() + SignedDuration::from_hours(1);
    let session = |keys: &SessionKeys, expires_at| {
        use axum::response::IntoResponse;
        let jar = keys.sign_in_until(Method::Password, false, expires_at);
        cookies(&(jar, "").into_response())
    };
    let ours = SessionKeys::new(&secret, &load());
    let genuine = session(&ours, expiry);
    assert!(is_signed_in(&app, &genuine).await);

    let expired = session(&ours, Timestamp::now() - SignedDuration::from_secs(1));
    let other_secret = session(&SessionKeys::new(&[7; 32], &load()), expiry);
    // Keep the signature but claim a later expiry.
    let time = expiry.as_second().to_string();
    let later = (expiry.as_second() + 1).to_string();
    let altered = genuine.replace(&time, &later);
    assert_ne!(altered, genuine);
    let unsigned = format!("rooted_session={time}");
    for forged in [&expired, &other_secret, &altered, &unsigned] {
        assert_locked_out(&app, forged).await;
    }

    for path in ["/health", "/auth/session", "/auth/sign-in"] {
        let response = send(&app, request("GET", path), "").await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn password_signs_in_and_out() {
    let folder = tempdir().unwrap();
    let app = app(
        &folder,
        settings(&[("ROOTED_PASSWORD", "correct horse")]).unwrap(),
    );

    let wrong = enter_password(&app, "wrong", "/").await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(cookies(&wrong), "");

    let right = enter_password(&app, "correct horse", "/path?path=/scan").await;
    assert_eq!(location(&right), "/path?path=/scan");
    let set_cookie = right.headers()[header::SET_COOKIE].to_str().unwrap();
    for attribute in ["HttpOnly", "SameSite=Lax", "Secure", "Path=/", "Max-Age="] {
        assert!(set_cookie.contains(attribute), "{set_cookie}");
    }
    assert!(is_signed_in(&app, &cookies(&right)).await);

    let sign_out = request("POST", "/auth/sign-out").header(header::COOKIE, cookies(&right));
    let response = send(&app, sign_out, "").await;
    assert_eq!(cookies(&response), "rooted_session=");
    assert!(
        response.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
}

#[tokio::test]
async fn cookies_work_without_https() {
    let folder = tempdir().unwrap();
    let app = app(&folder, settings(&[("ROOTED_PASSWORD", "pw")]).unwrap());
    let request = Request::builder()
        .method("POST")
        .uri("/auth/sign-in")
        .header(header::HOST, "nas:3000")
        .header(header::ORIGIN, "http://nas:3000")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    let response = send(&app, request, "password=pw").await;
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(!cookie.contains("Secure"), "{cookie}");
}

#[tokio::test]
async fn changing_the_settings_signs_people_out() {
    let folder = tempdir().unwrap();
    let load = |password| settings(&[("ROOTED_PASSWORD", password)]).unwrap();
    let session = cookies(&enter_password(&app(&folder, load("one")), "one", "/").await);
    assert!(is_signed_in(&app(&folder, load("one")), &session).await);
    assert!(!is_signed_in(&app(&folder, load("two")), &session).await);
}

#[tokio::test]
async fn changes_from_other_sites_are_refused() {
    let folder = tempdir().unwrap();
    // Also when sign-in is off, where nothing else would stop them.
    let app = app(&folder, AuthSettings::default());
    let cases = [
        (&[("origin", "https://evil.test")][..], false),
        (&[("origin", "https://rooted.test.evil.test")], false),
        (&[("origin", "null")], false),
        (&[("sec-fetch-site", "cross-site")], false),
        (&[("sec-fetch-site", "same-site")], false),
        (
            &[("sec-fetch-site", "cross-site"), ("origin", PUBLIC_URL)],
            false,
        ),
        (&[("origin", PUBLIC_URL)], true),
        (
            &[("sec-fetch-site", "same-origin"), ("origin", PUBLIC_URL)],
            true,
        ),
        (&[], true),
    ];
    for path in ["/api/scans/99/cancel", "/auth/sign-out"] {
        for (headers, allowed) in cases {
            let mut post = request("POST", path);
            for (name, value) in headers {
                post = post.header(*name, *value);
            }
            let status = send(&app, post, "").await.status();
            assert_eq!(
                status != StatusCode::FORBIDDEN,
                allowed,
                "{path} {headers:?}"
            );
        }
    }
}

#[test]
fn only_local_pages_are_continued_to() {
    for local in ["/", "/path?path=/scan/a%20b&x=1", "/overview#top"] {
        assert_eq!(local_path(Some(local)), local);
    }
    let elsewhere = [
        "https://evil.test/",
        "//evil.test",
        "/\\evil.test",
        "\\\\evil.test",
        "/\t/evil.test",
        "/.//evil.test",
        "javascript:alert(1)",
        "http://rooted.invalid.evil.test/",
        "/auth/sign-in",
        "",
    ];
    for next in elsewhere {
        assert_eq!(local_path(Some(next)), "/", "{next}");
    }
    assert_eq!(local_path(None), "/");
}

#[test]
fn incomplete_settings_are_refused() {
    let complete = [
        ("ROOTED_PUBLIC_URL", PUBLIC_URL),
        ("ROOTED_OIDC_ISSUER", "https://id.test"),
        ("ROOTED_OIDC_CLIENT_ID", "rooted"),
        ("ROOTED_OIDC_CLIENT_SECRET", "secret"),
    ];
    assert!(settings(&complete).unwrap().oidc.is_some());
    for missing in 0..complete.len() {
        let mut entries = complete.to_vec();
        entries.remove(missing);
        assert!(
            settings(&entries).is_err(),
            "without {:?}",
            complete[missing].0
        );
    }
    for broken in [
        ("ROOTED_PASSWORD", ""),
        ("ROOTED_PASSWORD_FILE", "/missing"),
        ("ROOTED_OIDC_ALLOWED_EMAILS", ""),
        ("ROOTED_OIDC_ALLOWED_EMAILS", " , "),
        ("ROOTED_OIDC_ALLOWED_GROUPS", ""),
    ] {
        let entries = [&complete[..], &[broken]].concat();
        assert!(settings(&entries).is_err(), "{broken:?}");
    }
    assert!(settings(&[("ROOTED_OIDC_ALLOWED_EMAILS", "a@b.test")]).is_err());
    assert!(settings(&[("ROOTED_PUBLIC_URL", "https://rooted.test/sub")]).is_err());
}

#[test]
fn secrets_can_come_from_files() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("password");
    std::fs::write(&path, "from file\n").unwrap();
    let path = path.to_str().unwrap();
    let from_file = ("ROOTED_PASSWORD_FILE", path);
    assert_eq!(
        settings(&[from_file]).unwrap().password.unwrap(),
        "from file"
    );
    assert!(settings(&[from_file, ("ROOTED_PASSWORD", "both")]).is_err());
}

#[cfg(unix)]
#[test]
fn the_signing_secret_is_private_and_kept() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempdir().unwrap();
    let path = folder.path().join("session.key");
    let secret = load_or_create_secret(&path).unwrap();
    assert_eq!(load_or_create_secret(&path).unwrap(), secret);
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    std::fs::write(&path, "short").unwrap();
    assert!(load_or_create_secret(&path).is_err());
}

/// What the test provider says, which tests change to make it lie.
#[derive(Clone)]
struct Answers {
    issuer: Option<String>,
    audience: String,
    nonce: Option<String>,
    expires_in: SignedDuration,
    signing_key: [u8; 32],
    email_verified: bool,
    groups: Vec<String>,
    /// Leave details out of the ID token, as Authelia does.
    details_in_user_info: bool,
    user_info_subject: String,
}

const PROVIDER_KEY: [u8; 32] = [1; 32];

impl Default for Answers {
    fn default() -> Self {
        Self {
            issuer: None,
            audience: "rooted".into(),
            nonce: None,
            expires_in: SignedDuration::from_mins(5),
            signing_key: PROVIDER_KEY,
            email_verified: true,
            groups: vec!["family".into()],
            details_in_user_info: false,
            user_info_subject: "ann".into(),
        }
    }
}

struct Provider {
    issuer: String,
    answers: Mutex<Answers>,
    /// The nonce and PKCE challenge from the authorization request.
    asked: Mutex<(String, String)>,
}

fn signing_key(bytes: &[u8; 32]) -> CoreEdDsaPrivateSigningKey {
    let pem = SigningKey::from_bytes(bytes)
        .to_pkcs8_pem(LineEnding::LF)
        .unwrap();
    let id = JsonWebKeyId::new("key".into());
    CoreEdDsaPrivateSigningKey::from_ed25519_pem(&pem, Some(id)).unwrap()
}

impl Provider {
    async fn start() -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let provider = Arc::new(Self {
            issuer: format!("http://{}", listener.local_addr().unwrap()),
            answers: Mutex::default(),
            asked: Mutex::default(),
        });
        let router = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/keys", get(keys))
            .route("/token", post(token))
            .route("/user-info", get(user_info))
            .with_state(Arc::clone(&provider));
        tokio::spawn(async move { axum::serve(listener, router).await });
        provider
    }

    fn settings(&self, extra: &[(&str, &str)]) -> AuthSettings {
        let base = [
            ("ROOTED_PUBLIC_URL", PUBLIC_URL),
            ("ROOTED_OIDC_ISSUER", &self.issuer),
            ("ROOTED_OIDC_CLIENT_ID", "rooted"),
            ("ROOTED_OIDC_CLIENT_SECRET", "secret"),
        ];
        settings(&[&base, extra].concat()).unwrap()
    }
}

async fn discovery(State(provider): State<Arc<Provider>>) -> Json<Value> {
    let issuer = &provider.issuer;
    Json(json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/authorize"),
        "token_endpoint": format!("{issuer}/token"),
        "userinfo_endpoint": format!("{issuer}/user-info"),
        "jwks_uri": format!("{issuer}/keys"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "scopes_supported": ["openid", "email", "groups"],
        "id_token_signing_alg_values_supported": ["EdDSA"],
    }))
}

async fn keys() -> Json<CoreJsonWebKeySet> {
    let key = signing_key(&PROVIDER_KEY).as_verification_key();
    Json(CoreJsonWebKeySet::new(vec![key]))
}

async fn token(
    State(provider): State<Arc<Provider>>,
    Form(form): Form<HashMap<String, String>>,
) -> Json<Value> {
    let answers = provider.answers.lock().unwrap().clone();
    let (asked_nonce, challenge) = provider.asked.lock().unwrap().clone();
    let verifier = PkceCodeVerifier::new(form["code_verifier"].clone());
    let proof = PkceCodeChallenge::from_code_verifier_sha256(&verifier);
    assert_eq!(proof.as_str(), challenge);

    let mut standard = StandardClaims::new(SubjectIdentifier::new("ann".into()));
    let mut extra = ExtraClaims::default();
    if !answers.details_in_user_info {
        standard = standard
            .set_email(Some(EndUserEmail::new("Ann@home.test".into())))
            .set_email_verified(Some(answers.email_verified));
        extra.groups = answers.groups;
    }
    let claims = IdTokenClaims::new(
        IssuerUrl::new(answers.issuer.unwrap_or_else(|| provider.issuer.clone())).unwrap(),
        vec![Audience::new(answers.audience)],
        // These are chrono times, which openidconnect uses.
        (Timestamp::now() + answers.expires_in)
            .to_string()
            .parse()
            .unwrap(),
        Timestamp::now().to_string().parse().unwrap(),
        standard,
        extra,
    )
    .set_nonce(Some(Nonce::new(answers.nonce.unwrap_or(asked_nonce))));
    let id_token: IdToken<
        ExtraClaims,
        CoreGenderClaim,
        CoreJweContentEncryptionAlgorithm,
        CoreJwsSigningAlgorithm,
    > = IdToken::new(
        claims,
        &signing_key(&answers.signing_key),
        CoreJwsSigningAlgorithm::EdDsa,
        None,
        None,
    )
    .unwrap();
    Json(json!({ "access_token": "access", "token_type": "Bearer", "id_token": id_token }))
}

async fn user_info(State(provider): State<Arc<Provider>>) -> Json<Value> {
    let answers = provider.answers.lock().unwrap().clone();
    Json(json!({
        "sub": answers.user_info_subject,
        "email": "ann@home.test",
        "email_verified": answers.email_verified,
        "groups": answers.groups,
    }))
}

/// Go to the provider and come back, giving the callback's response.
async fn sign_in_with(app: &Router, provider: &Provider) -> Response {
    let (cookie, state) = go_to_provider(app, provider).await;
    come_back(app, &cookie, &state).await
}

async fn go_to_provider(app: &Router, provider: &Provider) -> (String, String) {
    let page = request("GET", "/auth/sign-in?next=%2Ftreemap");
    let response = send(app, page, "").await;
    let start = location(&response)
        .strip_prefix(PUBLIC_URL)
        .unwrap()
        .to_string();
    let response = send(app, request("GET", &start), "").await;
    let url = Url::parse(location(&response)).unwrap();
    let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(query["redirect_uri"], "https://rooted.test/auth/callback");
    assert_eq!(query["code_challenge_method"], "S256");
    *provider.asked.lock().unwrap() = (query["nonce"].clone(), query["code_challenge"].clone());
    (cookies(&response), query["state"].clone())
}

async fn come_back(app: &Router, cookie: &str, state: &str) -> Response {
    let uri = format!(
        "/auth/callback?code=code&state={}",
        urlencoding::encode(state)
    );
    send(app, request("GET", &uri).header(header::COOKIE, cookie), "").await
}

#[tokio::test]
async fn oidc_signs_in_and_returns_to_the_page() {
    let folder = tempdir().unwrap();
    let provider = Provider::start().await;
    let app = app(&folder, provider.settings(&[]));
    assert_locked_out(&app, "").await;

    let response = sign_in_with(&app, &provider).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), "/treemap");
    assert!(is_signed_in(&app, &cookies(&response)).await);

    // After signing out, the provider must not sign the person straight back in.
    let page = send(&app, request("GET", "/auth/sign-in?signed_out=1"), "").await;
    assert_eq!(page.status(), StatusCode::OK);
    assert!(
        text(page)
            .await
            .contains("https://rooted.test/auth/oidc?next=%2F")
    );
}

#[tokio::test]
async fn both_ways_are_offered_when_both_are_set() {
    let folder = tempdir().unwrap();
    let provider = Provider::start().await;
    let app = app(&folder, provider.settings(&[("ROOTED_PASSWORD", "pw")]));
    let page = text(send(&app, request("GET", "/auth/sign-in"), "").await).await;
    assert!(page.contains("/auth/oidc") && page.contains("type=\"password\""));
}

#[tokio::test]
async fn untrustworthy_id_tokens_are_refused() {
    let folder = tempdir().unwrap();
    let provider = Provider::start().await;
    let app = app(&folder, provider.settings(&[]));
    let lies: [(&str, Answers); 5] = [
        (
            "issuer",
            Answers {
                issuer: Some("https://evil.test".into()),
                ..Answers::default()
            },
        ),
        (
            "audience",
            Answers {
                audience: "another-app".into(),
                ..Answers::default()
            },
        ),
        (
            "nonce",
            Answers {
                nonce: Some("replayed".into()),
                ..Answers::default()
            },
        ),
        (
            "expiry",
            Answers {
                expires_in: SignedDuration::from_mins(-5),
                ..Answers::default()
            },
        ),
        (
            "signature",
            Answers {
                signing_key: [2; 32],
                ..Answers::default()
            },
        ),
    ];
    for (name, answers) in lies {
        *provider.answers.lock().unwrap() = answers;
        let response = sign_in_with(&app, &provider).await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY, "{name}");
        assert_eq!(cookies(&response), "", "{name}");
    }
    // The same steps work once the provider is honest, so the refusals were for the lies.
    *provider.answers.lock().unwrap() = Answers::default();
    assert_eq!(
        sign_in_with(&app, &provider).await.status(),
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn state_must_match_the_browser_that_started() {
    let folder = tempdir().unwrap();
    let provider = Provider::start().await;
    let app = app(&folder, provider.settings(&[]));
    let (cookie, state) = go_to_provider(&app, &provider).await;
    let (_, other_state) = go_to_provider(&app, &provider).await;

    // The same start as the real one, so that it selects the same cookie.
    let similar = format!("{}{}", &state[..state.len() - 1], "!");
    for (cookie, state) in [
        (cookie.as_str(), other_state.as_str()),
        (&cookie, &similar),
        (&cookie, ""),
        ("", &state),
    ] {
        let response = come_back(&app, cookie, state).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{state}");
        assert_eq!(cookies(&response), "");
    }
}

#[tokio::test]
async fn only_allowed_people_get_in() {
    let provider = Provider::start().await;
    let email = |value| ("ROOTED_OIDC_ALLOWED_EMAILS", value);
    let group = |value| ("ROOTED_OIDC_ALLOWED_GROUPS", value);
    let unverified = Answers {
        email_verified: false,
        ..Answers::default()
    };
    let separate = Answers {
        details_in_user_info: true,
        ..Answers::default()
    };
    let somebody_else = Answers {
        user_info_subject: "bob".into(),
        ..separate.clone()
    };
    let (ok, forbidden) = (StatusCode::SEE_OTHER, StatusCode::FORBIDDEN);
    let cases = [
        (
            vec![email("bob@home.test, ANN@home.test")],
            Answers::default(),
            ok,
        ),
        (vec![email("bob@home.test")], Answers::default(), forbidden),
        (vec![email("ann@home.test")], unverified, forbidden),
        (vec![group("admins,family")], Answers::default(), ok),
        (vec![group("admins")], Answers::default(), forbidden),
        (
            vec![email("ann@home.test"), group("admins")],
            Answers::default(),
            forbidden,
        ),
        (vec![email("ann@home.test"), group("family")], separate, ok),
        (
            vec![email("ann@home.test")],
            somebody_else,
            StatusCode::BAD_GATEWAY,
        ),
    ];
    for (limits, answers, expected) in cases {
        let folder = tempdir().unwrap();
        let app = app(&folder, provider.settings(&limits));
        *provider.answers.lock().unwrap() = answers;
        let response = sign_in_with(&app, &provider).await;
        assert_eq!(response.status(), expected, "{limits:?}");
        assert_eq!(
            cookies(&response).contains("rooted_session"),
            expected == ok
        );
    }
}

#[tokio::test]
async fn a_provider_that_is_down_only_stops_signing_in() {
    let folder = tempdir().unwrap();
    let unused = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", unused.local_addr().unwrap());
    drop(unused);
    let entries = [
        ("ROOTED_PUBLIC_URL", PUBLIC_URL),
        ("ROOTED_OIDC_ISSUER", &issuer),
        ("ROOTED_OIDC_CLIENT_ID", "rooted"),
        ("ROOTED_OIDC_CLIENT_SECRET", "secret"),
    ];
    let app = app(&folder, settings(&entries).unwrap());
    let health = send(&app, request("GET", "/health"), "").await;
    assert_eq!(health.status(), StatusCode::OK);
    let start = send(&app, request("GET", "/auth/oidc"), "").await;
    assert_eq!(start.status(), StatusCode::BAD_GATEWAY);
}

#[test]
fn the_secret_sits_beside_the_database() {
    let path = super::secret_path(Path::new("/data/rooted.db")).unwrap();
    assert_eq!(path, Path::new("/data/session.key"));
}

/// `url` 2.5.8 overflowed the stack on this, which let anyone stop the server.
#[test]
fn deeply_nested_blob_urls_are_not_followed() {
    let next = "blob:".repeat(300_000);
    assert_eq!(local_path(Some(&next)), "/");
}
