//! Single sign-on with an OpenID Connect provider (upstream's OIDC authentication, Bazarr's
//! `auth.oidc_*`): the authorization code flow with PKCE. The visitor is sent to the provider
//! with a state, a nonce and a code challenge kept here; the provider sends them back with a
//! code, which is exchanged for an ID token at the provider's token endpoint. The ID token's
//! signature is checked against the provider's published keys, then its issuer, audience,
//! lifetime and nonce. Who may sign in is decided by the verified email address and the
//! subject, and the person signs in as the user linked to that subject, or the user with that
//! verified email address.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use aws_lc_rs::signature::{self as sig, RsaPublicKeyComponents, UnparsedPublicKey};
use data_encoding::BASE64URL_NOPAD;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use mediarr_http::{HttpClient, ReadAllowlist, Request};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::auth::{ClientInfo, NewUser, SignedIn, username_key};
use crate::crypto;
use crate::entity::user;
use crate::error::{Error, Result};
use crate::model::UserType;
use crate::service::Users;
use crate::settings::{AuthSecrets, AuthSettings};

/// Where the provider sends people back to, under the application URL.
pub const CALLBACK_PATH: &str = "/api/v1/auth/oidc/callback";
/// How long a visitor has to finish at the provider.
const LOGIN_LIFETIME: Duration = Duration::from_secs(600);
/// How long the provider's configuration and keys are kept before being asked for again.
const PROVIDER_LIFETIME: Duration = Duration::from_secs(300);
const MAX_PENDING: usize = 1024;
const TIMEOUT: Duration = Duration::from_secs(10);
/// How far apart this machine's clock and the provider's may be.
const LEEWAY: i64 = 60;

/// A sign-in under way at the provider.
#[derive(Debug)]
pub(crate) struct PendingLogin {
    nonce: String,
    verifier: String,
    return_to: String,
    remember: bool,
    fingerprint: String,
    at: Instant,
}

/// The provider's configuration and signing keys, as last read.
#[derive(Debug, Clone)]
struct Provider {
    issuer: String,
    metadata: Value,
    jwks: Value,
    at: Instant,
}

/// What single sign-on keeps between the start of a sign-in and its end.
#[derive(Debug, Default)]
pub(crate) struct OidcState {
    pending: Mutex<HashMap<String, PendingLogin>>,
    provider: Mutex<Option<Provider>>,
}

/// Where to send the visitor to start signing in, and the state to bind to their browser.
#[derive(Debug, Clone)]
pub struct OidcStart {
    pub url: String,
    pub state: String,
}

/// What the provider sent the visitor back with.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OidcCallback {
    #[param(value_type = String, required = false)]
    pub code: Option<String>,
    #[param(value_type = String, required = false)]
    pub state: Option<String>,
    /// The issuer, for providers that name it (RFC 9207).
    #[param(value_type = String, required = false)]
    pub iss: Option<String>,
    #[param(value_type = String, required = false)]
    pub error: Option<String>,
    #[param(value_type = String, required = false)]
    pub error_description: Option<String>,
}

/// Single sign-on as the settings have it.
#[derive(Clone)]
struct Config {
    issuer: String,
    client_id: String,
    secret: String,
    scopes: Vec<String>,
    redirect: String,
    allowed: Vec<String>,
    create: bool,
    default_permissions: i64,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("redirect", &self.redirect)
            .finish_non_exhaustive()
    }
}

impl Config {
    /// Changes whenever a setting that a sign-in under way depends on changes.
    fn fingerprint(&self) -> String {
        crypto::digest(&format!(
            "{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
            self.issuer,
            self.client_id,
            crypto::digest(&self.secret),
            self.redirect,
            self.scopes.join(" ")
        ))
    }
}

fn https_url(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|u| {
        u.scheme() == "https" && u.host_str().is_some() && u.username().is_empty() && u.password().is_none()
    })
}

/// A path inside Mediarr to go back to after signing in; anything else is the start page.
pub fn return_path(value: &str) -> String {
    let fine = value.starts_with('/')
        && !value.starts_with("//")
        && !value.contains('\\')
        && !value.chars().any(char::is_control)
        && !value.starts_with("/api/")
        && value.len() <= 2000;
    if fine { value.to_string() } else { "/".to_string() }
}

