//! Signing in through an OpenID Connect provider.
//!
//! This is the authorization code flow with PKCE. The `openidconnect` crate checks the ID token's
//! signature, issuer, audience, expiry and nonce. This module checks `state` and the allowed people.

use std::pin::Pin;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use axum::http::HeaderMap;
use axum_extra::extract::PrivateCookieJar;
use axum_extra::extract::cookie::{Cookie, Key, SameSite};
use jiff::{SignedDuration, Timestamp};
use openidconnect::core::{
    CoreAuthDisplay, CoreAuthPrompt, CoreAuthenticationFlow, CoreClientAuthMethod,
    CoreErrorResponseType, CoreGenderClaim, CoreJsonWebKey, CoreJweContentEncryptionAlgorithm,
    CoreJwsSigningAlgorithm, CoreProviderMetadata, CoreRevocableToken, CoreRevocationErrorResponse,
    CoreTokenIntrospectionResponse, CoreTokenType,
};
use openidconnect::url::Url;
use openidconnect::{
    AdditionalClaims, AsyncHttpClient, AuthType, AuthorizationCode, Client, ClientId, ClientSecret,
    CsrfToken, EmptyExtraTokenFields, EndpointMaybeSet, EndpointNotSet, EndpointSet, HttpRequest,
    HttpResponse, IdTokenFields, IssuerUrl, Nonce, OAuth2TokenResponse, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, Scope, StandardErrorResponse, StandardTokenResponse,
    TokenResponse, UserInfoClaims,
};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::session::cookie_seconds;
use super::settings::OidcSettings;

pub const CALLBACK_PATH: &str = "/auth/callback";

/// How long the provider may take to answer each request.
const PROVIDER_TIMEOUT: Duration = Duration::from_secs(10);
/// How long to reuse the provider's addresses and signing keys. Short, so that replaced keys are
/// noticed, but enough that a burst of visitors does not become a burst of requests.
const METADATA_LIFETIME: Duration = Duration::from_secs(60);
/// How long someone has to finish signing in at the provider.
const FLOW_LIFETIME: SignedDuration = SignedDuration::from_mins(10);

/// Claims beyond the standard ones.
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct ExtraClaims {
    #[serde(default)]
    pub groups: Vec<String>,
}

impl AdditionalClaims for ExtraClaims {}

type TokenFields = IdTokenFields<
    ExtraClaims,
    EmptyExtraTokenFields,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJwsSigningAlgorithm,
>;

type ProviderClient = Client<
    ExtraClaims,
    CoreAuthDisplay,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJsonWebKey,
    CoreAuthPrompt,
    StandardErrorResponse<CoreErrorResponseType>,
    StandardTokenResponse<TokenFields, CoreTokenType>,
    CoreTokenIntrospectionResponse,
    CoreRevocableToken,
    CoreRevocationErrorResponse,
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// Makes `openidconnect`'s requests with rooted's own version of reqwest.
///
/// The crate can use reqwest by itself, but only the version it was built for. That would be a second
/// copy, and without HTTPS unless its features are turned on as well.
struct ProviderHttp(reqwest::Client);

impl<'c> AsyncHttpClient<'c> for ProviderHttp {
    type Error = reqwest::Error;
    type Future = Pin<Box<dyn Future<Output = reqwest::Result<HttpResponse>> + Send + 'c>>;

    fn call(&'c self, request: HttpRequest) -> Self::Future {
        Box::pin(async move {
            let answer = self.0.execute(request.try_into()?).await?;
            let mut response = HttpResponse::default();
            *response.status_mut() = answer.status();
            *response.headers_mut() = answer.headers().clone();
            *response.body_mut() = answer.bytes().await?.into();
            Ok(response)
        })
    }
}

/// What has to be remembered while someone is away at the provider, in an encrypted cookie.
#[derive(Serialize, Deserialize)]
struct Flow {
    state: String,
    nonce: Nonce,
    verifier: PkceCodeVerifier,
    next: String,
    expires_at: i64,
}

/// The query that the provider sends people back with.
#[derive(Deserialize)]
pub struct Callback {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
}

/// Why someone was not signed in.
pub enum Refusal {
    /// The provider knows them, but the settings do not allow them.
    NotAllowed,
    /// The sign-in expired, was started in another browser, or was tampered with.
    StartAgain,
    /// The provider refused or could not be reached. The details are for the log only.
    Provider(anyhow::Error),
}

