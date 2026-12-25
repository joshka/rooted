//! Signed cookies that remember who has signed in.
//!
//! Nothing is stored on the server. A cookie holds only its expiry time, signed with a key made from
//! a random secret in the data folder and the settings that let the person in. Changing the password
//! or the OIDC settings therefore signs out everyone who used them.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, bail};
use axum::http::HeaderMap;
use axum_extra::extract::cookie::{Cookie, Key, SameSite};
use axum_extra::extract::{CookieJar, SignedCookieJar};
use jiff::{SignedDuration, Timestamp};
use rand::TryRng;
use rand::rngs::SysRng;

use super::settings::AuthSettings;
use crate::time::days;

const COOKIE: &str = "rooted_session";
const SECRET_BYTES: usize = 32;

/// Ways to sign in, which have separate keys and lifetimes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Password,
    Oidc,
}

impl Method {
    /// How long a session lasts. With OIDC, signing in again usually takes no typing, so it is short
    /// enough to notice when the provider no longer allows someone.
    fn lifetime(self) -> SignedDuration {
        match self {
            Self::Password => days(30),
            Self::Oidc => days(1),
        }
    }
}

/// The signing keys, one for each configured way to sign in.
pub struct SessionKeys {
    keys: Vec<(Method, Key)>,
    /// Encrypts what has to be remembered while someone is away at the provider.
    pub flow: Key,
}

impl SessionKeys {
    pub fn new(secret: &[u8; SECRET_BYTES], settings: &AuthSettings) -> Self {
        let mut keys = Vec::new();
        if let Some(password) = &settings.password {
            keys.push((Method::Password, derive(secret, &["password", password])));
        }
        if let Some(oidc) = &settings.oidc {
            let limits = format!("{:?} {:?}", oidc.allowed_emails, oidc.allowed_groups);
            let parts = ["oidc", &oidc.issuer, &oidc.client_id, &limits];
            keys.push((Method::Oidc, derive(secret, &parts)));
        }
        Self {
            keys,
            flow: derive(secret, &["flow"]),
        }
    }

    /// Whether a request carries a session that is genuine and has not expired.
    pub fn is_signed_in(&self, headers: &HeaderMap) -> bool {
        self.keys.iter().any(|(_, key)| {
            SignedCookieJar::from_headers(headers, key.clone())
                .get(COOKIE)
                .and_then(|cookie| cookie.value().parse().ok())
                .and_then(|seconds| Timestamp::from_second(seconds).ok())
                .is_some_and(|expires_at| Timestamp::now() < expires_at)
        })
    }

    /// Cookies that sign someone in. `secure` keeps the cookie off unencrypted connections.
    pub fn sign_in(&self, method: Method, secure: bool) -> SignedCookieJar {
        self.sign_in_until(method, secure, Timestamp::now() + method.lifetime())
    }

    pub(super) fn sign_in_until(
        &self,
        method: Method,
        secure: bool,
        expires_at: Timestamp,
    ) -> SignedCookieJar {
        let (_, key) = self
            .keys
            .iter()
            .find(|(candidate, _)| *candidate == method)
            .expect("only configured methods can sign someone in");
        let max_age = expires_at - Timestamp::now();
        SignedCookieJar::new(key.clone()).add(
            Cookie::build((COOKIE, expires_at.as_second().to_string()))
                .path("/")
                .http_only(true)
                .same_site(SameSite::Lax)
                .secure(secure)
                .max_age(cookie_seconds(max_age)),
        )
    }
}

/// The cookie that replaces a session when someone signs out.
pub fn sign_out() -> CookieJar {
    CookieJar::new().add(
        Cookie::build((COOKIE, ""))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax)
            .max_age(cookie_seconds(SignedDuration::ZERO)),
    )
}

/// Convert to the duration type that cookies use.
pub fn cookie_seconds(duration: SignedDuration) -> cookie::time::Duration {
    cookie::time::Duration::seconds(duration.as_secs())
}

/// Make a key that depends on every part. Lengths are included so that parts cannot run together.
fn derive(secret: &[u8; SECRET_BYTES], parts: &[&str]) -> Key {
    let mut material = secret.to_vec();
    for part in parts {
        material.extend((part.len() as u64).to_le_bytes());
        material.extend(part.as_bytes());
    }
    Key::derive_from(&material)
}

/// Read the signing secret, or create it the first time. Deleting the file signs everyone out.
pub fn load_or_create_secret(path: &Path) -> anyhow::Result<[u8; SECRET_BYTES]> {
    match fs::read(path) {
        Ok(contents) => match contents.try_into() {
            Ok(secret) => return Ok(secret),
            Err(_) => bail!(
                "{} is damaged. Delete it to make a new one, which signs everyone out",
                path.display()
            ),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    }

    let mut secret = [0; SECRET_BYTES];
    // Straight from the operating system, not from a generator seeded by it.
    SysRng
        .try_fill_bytes(&mut secret)
        .context("get random bytes for the signing secret")?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .and_then(|mut file| file.write_all(&secret))
        .with_context(|| format!("create {}", path.display()))?;
    Ok(secret)
}