/// A client scoped to the host a provider URL names. In safe mode only that host is contacted,
/// and only for the GETs that read its metadata, keys and profile and the POST that exchanges
/// the code. The token, key and profile endpoints may sit on different hosts, so each call
/// makes its own; outside safe mode the client is an ordinary one.
fn service_client(http: &HttpClient, url: &str) -> std::result::Result<HttpClient, String> {
    let origin = url::Url::parse(url)
        .ok()
        .map(|u| u.origin().ascii_serialization())
        .filter(|origin| origin != "null")
        .ok_or_else(|| format!("{url} is not a usable address"))?;
    http.for_service(
        "single sign-on",
        &origin,
        ReadAllowlist::builder("single sign-on").get("read", ".*").post_auth("sign in", ".*").build(),
    )
    .map_err(|e| e.to_string())
}

async fn get_json(http: &HttpClient, url: &str, bearer: Option<&str>) -> std::result::Result<Value, String> {
    if !https_url(url) {
        return Err(format!("{url} is not an https:// address"));
    }
    let http = service_client(http, url)?;
    let mut request = Request::get(url)
        .and_then(|r| r.header("Accept", "application/json"))
        .map_err(|e| e.to_string())?
        .timeout(TIMEOUT)
        .without_redirects();
    if let Some(token) = bearer {
        request = request.header("Authorization", &format!("Bearer {token}")).map_err(|e| e.to_string())?;
    }
    let response = http.execute(request).await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("{url} answered {}", response.status()));
    }
    let value: Value = response.json().await.map_err(|e| format!("{url} did not answer JSON: {e}"))?;
    if !value.is_object() {
        return Err(format!("{url} did not answer a JSON object"));
    }
    Ok(value)
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn strings(value: &Value, key: &str) -> Option<Vec<String>> {
    value
        .get(key)?
        .as_array()
        .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
}

/// Why an ID token was not taken.
#[derive(Debug)]
enum TokenError {
    /// None of the provider's keys fits the token: the keys may have changed since they were
    /// read.
    NoKey,
    Invalid(String),
}

fn decode(part: &str) -> std::result::Result<Vec<u8>, TokenError> {
    BASE64URL_NOPAD
        .decode(part.trim_end_matches('=').as_bytes())
        .map_err(|_| TokenError::Invalid("the ID token is not base64url".into()))
}

/// Whether `signature` of `message` is made by `key` with `alg`.
fn verify_with(alg: &str, key: &Value, message: &[u8], signature: &[u8]) -> bool {
    let field = |name: &str| {
        text(key, name).and_then(|v| BASE64URL_NOPAD.decode(v.trim_end_matches('=').as_bytes()).ok())
    };
    match alg {
        "RS256" | "RS384" | "RS512" | "PS256" | "PS384" | "PS512" => {
            let (Some(n), Some(e)) = (field("n"), field("e")) else { return false };
            let params = match alg {
                "RS256" => &sig::RSA_PKCS1_2048_8192_SHA256,
                "RS384" => &sig::RSA_PKCS1_2048_8192_SHA384,
                "RS512" => &sig::RSA_PKCS1_2048_8192_SHA512,
                "PS256" => &sig::RSA_PSS_2048_8192_SHA256,
                "PS384" => &sig::RSA_PSS_2048_8192_SHA384,
                _ => &sig::RSA_PSS_2048_8192_SHA512,
            };
            RsaPublicKeyComponents { n: &n[..], e: &e[..] }.verify(params, message, signature).is_ok()
        }
        "ES256" | "ES384" | "ES512" => {
            let (algorithm, curve): (&'static dyn sig::VerificationAlgorithm, &str) = match alg {
                "ES256" => (&sig::ECDSA_P256_SHA256_FIXED, "P-256"),
                "ES384" => (&sig::ECDSA_P384_SHA384_FIXED, "P-384"),
                _ => (&sig::ECDSA_P521_SHA512_FIXED, "P-521"),
            };
            if text(key, "crv") != Some(curve) {
                return false;
            }
            let (Some(x), Some(y)) = (field("x"), field("y")) else { return false };
            let mut point = Vec::with_capacity(1 + x.len() + y.len());
            point.push(0x04);
            point.extend_from_slice(&x);
            point.extend_from_slice(&y);
            UnparsedPublicKey::new(algorithm, point).verify(message, signature).is_ok()
        }
        _ => false,
    }
}