impl From<anyhow::Error> for Refusal {
    fn from(error: anyhow::Error) -> Self {
        Self::Provider(error)
    }
}

pub struct Oidc {
    settings: OidcSettings,
    issuer: IssuerUrl,
    redirect_url: RedirectUrl,
    /// Whether people reach rooted over HTTPS.
    pub secure: bool,
    flow_key: Key,
    http: ProviderHttp,
    metadata: Mutex<Option<(Instant, CoreProviderMetadata)>>,
}

impl Oidc {
    pub fn new(settings: OidcSettings, public_url: &Url, flow_key: Key) -> anyhow::Result<Self> {
        let redirect_url = public_url
            .join(CALLBACK_PATH)
            .context("build redirect URL")?;
        // Following redirects would let a provider point rooted at other machines on the network.
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(PROVIDER_TIMEOUT)
            .build()
            .context("set up the HTTP client")?;
        Ok(Self {
            issuer: IssuerUrl::new(settings.issuer.clone()).context("read ROOTED_OIDC_ISSUER")?,
            redirect_url: RedirectUrl::from_url(redirect_url),
            secure: public_url.scheme() == "https",
            settings,
            flow_key,
            http: ProviderHttp(http),
            metadata: Mutex::new(None),
        })
    }

    /// Start signing in: the address to send the person to, and the cookie to send with it.
    pub async fn start(&self, next: String) -> anyhow::Result<(PrivateCookieJar, Url)> {
        let metadata = self.metadata().await?;
        let supports = |scope: &str| {
            metadata
                .scopes_supported()
                .is_some_and(|scopes| scopes.iter().any(|supported| supported.as_str() == scope))
        };
        let mut scopes = Vec::new();
        if self.settings.allowed_emails.is_some() {
            scopes.push("email");
        }
        if self.settings.allowed_groups.is_some() {
            // Providers disagree on which of these includes the groups, and some reject a scope that
            // they do not know.
            scopes.extend(
                ["groups", "profile"]
                    .into_iter()
                    .filter(|scope| supports(scope)),
            );
        }

        let client = self.client(metadata);
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scopes(scopes.into_iter().map(|scope| Scope::new(scope.into())))
            .set_pkce_challenge(challenge)
            .url();
        let flow = Flow {
            state: state.secret().clone(),
            nonce,
            verifier,
            next,
            expires_at: (Timestamp::now() + FLOW_LIFETIME).as_second(),
        };
        let cookie = self.flow_cookie(&flow.state, serde_json::to_string(&flow)?, FLOW_LIFETIME);
        Ok((
            PrivateCookieJar::new(self.flow_key.clone()).add(cookie),
            url,
        ))
    }

    /// Finish signing in. Returns the page to continue to, and a cookie that clears the first one.
    pub async fn finish(
        &self,
        headers: &HeaderMap,
        callback: Callback,
    ) -> Result<(PrivateCookieJar, String), Refusal> {
        // Check `state` before anything else, so that only a browser that started here gets further.
        let state = callback.state.ok_or(Refusal::StartAgain)?;
        let flow = PrivateCookieJar::from_headers(headers, self.flow_key.clone())
            .get(&flow_cookie_name(&state))
            .and_then(|cookie| serde_json::from_str::<Flow>(cookie.value()).ok())
            .filter(|flow| bool::from(flow.state.as_bytes().ct_eq(state.as_bytes())))
            .filter(|flow| Timestamp::now().as_second() < flow.expires_at)
            .ok_or(Refusal::StartAgain)?;
        if let Some(error) = callback.error {
            return Err(anyhow!("the provider answered {error:?}").into());
        }
        let code = callback.code.ok_or(Refusal::StartAgain)?;

        let person = self.identify(code, flow.verifier, &flow.nonce).await?;
        if !person.is_allowed(&self.settings) {
            return Err(Refusal::NotAllowed);
        }
        let clear = self.flow_cookie(&state, String::new(), SignedDuration::ZERO);
        let jar = PrivateCookieJar::new(self.flow_key.clone()).add(clear);
        Ok((jar, flow.next))
    }

