//! Sign-in settings.
//!
//! These fail closed: a setting that is present but empty or incomplete stops startup, because
//! carrying on would leave private file names open to anyone.

use std::fs;

use anyhow::{Context, bail};
use openidconnect::url::Url;
use tracing::warn;

/// How people sign in. With neither a password nor OIDC, everyone is let in.
#[derive(Default)]
pub struct AuthSettings {
    /// Address people use to reach rooted, such as `https://rooted.example.com`.
    pub public_url: Option<Url>,
    pub password: Option<String>,
    pub oidc: Option<OidcSettings>,
}

/// An OpenID Connect provider, and who may sign in with it.
pub struct OidcSettings {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// Lower-case addresses, or `None` for no limit.
    pub allowed_emails: Option<Vec<String>>,
    /// Group names, or `None` for no limit.
    pub allowed_groups: Option<Vec<String>>,
}

impl AuthSettings {
    /// Read the settings by name, usually from the environment.
    pub fn load(lookup: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let public_url = setting(&lookup, "ROOTED_PUBLIC_URL")?
            .map(|value| parse_public_url(&value))
            .transpose()?;
        let password = secret(&lookup, "ROOTED_PASSWORD")?;

        let issuer = setting(&lookup, "ROOTED_OIDC_ISSUER")?;
        let client_id = setting(&lookup, "ROOTED_OIDC_CLIENT_ID")?;
        let client_secret = secret(&lookup, "ROOTED_OIDC_CLIENT_SECRET")?;
        let allowed_emails = list(&lookup, "ROOTED_OIDC_ALLOWED_EMAILS")?
            .map(|emails| emails.iter().map(|email| email.to_lowercase()).collect());
        let allowed_groups = list(&lookup, "ROOTED_OIDC_ALLOWED_GROUPS")?;

        let wants_oidc = issuer.is_some()
            || client_id.is_some()
            || client_secret.is_some()
            || allowed_emails.is_some()
            || allowed_groups.is_some();
        let oidc = match (issuer, client_id, client_secret) {
            _ if !wants_oidc => None,
            (Some(issuer), Some(client_id), Some(client_secret)) if public_url.is_some() => {
                let url = Url::parse(&issuer)
                    .with_context(|| format!("ROOTED_OIDC_ISSUER {issuer:?} is not a URL"))?;
                if !matches!(url.scheme(), "http" | "https") {
                    bail!("ROOTED_OIDC_ISSUER must start with https://");
                }
                if url.scheme() == "http" {
                    warn!(
                        "ROOTED_OIDC_ISSUER is not HTTPS, so others on the network could sign in"
                    );
                }
                Some(OidcSettings {
                    issuer,
                    client_id,
                    client_secret,
                    allowed_emails,
                    allowed_groups,
                })
            }
            _ => bail!(
                "signing in with OIDC needs all of ROOTED_PUBLIC_URL, ROOTED_OIDC_ISSUER, \
                 ROOTED_OIDC_CLIENT_ID and ROOTED_OIDC_CLIENT_SECRET"
            ),
        };

        Ok(Self {
            public_url,
            password,
            oidc,
        })
    }

    /// Whether people have to sign in.
    pub fn enabled(&self) -> bool {
        self.password.is_some() || self.oidc.is_some()
    }
}

fn parse_public_url(value: &str) -> anyhow::Result<Url> {
    let url =
        Url::parse(value).with_context(|| format!("ROOTED_PUBLIC_URL {value:?} is not a URL"))?;
    let only_origin = url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    if !matches!(url.scheme(), "http" | "https") || !only_origin {
        bail!("ROOTED_PUBLIC_URL must look like https://rooted.example.com, without a path");
    }
    Ok(url)
}

/// A setting that must not be empty if it is present.
fn setting(lookup: &impl Fn(&str) -> Option<String>, name: &str) -> anyhow::Result<Option<String>> {
    match lookup(name) {
        Some(value) if value.trim().is_empty() => {
            bail!("{name} is set but empty. Give it a value or remove it")
        }
        value => Ok(value),
    }
}

/// A setting that can also be read from the file named by `<name>_FILE`, for Docker secrets.
pub fn secret(
    lookup: &impl Fn(&str) -> Option<String>,
    name: &str,
) -> anyhow::Result<Option<String>> {
    let file_name = format!("{name}_FILE");
    let value = setting(lookup, name)?;
    let Some(path) = setting(lookup, &file_name)? else {
        return Ok(value);
    };
    if value.is_some() {
        bail!("set either {name} or {file_name}, not both");
    }
    let contents = fs::read_to_string(&path).with_context(|| format!("read {file_name} {path}"))?;
    let contents = contents.trim_end_matches(['\r', '\n']);
    if contents.trim().is_empty() {
        bail!("{file_name} {path} is empty");
    }
    Ok(Some(contents.into()))
}

/// A comma-separated setting with at least one entry.
fn list(
    lookup: &impl Fn(&str) -> Option<String>,
    name: &str,
) -> anyhow::Result<Option<Vec<String>>> {
    let Some(value) = setting(lookup, name)? else {
        return Ok(None);
    };
    let entries: Vec<String> = value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_string)
        .collect();
    if entries.is_empty() {
        bail!("{name} has no entries. Add some or remove it");
    }
    Ok(Some(entries))
}