/// The claims of an ID token whose signature, issuer, audience, lifetime and nonce hold.
fn validate_id_token(
    token: &str,
    config: &Config,
    nonce: &str,
    provider: &Provider,
) -> std::result::Result<Value, TokenError> {
    let parts: Vec<&str> = token.split('.').collect();
    let [header, payload, signature] = parts[..] else {
        return Err(TokenError::Invalid("the ID token is not a signed JWT".into()));
    };
    let header_json: Value = serde_json::from_slice(&decode(header)?)
        .map_err(|_| TokenError::Invalid("the ID token's header is not JSON".into()))?;
    let alg = text(&header_json, "alg").unwrap_or_default().to_string();
    let supported = strings(&provider.metadata, "id_token_signing_alg_values_supported")
        .unwrap_or_else(|| vec!["RS256".to_string()]);
    // Asymmetric algorithms only: a token signed with a shared secret or not at all is refused.
    let asymmetric = ["RS256", "RS384", "RS512", "PS256", "PS384", "PS512", "ES256", "ES384", "ES512"];
    if !asymmetric.contains(&alg.as_str()) || !supported.contains(&alg) {
        return Err(TokenError::Invalid(format!("the ID token is signed with {alg}, which is not taken")));
    }
    let kid = text(&header_json, "kid");
    let kty = if alg.starts_with('E') { "EC" } else { "RSA" };
    let keys: Vec<&Value> = provider
        .jwks
        .get("keys")
        .and_then(Value::as_array)
        .map(|keys| {
            keys.iter()
                .filter(|key| text(key, "kty") == Some(kty))
                .filter(|key| text(key, "use").is_none_or(|u| u == "sig"))
                .filter(|key| strings(key, "key_ops").is_none_or(|ops| ops.iter().any(|o| o == "verify")))
                .filter(|key| text(key, "alg").is_none_or(|a| a == alg))
                .filter(|key| kid.is_none_or(|kid| text(key, "kid") == Some(kid)))
                .collect()
        })
        .unwrap_or_default();
    if keys.is_empty() {
        return Err(TokenError::NoKey);
    }
    let message = format!("{header}.{payload}");
    let signature = decode(signature)?;
    if !keys.iter().any(|key| verify_with(&alg, key, message.as_bytes(), &signature)) {
        return Err(TokenError::Invalid("the ID token's signature does not hold".into()));
    }
    let claims: Value = serde_json::from_slice(&decode(payload)?)
        .map_err(|_| TokenError::Invalid("the ID token's claims are not JSON".into()))?;
    if text(&claims, "iss") != Some(provider.issuer.as_str()) {
        return Err(TokenError::Invalid("the ID token is from another issuer".into()));
    }
    let audiences: Vec<String> = match claims.get("aud") {
        Some(Value::String(one)) => vec![one.clone()],
        Some(Value::Array(list)) => list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    };
    if !audiences.contains(&config.client_id) {
        return Err(TokenError::Invalid("the ID token is meant for another client".into()));
    }
    let azp = text(&claims, "azp");
    if (audiences.len() > 1 && azp != Some(config.client_id.as_str()))
        || azp.is_some_and(|a| a != config.client_id)
    {
        return Err(TokenError::Invalid("the ID token was issued to another client".into()));
    }
    let now = chrono::Utc::now().timestamp();
    let exp = claims
        .get("exp")
        .and_then(Value::as_i64)
        .ok_or_else(|| TokenError::Invalid("the ID token has no expiry".into()))?;
    if exp + LEEWAY < now {
        return Err(TokenError::Invalid("the ID token has expired".into()));
    }
    let iat = claims
        .get("iat")
        .and_then(Value::as_i64)
        .ok_or_else(|| TokenError::Invalid("the ID token has no issue time".into()))?;
    if iat > now + LEEWAY {
        return Err(TokenError::Invalid("the ID token was issued in the future".into()));
    }
    if !text(&claims, "nonce").is_some_and(|n| crypto::same(n, nonce)) {
        return Err(TokenError::Invalid("the ID token's nonce does not match".into()));
    }
    if text(&claims, "sub").is_none() {
        return Err(TokenError::Invalid("the ID token names no subject".into()));
    }
    Ok(claims)
}