    /// Exchange the code for the person's verified claims.
    async fn identify(
        &self,
        code: String,
        verifier: PkceCodeVerifier,
        nonce: &Nonce,
    ) -> anyhow::Result<Person> {
        let client = self.client(self.metadata().await?);
        let tokens = client
            .exchange_code(AuthorizationCode::new(code))?
            .set_pkce_verifier(verifier)
            .request_async(&self.http)
            .await
            .context("exchange the code for tokens")?;
        let claims = tokens
            .id_token()
            .context("the provider sent no ID token")?
            .claims(&client.id_token_verifier(), nonce)
            .context("check the ID token")?;

        let mut person = Person::default();
        person.add(
            claims.email().map(|email| email.as_str()),
            claims.email_verified(),
            &claims.additional_claims().groups,
        );
        // Some providers, such as Authelia, only give these details when asked separately.
        let limited =
            self.settings.allowed_emails.is_some() || self.settings.allowed_groups.is_some();
        if limited && !person.is_allowed(&self.settings) && client.user_info_url().is_some() {
            let subject = claims.subject().clone();
            let info: UserInfoClaims<ExtraClaims, CoreGenderClaim> = client
                .user_info(tokens.access_token().clone(), Some(subject))?
                .request_async(&self.http)
                .await
                .context("ask the provider for user details")?;
            person.add(
                info.email().map(|email| email.as_str()),
                info.email_verified(),
                &info.additional_claims().groups,
            );
        }
        Ok(person)
    }

    async fn metadata(&self) -> anyhow::Result<CoreProviderMetadata> {
        let mut cached = self.metadata.lock().await;
        if let Some((fetched_at, metadata)) = &*cached
            && fetched_at.elapsed() < METADATA_LIFETIME
        {
            return Ok(metadata.clone());
        }
        let metadata = CoreProviderMetadata::discover_async(self.issuer.clone(), &self.http)
            .await
            .with_context(|| format!("discover the provider at {}", self.issuer.as_str()))?;
        if metadata.token_endpoint().is_none() {
            bail!("the provider has no token endpoint");
        }
        *cached = Some((Instant::now(), metadata.clone()));
        Ok(metadata)
    }

    fn client(&self, metadata: CoreProviderMetadata) -> ProviderClient {
        let methods = metadata.token_endpoint_auth_methods_supported();
        let only_post = methods.is_some_and(|methods| {
            methods.contains(&CoreClientAuthMethod::ClientSecretPost)
                && !methods.contains(&CoreClientAuthMethod::ClientSecretBasic)
        });
        let auth_type = if only_post {
            AuthType::RequestBody
        } else {
            AuthType::BasicAuth
        };
        Client::from_provider_metadata(
            metadata,
            ClientId::new(self.settings.client_id.clone()),
            Some(ClientSecret::new(self.settings.client_secret.clone())),
        )
        .set_redirect_uri(self.redirect_url.clone())
        .set_auth_type(auth_type)
    }

    fn flow_cookie(&self, state: &str, value: String, max_age: SignedDuration) -> Cookie<'static> {
        // Lax, not Strict, because the person comes back by a link from another site.
        Cookie::build((flow_cookie_name(state), value))
            .path(CALLBACK_PATH)
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(self.secure)
            .max_age(cookie_seconds(max_age))
            .build()
    }
}

/// Each sign-in has its own cookie, so that several tabs can sign in at once.
fn flow_cookie_name(state: &str) -> String {
    let id: String = state
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    format!("rooted_sign_in_{id}")
}

/// What the provider vouches for about someone.
#[derive(Default)]
struct Person {
    verified_emails: Vec<String>,
    groups: Vec<String>,
}

impl Person {
    fn add(&mut self, email: Option<&str>, verified: Option<bool>, groups: &[String]) {
        // Without the check, anyone could enter somebody else's address at the provider.
        if verified == Some(true) {
            self.verified_emails.extend(email.map(str::to_lowercase));
        }
        self.groups.extend_from_slice(groups);
    }

    /// Whether they are within every limit that is set.
    fn is_allowed(&self, settings: &OidcSettings) -> bool {
        let within = |allowed: &Option<Vec<String>>, actual: &[String]| {
            allowed
                .as_ref()
                .is_none_or(|allowed| actual.iter().any(|value| allowed.contains(value)))
        };
        within(&settings.allowed_emails, &self.verified_emails)
            && within(&settings.allowed_groups, &self.groups)
    }
}