fn basic_credentials(client_id: &str, secret: &str) -> String {
    use data_encoding::BASE64;
    let encode = |v: &str| url::form_urlencoded::byte_serialize(v.as_bytes()).collect::<String>();
    format!("Basic {}", BASE64.encode(format!("{}:{}", encode(client_id), encode(secret)).as_bytes()))
}

impl Users {
    fn oidc_config(&self) -> std::result::Result<Config, String> {
        let settings: AuthSettings = self.auth_settings();
        if !settings.oidc_enabled() {
            return Err("single sign-on is turned off".into());
        }
        settings.check_oidc()?;
        let redirect = match settings.oidc_redirect_url.trim() {
            "" => {
                let host: mediarr_core::host::HostSettings = self.core().settings().get();
                let base = host.application_url().ok_or_else(|| {
                    "set the application URL under General, or the OIDC redirect address, first".to_string()
                })?;
                format!("{base}{CALLBACK_PATH}")
            }
            given => given.to_string(),
        };
        let secret = match settings.oidc_client_secret_file.trim() {
            "" => self.core().settings().get::<AuthSecrets>().oidc_client_secret,
            path => {
                let read = std::fs::read_to_string(path)
                    .map_err(|e| format!("the OIDC client secret file could not be read: {e}"))?;
                let read = read.trim().to_string();
                if read.is_empty() {
                    return Err("the OIDC client secret file is empty".into());
                }
                read
            }
        };
        Ok(Config {
            issuer: settings.oidc_issuer.trim().to_string(),
            client_id: settings.oidc_client_id.trim().to_string(),
            secret,
            scopes: settings.oidc_scope_list(),
            redirect,
            allowed: settings
                .oidc_allowed
                .iter()
                .map(|a| a.trim().to_string())
                .filter(|a| !a.is_empty())
                .collect(),
            create: settings.oidc_create_users,
            default_permissions: settings.default_permissions,
        })
    }

    async fn oidc_provider(&self, issuer: &str, refresh: bool) -> std::result::Result<Provider, String> {
        if !refresh {
            let cached = self.inner.oidc.provider.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(cached) = cached.filter(|p| {
                p.at.elapsed() < PROVIDER_LIFETIME
                    && p.issuer.trim_end_matches('/') == issuer.trim_end_matches('/')
            }) {
                return Ok(cached);
            }
        }
        let http = self.core().http();
        let metadata = get_json(
            http,
            &format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/')),
            None,
        )
        .await?;
        let named = text(&metadata, "issuer").unwrap_or_default().to_string();
        if named.trim_end_matches('/') != issuer.trim_end_matches('/') {
            return Err(format!("the provider names itself {named}, not {issuer}"));
        }
        for field in ["authorization_endpoint", "token_endpoint", "jwks_uri"] {
            if !text(&metadata, field).is_some_and(https_url) {
                return Err(format!("the provider's {field} is not an https:// address"));
            }
        }
        if strings(&metadata, "code_challenge_methods_supported")
            .is_some_and(|m| !m.iter().any(|m| m == "S256"))
        {
            return Err("the provider does not support PKCE with S256".into());
        }
        let jwks = get_json(http, text(&metadata, "jwks_uri").unwrap_or_default(), None).await?;
        if jwks.get("keys").and_then(Value::as_array).is_none_or(Vec::is_empty) {
            return Err("the provider publishes no signing keys".into());
        }
        let provider = Provider { issuer: named, metadata, jwks, at: Instant::now() };
        *self.inner.oidc.provider.lock().unwrap_or_else(|e| e.into_inner()) = Some(provider.clone());
        Ok(provider)
    }

    /// Whether single sign-on is set up and its provider describes itself (upstream's
    /// OidcConfigurationCheck). None when it is off.
    pub async fn oidc_problem(&self) -> Option<String> {
        let settings = self.auth_settings();
        if !settings.oidc_enabled() {
            return None;
        }
        if let Err(problem) = settings.check_oidc() {
            return Some(format!("Single sign-on is on but not set up: {problem}."));
        }
        if let Err(problem) = self.oidc_config() {
            return Some(format!("Single sign-on is on but not set up: {problem}."));
        }
        match self.oidc_provider(settings.oidc_issuer.trim(), true).await {
            Ok(_) => None,
            Err(problem) => Some(format!(
                "The OIDC configuration could not be read from {}: {problem}.",
                settings.oidc_issuer.trim()
            )),
        }
    }

    /// Starts signing in with the provider: where to send the visitor.
    pub async fn oidc_start(&self, return_to: &str, remember: bool) -> Result<OidcStart> {
        let config = self.oidc_config().map_err(Error::Forbidden)?;
        let provider = self.oidc_provider(&config.issuer, false).await.map_err(Error::Unavailable)?;
        let state = crypto::token(24)?;
        let nonce = crypto::token(24)?;
        let mut raw = [0u8; 32];
        crypto::random(&mut raw)?;
        let verifier = BASE64URL_NOPAD.encode(&raw);
        let challenge = BASE64URL_NOPAD.encode(&Sha256::digest(verifier.as_bytes()));
        let mut url = url::Url::parse(text(&provider.metadata, "authorization_endpoint").unwrap_or_default())
            .map_err(|_| {
                Error::Unavailable("the provider's authorization endpoint is not an address".into())
            })?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &config.client_id)
            .append_pair("redirect_uri", &config.redirect)
            .append_pair("scope", &config.scopes.join(" "))
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        let mut pending = self.inner.oidc.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.retain(|_, login| login.at.elapsed() < LOGIN_LIFETIME);
        if pending.len() >= MAX_PENDING {
            return Err(Error::Unavailable("too many sign-ins are under way; try again shortly".into()));
        }
        pending.insert(
            state.clone(),
            PendingLogin {
                nonce,
                verifier,
                return_to: return_path(return_to),
                remember,
                fingerprint: config.fingerprint(),
                at: Instant::now(),
            },
        );
        Ok(OidcStart { url: url.to_string(), state })
    }

    /// Finishes signing in when the provider sends the visitor back: the session, and the
    /// path inside Mediarr to go on to. `browser_state` is the state kept in the visitor's
    /// browser when they left.
    pub async fn oidc_finish(
        &self,
        callback: &OidcCallback,
        browser_state: Option<&str>,
        client: &ClientInfo,
    ) -> Result<(SignedIn, String)> {
        self.throttled(client.address)?;
        let state = callback.state.as_deref().unwrap_or_default();
        if state.is_empty() || !browser_state.is_some_and(|b| crypto::same(b, state)) {
            return Err(Error::Unauthorized(
                "the sign-in was not started in this browser; start it again".into(),
            ));
        }
        let pending = self.inner.oidc.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(state);
        let Some(pending) = pending.filter(|p| p.at.elapsed() < LOGIN_LIFETIME) else {
            return Err(Error::Unauthorized("the sign-in took too long; start it again".into()));
        };
        if let Some(error) = callback.error.as_deref() {
            let said = callback.error_description.as_deref().unwrap_or(error);
            return Err(Error::Unauthorized(format!(
                "the provider did not sign you in: {}",
                said.chars().take(200).collect::<String>()
            )));
        }
        let config = self.oidc_config().map_err(Error::Forbidden)?;
        if pending.fingerprint != config.fingerprint() {
            return Err(Error::Unauthorized("the single sign-on settings changed; start again".into()));
        }
        let mut provider = self.oidc_provider(&config.issuer, false).await.map_err(Error::Unavailable)?;
        if callback.iss.as_deref().is_some_and(|iss| iss != provider.issuer) {
            return Err(Error::Unauthorized("the answer came from another issuer".into()));
        }
        let code = callback
            .code
            .as_deref()
            .filter(|c| !c.is_empty())
            .ok_or_else(|| Error::Unauthorized("the provider sent no authorization code".into()))?;
        let (id_token, access_token) =
            self.oidc_exchange(&config, &provider, code, &pending.verifier).await?;
        let claims = match validate_id_token(&id_token, &config, &pending.nonce, &provider) {
            Ok(claims) => claims,
            Err(TokenError::NoKey) => {
                // The provider may have rotated its keys since they were read.
                provider = self.oidc_provider(&config.issuer, true).await.map_err(Error::Unavailable)?;
                validate_id_token(&id_token, &config, &pending.nonce, &provider).map_err(|e| match e {
                    TokenError::NoKey => {
                        Error::Unauthorized("no key of the provider fits the ID token".into())
                    }
                    TokenError::Invalid(why) => Error::Unauthorized(why),
                })?
            }
            Err(TokenError::Invalid(why)) => return Err(Error::Unauthorized(why)),
        };
        let subject = text(&claims, "sub").unwrap_or_default().to_string();
        let mut profile = claims.clone();
        if let (Some(endpoint), Some(access)) =
            (text(&provider.metadata, "userinfo_endpoint"), access_token.as_deref())
        {
            match get_json(self.core().http(), endpoint, Some(access)).await {
                Ok(info) if text(&info, "sub") == Some(subject.as_str()) => profile = info,
                Ok(_) => {
                    tracing::warn!("the OIDC user info names another subject; the ID token's claims are used")
                }
                Err(error) => tracing::debug!(%error, "the OIDC user info could not be read"),
            }
        }
        let verified = |value: &Value| match value.get("email_verified") {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
            _ => false,
        };
        let email = if text(&profile, "email").is_some() {
            text(&profile, "email").filter(|_| verified(&profile)).map(str::to_string)
        } else {
            text(&claims, "email").filter(|_| verified(&claims)).map(str::to_string)
        };
        let user = match self.oidc_user(&config, &provider.issuer, &subject, email.as_deref(), &profile).await
        {
            Ok(user) => user,
            Err(error) => {
                self.failed(client.address);
                tracing::warn!(subject = %subject, "single sign-on refused: {error}");
                return Err(error);
            }
        };
        self.succeeded(client.address);
        let signed = self.start_session(user, "oidc", pending.remember, client).await?;
        Ok((signed, pending.return_to))
    }

    /// The ID token, and the access token if one came, for an authorization code.
    async fn oidc_exchange(
        &self,
        config: &Config,
        provider: &Provider,
        code: &str,
        verifier: &str,
    ) -> Result<(String, Option<String>)> {
        let endpoint = text(&provider.metadata, "token_endpoint").unwrap_or_default();
        let methods = strings(&provider.metadata, "token_endpoint_auth_methods_supported")
            .unwrap_or_else(|| vec!["client_secret_basic".to_string()]);
        let mut form: Vec<(&str, &str)> = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &config.redirect),
            ("code_verifier", verifier),
        ];
        let mut authorization = None;
        if config.secret.is_empty() {
            if !methods.iter().any(|m| m == "none") {
                return Err(Error::Forbidden("the provider needs the OIDC client secret".into()));
            }
            form.push(("client_id", &config.client_id));
        } else if methods.iter().any(|m| m == "client_secret_basic") {
            authorization = Some(basic_credentials(&config.client_id, &config.secret));
        } else if methods.iter().any(|m| m == "client_secret_post") {
            form.push(("client_id", &config.client_id));
            form.push(("client_secret", &config.secret));
        } else {
            return Err(Error::Forbidden(
                "the provider takes no client secret in a way Mediarr knows".into(),
            ));
        }
        let failed =
            |e: mediarr_http::Error| Error::Unavailable(format!("the token request could not be made: {e}"));
        let mut request = Request::post(endpoint)
            .and_then(|r| r.header("Accept", "application/json"))
            .map_err(failed)?
            .form(&form)
            .map_err(failed)?
            .timeout(TIMEOUT)
            .without_redirects();
        if let Some(authorization) = &authorization {
            request = request.header("Authorization", authorization).map_err(failed)?;
        }
        let client = service_client(self.core().http(), endpoint).map_err(Error::Unavailable)?;
        let response = client.execute(request).await.map_err(|e| {
            Error::Unavailable(format!("the provider's token endpoint could not be reached: {e}"))
        })?;
        let status = response.status();
        let body: Value = response.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let said = text(&body, "error_description")
                .or_else(|| text(&body, "error"))
                .unwrap_or("no reason given");
            return Err(Error::Unauthorized(format!(
                "the provider did not exchange the code ({status}): {}",
                said.chars().take(200).collect::<String>()
            )));
        }
        let id_token = text(&body, "id_token")
            .ok_or_else(|| Error::Unauthorized("the provider sent no ID token".into()))?
            .to_string();
        Ok((id_token, text(&body, "access_token").map(str::to_string)))
    }

    /// The user the person signs in as: the one linked to their subject, else the one with
    /// their verified email address, else a new one where the settings allow.
    async fn oidc_user(
        &self,
        config: &Config,
        issuer: &str,
        subject: &str,
        email: Option<&str>,
        profile: &Value,
    ) -> Result<user::Model> {
        let link = format!("{issuer} {subject}");
        let identifiers: Vec<&str> = email.into_iter().chain(std::iter::once(subject)).collect();
        let listed = config
            .allowed
            .iter()
            .any(|allowed| identifiers.iter().any(|id| id.eq_ignore_ascii_case(allowed)));
        if !config.allowed.is_empty() && !listed {
            return Err(Error::Forbidden(format!("{} may not sign in here", email.unwrap_or(subject))));
        }
        if let Some(row) =
            user::Entity::find().filter(user::Column::OidcSubject.eq(link.clone())).one(self.conn()).await?
        {
            return Self::usable(row);
        }
        if let Some(email) = email
            && let Some(row) = user::Entity::find()
                .filter(user::Column::EmailKey.eq(username_key(email)))
                .one(self.conn())
                .await?
        {
            if row.oidc_subject.as_deref().is_some_and(|other| other != link) {
                return Err(Error::Forbidden(format!(
                    "the user with {email} signs in with another single sign-on account"
                )));
            }
            let row = Self::usable(row)?;
            let mut active: user::ActiveModel = row.into();
            active.oidc_subject = Set(Some(link));
            return Ok(active.update(self.conn()).await?);
        }
        if !(config.create && listed) {
            return Err(Error::Unauthorized(format!(
                "{} is not a user here; ask to be let in",
                email.unwrap_or(subject)
            )));
        }
        let name = text(profile, "preferred_username")
            .or_else(|| text(profile, "nickname"))
            .or_else(|| email.and_then(|e| e.split('@').next()))
            .or_else(|| text(profile, "name"))
            .unwrap_or("user")
            .to_string();
        let row = self
            .insert_user(NewUser {
                username: name,
                email: email.map(str::to_string),
                display_name: text(profile, "name").map(str::to_string),
                avatar: text(profile, "picture").filter(|p| https_url(p)).map(str::to_string),
                user_type: UserType::Oidc,
                permissions: config.default_permissions,
                owner: false,
                ..NewUser::default()
            })
            .await?;
        let mut active: user::ActiveModel = row.into();
        active.oidc_subject = Set(Some(link));
        Ok(active.update(self.conn()).await?)
    }
}

/// Single sign-on is on but cannot work (upstream's OidcConfigurationCheck).
#[derive(Debug)]
pub(crate) struct OidcConfigurationCheck(pub Users);

#[async_trait::async_trait]
impl mediarr_core::health::HealthCheck for OidcConfigurationCheck {
    fn name(&self) -> &'static str {
        "OidcConfigurationCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["settings/auth", "settings/authSecrets", "settings/host"]
    }

    async fn check(&self) -> Vec<mediarr_core::health::HealthIssue> {
        match self.0.oidc_problem().await {
            None => Vec::new(),
            Some(problem) => {
                vec![mediarr_core::health::HealthIssue::new(mediarr_core::health::Level::Error, problem)]
            }
        }
    }
}
