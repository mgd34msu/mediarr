//! How a provider reads from its site: through the cache, within its rate limit, and without
//! its credentials ever being written anywhere.
//!
//! A provider describes one request as an [`Ask`] and gives it to its [`Session`]. The session
//!
//! 1. answers from the cache while the cached answer is within its lifetime;
//! 2. otherwise waits for the provider's rate limit, lets the provider sign the request, and
//!    sends it through the application's one HTTP client, with the validators of the cached
//!    answer when there is one, so that an unchanged answer costs the provider almost
//!    nothing;
//! 3. keeps what came back: the body, a confirmation that the old body still holds, or the
//!    fact that the thing does not exist;
//! 4. when the provider cannot be asked (it is unreachable, it answers with an error, or its
//!    rate limit is further away than the user is willing to wait) serves the cached answer
//!    past its time and says since when it has been out of date.
//!
//! The address of an `Ask` is the cache key, with what stands for its form when it has one. A
//! key or token is added only to the request that is sent ([`Ask::secret_query`],
//! [`Ask::secret_header`]), and every message this module produces is passed through
//! [`Runtime::redact`], which blanks out the user's credentials wherever they appear.
//!
//! Every request says who is asking: `Mediarr/<version>`. A provider that asks its clients
//! for a way to reach their operator gets ` ( <contact> )` after it, where the contact is
//! what the user entered in the settings. It is never taken from anywhere else: without the
//! setting, the name and version are all that is sent, and that fact is recorded so that the
//! health page can say the provider asks for more.

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use mediarr_core::events::{Action, EventBus};
use mediarr_core::settings::SettingsStore;
use mediarr_db::Db;
use mediarr_db::sea_orm::sea_query::OnConflict;
use mediarr_db::sea_orm::{ActiveValue::Set, EntityTrait};
use mediarr_http::{HttpClient, Request, StatusCode, Url};
use sha2::{Digest, Sha256};

use crate::cache::{Class, Entry, Store};
use crate::entity::{cache, provider as provider_row};
use crate::error::{Error, Result};
use crate::limiter::{Limit, Limiter};
use crate::pending::Pending;
use crate::provider::{Capability, Provider, Refusal, capabilities};
use crate::settings::MetadataSettings;

/// The longest cache key that is kept. No provider needs an address anywhere near this.
const LONGEST_KEY: usize = 1500;
/// The largest body that is read from a provider.
const LARGEST_BODY: usize = 32 * 1024 * 1024;
/// The largest body read for a local copy: TMDB's daily lists of every title.
const LARGEST_COPY_BODY: usize = 512 * 1024 * 1024;
/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long to stay away after a 429 that does not say.
const UNSAID_RETRY: Duration = Duration::from_secs(5);
/// How long a key a provider refused is left alone before it is tried again. A provider can
/// refuse a good key by mistake, and must not stay switched off until somebody notices.
const REFUSED_KEY_REST: chrono::TimeDelta = chrono::TimeDelta::hours(1);
/// The pace of pictures. Their hosts are not the addresses the providers publish their limits
/// for: TVmaze lets anybody link to its pictures, the Cover Art Archive has no limit in force,
/// and the others name none. A page of a library asks for many at once.
const PICTURE_LIMIT: Limit = Limit::new(20, Duration::from_secs(1), "chosen here");
/// The longest a copy waits before it tries a request again, whatever the source asks.
const LONGEST_COPY_WAIT: Duration = Duration::from_secs(15 * 60);
/// The event resource that tells of a change in a provider's state.
pub const PROVIDER_EVENT: &str = "metadataProvider";

/// One question a provider wants answered: a GET, or a POST when it has a form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    url: Url,
    form: Vec<(String, String)>,
    accept: String,
    headers: Vec<(String, String)>,
    secret_query: Vec<(String, String)>,
    secret_headers: Vec<(String, String)>,
    user_headers: Vec<(String, String)>,
}

impl Ask {
    /// A request for the address made of `base` and the path segments after it. Each segment
    /// is one segment whatever it contains.
    pub fn get(base: &str, segments: &[&str]) -> Result<Self> {
        let mut url =
            Url::parse(base).map_err(|_| Error::Internal(format!("{base} is not a provider address")))?;
        url.path_segments_mut()
            .map_err(|()| Error::Internal(format!("{base} is not a provider address")))?
            .pop_if_empty()
            .extend(segments);
        Ok(Self::of(url))
    }

    /// A request for exactly this address.
    pub fn at(address: &str) -> Result<Self> {
        let url = Url::parse(address).map_err(|_| Error::invalid(format!("{address} is not an address")))?;
        Ok(Self::of(url))
    }

    fn of(url: Url) -> Self {
        Self {
            url,
            form: Vec::new(),
            accept: "application/json".to_string(),
            headers: Vec::new(),
            secret_query: Vec::new(),
            secret_headers: Vec::new(),
            user_headers: Vec::new(),
        }
    }

    pub fn query(mut self, name: &str, value: &str) -> Self {
        self.url.query_pairs_mut().append_pair(name, value);
        self
    }

    /// A field of a form that is sent as the body, for a question that is too long to be an
    /// address. What identifies the user goes into the body as well then.
    pub fn form(mut self, name: &str, value: &str) -> Self {
        self.form.push((name.to_string(), value.to_string()));
        self
    }

    /// The kind of content asked for; JSON unless said otherwise.
    pub fn accept(mut self, kind: &str) -> Self {
        self.accept = kind.to_string();
        self
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    /// A query parameter that identifies the user. It is sent and never kept.
    pub fn secret_query(mut self, name: &str, value: &str) -> Self {
        self.secret_query.push((name.to_string(), value.to_string()));
        self
    }

    /// A header that identifies the user. It is sent and never kept.
    pub fn secret_header(mut self, name: &str, value: &str) -> Self {
        self.secret_headers.push((name.to_string(), value.to_string()));
        self
    }

    /// A header that identifies a user of the provider's own (an account's access token),
    /// sent in place of any header of that name the provider's signing adds. Never kept.
    pub fn user_header(mut self, name: &str, value: &str) -> Self {
        self.user_headers.push((name.to_string(), value.to_string()));
        self
    }

    /// What the answer is kept under: the address without anything that identifies the user,
    /// and what stands for the form when there is one.
    pub fn key(&self) -> String {
        if self.form.is_empty() {
            return self.url.to_string();
        }
        let form = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(&self.form).finish();
        format!("{}#{}", self.url, hex::encode(Sha256::digest(form.as_bytes())))
    }

    fn host(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }
}

/// What a session did with the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Answers within their lifetime are served from the cache.
    Normal,
    /// Every answer is asked for again, with its validators.
    Refresh,
    /// The provider is asked outright and the cache is neither read nor fallen back on: the
    /// answer says how the provider is doing right now.
    Probe,
}

/// A body and how current it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub body: Arc<str>,
    pub fetched_at: DateTime<Utc>,
    /// Set when the body is past its lifetime and the provider could not be asked.
    pub stale_since: Option<DateTime<Utc>>,
}

/// How a provider has been doing. Kept in the database so that it outlives a restart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct State {
    pub key_rejected: bool,
    /// When the key was last refused.
    refused_at: Option<DateTime<Utc>>,
    /// The key has been used as often as it may be, and is left alone until then. It is not
    /// kept in the database.
    used_up_until: Option<Instant>,
    pub contact_missed_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// When the state was last written; successes are written at most once a minute.
    saved_at: Option<DateTime<Utc>>,
}

impl State {
    /// How long the key is still left alone because it is used up, when it is.
    fn used_up_for(&self) -> Option<Duration> {
        self.used_up_until
            .and_then(|until| until.checked_duration_since(Instant::now()))
            .filter(|rest| !rest.is_zero())
    }
}

/// One credential of a provider, as far as anyone outside the gateway may know it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CredentialStatus {
    pub name: String,
    pub label: String,
    pub required: bool,
    /// Whether the user has entered a value. The value itself is never given out.
    pub is_set: bool,
}

/// The rate limit kept for a provider.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LimitStatus {
    pub requests: u32,
    pub per_seconds: u64,
    /// Whether the provider publishes the limit or it was chosen here.
    pub source: String,
}

/// A provider with what it can do and how it is doing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub id: String,
    pub name: String,
    pub website: String,
    /// The kinds of media the provider serves.
    pub kinds: Vec<crate::needs::Kind>,
    pub capabilities: Vec<Capability>,
    /// The hosts the provider is read from.
    pub hosts: Vec<String>,
    pub credentials: Vec<CredentialStatus>,
    /// Every credential the provider requires is set.
    pub configured: bool,
    /// Configured, its key not refused, and its last answer not an error.
    pub healthy: bool,
    pub key_rejected: bool,
    /// The provider has asked us to stay away for now.
    pub rate_limited: bool,
    #[schema(required = true)]
    pub rate_limited_until: Option<DateTime<Utc>>,
    pub limit: LimitStatus,
    /// The provider asks its clients for a way to reach their operator.
    pub asks_for_contact: bool,
    #[schema(required = true)]
    pub last_success: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub last_error: Option<String>,
    #[schema(required = true)]
    pub last_error_at: Option<DateTime<Utc>>,
}

/// A provider as it runs in this process: its rate limit, its credentials and its state.
pub struct Runtime {
    pub(crate) provider: Arc<dyn Provider>,
    pub(crate) limiter: Limiter,
    /// The limit of the hosts that serve pictures.
    pub(crate) pictures: Limiter,
    state: Mutex<State>,
    /// One writer of the provider's row at a time: the one that writes last has read last.
    saving: tokio::sync::Mutex<()>,
    credentials: RwLock<BTreeMap<String, String>>,
    /// Tokens the provider was given in exchange for the credentials.
    concealed: RwLock<Vec<String>>,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime").field("provider", &self.provider.info().id).finish_non_exhaustive()
    }
}

impl Runtime {
    pub(crate) fn new(provider: Arc<dyn Provider>, row: Option<provider_row::Model>) -> Self {
        let limiter = Limiter::new(provider.info().limit);
        let mut state = State::default();
        let mut credentials = BTreeMap::new();
        if let Some(row) = row {
            if let Some(saved) = row.credentials.as_object() {
                for (name, value) in saved {
                    if let Some(value) = value.as_str().filter(|v| !v.is_empty()) {
                        credentials.insert(name.clone(), value.to_string());
                    }
                }
            }
            state = State {
                key_rejected: row.key_rejected,
                // Nothing is asked with a refused key, so the last error was the refusal.
                refused_at: row.last_error_at.filter(|_| row.key_rejected),
                used_up_until: None,
                contact_missed_at: row.contact_missed_at,
                last_success_at: row.last_success_at,
                last_error_at: row.last_error_at,
                last_error: row.last_error,
                saved_at: Some(row.updated_at),
            };
        }
        Self {
            provider,
            limiter,
            pictures: Limiter::new(PICTURE_LIMIT),
            state: Mutex::new(state),
            saving: tokio::sync::Mutex::new(()),
            credentials: RwLock::new(credentials),
            concealed: RwLock::new(Vec::new()),
        }
    }

    pub fn id(&self) -> &'static str {
        self.provider.info().id
    }

    pub(crate) fn state(&self) -> State {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(crate) fn credential(&self, name: &str) -> Option<String> {
        self.credentials.read().unwrap_or_else(|e| e.into_inner()).get(name).cloned()
    }

    pub(crate) fn credentials(&self) -> BTreeMap<String, String> {
        self.credentials.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn replace_credentials(&self, credentials: BTreeMap<String, String>) {
        *self.credentials.write().unwrap_or_else(|e| e.into_inner()) = credentials;
        self.concealed.write().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Forgets that the provider refused the credentials or that they were used up: they have
    /// just been changed.
    pub(crate) fn forgive(&self) {
        self.change(|state| {
            state.key_rejected = false;
            state.refused_at = None;
            state.used_up_until = None;
        });
    }

    /// The provider refused the key so lately that it is not tried again yet.
    pub(crate) fn key_rests(&self) -> bool {
        let state = self.state();
        let since = state.refused_at.map(|at| mediarr_db::now() - at);
        state.key_rejected && since.is_some_and(|since| since.abs() < REFUSED_KEY_REST)
    }

    /// Every credential the provider requires is set.
    pub fn configured(&self) -> bool {
        let credentials = self.credentials.read().unwrap_or_else(|e| e.into_inner());
        self.provider.info().credentials.iter().all(|c| !c.required || credentials.contains_key(c.name))
    }

    /// The provider can be asked right now, as far as is known: it has its credentials and
    /// has not refused them.
    pub fn usable(&self) -> bool {
        self.configured() && !self.state().key_rejected
    }

    /// `text` with every credential and token of this provider blanked out, and with the
    /// secret parts of every address in it removed.
    pub fn redact(&self, text: &str) -> String {
        let mut out = text.to_string();
        let mut secrets: Vec<String> =
            self.credentials.read().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        secrets.extend(self.concealed.read().unwrap_or_else(|e| e.into_inner()).iter().cloned());
        // Longest first, so that a secret that contains another is blanked out whole.
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        for secret in secrets.iter().filter(|secret| secret.len() >= 4) {
            out = out.replace(secret.as_str(), "REDACTED");
            let encoded: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
            if encoded != *secret {
                out = out.replace(&encoded, "REDACTED");
            }
        }
        scrub_addresses(&out)
    }

    pub(crate) fn status(&self) -> ProviderStatus {
        let info = self.provider.info();
        let state = self.state();
        let credentials = self.credentials.read().unwrap_or_else(|e| e.into_inner());
        let held = self.limiter.held_for().max(state.used_up_for());
        let configured = info.credentials.iter().all(|c| !c.required || credentials.contains_key(c.name));
        let failing = match (state.last_error_at, state.last_success_at) {
            (Some(error), Some(success)) => error > success,
            (Some(_), None) => true,
            (None, _) => false,
        };
        ProviderStatus {
            id: info.id.to_string(),
            name: info.name.to_string(),
            website: info.website.to_string(),
            kinds: info.kinds.to_vec(),
            capabilities: capabilities(self.provider.as_ref()),
            hosts: info.hosts.iter().map(|host| host.name.to_string()).collect(),
            credentials: info
                .credentials
                .iter()
                .map(|c| CredentialStatus {
                    name: c.name.to_string(),
                    label: c.label.to_string(),
                    required: c.required,
                    is_set: credentials.contains_key(c.name),
                })
                .collect(),
            configured,
            healthy: configured && !state.key_rejected && !failing,
            key_rejected: state.key_rejected,
            rate_limited: held.is_some(),
            rate_limited_until: held
                .and_then(|d| chrono::Duration::from_std(d).ok())
                .map(|d| mediarr_db::now() + d),
            limit: LimitStatus {
                requests: info.limit.requests,
                per_seconds: info.limit.per.as_secs(),
                source: info.limit.source.to_string(),
            },
            asks_for_contact: info.asks_for_contact,
            last_success: state.last_success_at,
            last_error: if failing { state.last_error.clone() } else { None },
            last_error_at: state.last_error_at,
        }
    }
}

/// Removes the secret parts of every address found in `text`.
fn scrub_addresses(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, word) in text.split(' ').enumerate() {
        if index > 0 {
            out.push(' ');
        }
        let Some(start) = word.find("http://").or_else(|| word.find("https://")) else {
            out.push_str(word);
            continue;
        };
        let (head, rest) = word.split_at(start);
        let end = rest.trim_end_matches([')', ']', '}', ',', '.', ':', ';', '"', '\'']).len();
        let (address, tail) = rest.split_at(end);
        out.push_str(head);
        match Url::parse(address) {
            Ok(url) => out.push_str(&mediarr_http::audit::redact(&url)),
            Err(_) => out.push_str(address),
        }
        out.push_str(tail);
    }
    out
}

/// What every session shares.
#[derive(Debug)]
pub(crate) struct Shared {
    pub http: HttpClient,
    pub db: Db,
    pub store: Store,
    pub events: EventBus,
    pub settings: SettingsStore,
    /// The local copies of sources, asked before the cache and the source.
    pub copies: Arc<crate::mirror::Copies>,
    /// The questions on their way to a provider.
    pub asking: Asking,
}

/// What became of the questions that are on their way, for those who ask the same.
pub(crate) type Asking = Pending<std::result::Result<Fetched, Unanswered>>;

impl Shared {
    /// The name every request goes out under, for a provider that does or does not ask for a
    /// contact. The contact is the user's setting and nothing else.
    pub(crate) fn user_agent(&self, runtime: &Runtime) -> (String, bool) {
        let name = concat!("Mediarr/", env!("CARGO_PKG_VERSION"));
        if !runtime.provider.info().asks_for_contact {
            return (name.to_string(), false);
        }
        let contact = self.settings.get::<MetadataSettings>().contact;
        if contact.trim().is_empty() {
            (name.to_string(), true)
        } else {
            (format!("{name} ( {} )", contact.trim()), false)
        }
    }

    /// Writes the provider's state and tells subscribers when `announce` is set.
    pub(crate) async fn save(&self, runtime: &Runtime, announce: bool) {
        let turn = runtime.saving.lock().await;
        let now = mediarr_db::now();
        let state = runtime.change(|state| {
            state.saved_at = Some(now);
            state.clone()
        });
        let credentials: serde_json::Map<String, serde_json::Value> = runtime
            .credentials()
            .into_iter()
            .map(|(name, value)| (name, serde_json::Value::String(value)))
            .collect();
        let row = provider_row::ActiveModel {
            id: Set(runtime.id().to_string()),
            credentials: Set(serde_json::Value::Object(credentials)),
            key_rejected: Set(state.key_rejected),
            contact_missed_at: Set(state.contact_missed_at),
            last_success_at: Set(state.last_success_at),
            last_error_at: Set(state.last_error_at),
            last_error: Set(state.last_error),
            updated_at: Set(now),
        };
        let written = provider_row::Entity::insert(row)
            .on_conflict(
                OnConflict::column(provider_row::Column::Id)
                    .update_columns([
                        provider_row::Column::Credentials,
                        provider_row::Column::KeyRejected,
                        provider_row::Column::ContactMissedAt,
                        provider_row::Column::LastSuccessAt,
                        provider_row::Column::LastErrorAt,
                        provider_row::Column::LastError,
                        provider_row::Column::UpdatedAt,
                    ])
                    .to_owned(),
            )
            .exec(self.db.conn())
            .await;
        if let Err(error) = written {
            tracing::warn!(provider = runtime.id(), %error, "the state of a metadata provider could not be saved");
        }
        drop(turn);
        if announce {
            self.events.publish(PROVIDER_EVENT, Action::Updated, None, &runtime.status());
        }
    }

    async fn succeeded(&self, runtime: &Runtime) {
        let now = mediarr_db::now();
        let (was_failing, due) = runtime.change(|state| {
            let was_failing = state.key_rejected || state.last_error_at > state.last_success_at;
            state.last_success_at = Some(now);
            state.key_rejected = false;
            state.refused_at = None;
            state.used_up_until = None;
            (was_failing, state.saved_at.is_none_or(|at| now - at > chrono::Duration::minutes(1)))
        });
        if was_failing || due {
            self.save(runtime, was_failing).await;
        }
    }

    async fn failed(&self, runtime: &Runtime, error: &Error) {
        let now = mediarr_db::now();
        let rejected = matches!(error, Error::KeyRejected { .. });
        let news = runtime.change(|state| {
            let news = state.last_error_at <= state.last_success_at || (rejected && !state.key_rejected);
            state.last_error_at = Some(now);
            state.last_error = Some(error.to_string());
            if rejected {
                state.key_rejected = true;
                state.refused_at = Some(now);
            }
            news
        });
        tracing::warn!(provider = runtime.id(), %error, "a metadata provider could not be asked");
        self.save(runtime, news).await;
    }
}

/// How current the parts of an answer are, taken together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Age {
    pub fetched_at: Option<DateTime<Utc>>,
    pub stale_since: Option<DateTime<Utc>>,
}

/// Why a question got no answer from the provider itself.
#[derive(Debug, Clone)]
pub(crate) enum Unanswered {
    /// The provider could not be asked, or what it said cannot be used: what it said before is
    /// better than nothing.
    Unasked(Error),
    /// The provider was asked and does not answer this question any more, so that what it said
    /// before no longer counts.
    TurnedDown(Error),
}

impl From<Error> for Unanswered {
    fn from(error: Error) -> Self {
        Self::Unasked(error)
    }
}

impl From<Unanswered> for Error {
    fn from(unanswered: Unanswered) -> Self {
        let (Unanswered::Unasked(error) | Unanswered::TurnedDown(error)) = unanswered;
        error
    }
}

/// One provider's access to its site for the length of one call.
pub struct Session {
    shared: Arc<Shared>,
    runtime: Arc<Runtime>,
    mode: Mode,
    /// Nobody waits for the answers: they are only kept current, which is no use of them, and
    /// what became of each question is what the run reports.
    background: bool,
    parts: Mutex<Age>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("provider", &self.runtime.id()).field("mode", &self.mode).finish()
    }
}

impl Session {
    /// Whether adult titles are shown in searches and lists to browse.
    pub(crate) fn wants_adult(&self) -> bool {
        !self.shared.settings.get::<MetadataSettings>().hide_adult_titles
    }

    /// The same, as a provider is asked for it.
    pub(crate) fn include_adult(&self) -> &'static str {
        if self.wants_adult() { "true" } else { "false" }
    }

    pub(crate) fn new(shared: Arc<Shared>, runtime: Arc<Runtime>, mode: Mode) -> Self {
        Self { shared, runtime, mode, background: false, parts: Mutex::new(Age::default()) }
    }

    pub(crate) fn in_background(self) -> Self {
        Self { background: true, ..self }
    }

    /// The short name of the provider this session belongs to.
    pub fn provider(&self) -> &'static str {
        self.runtime.id()
    }

    /// The value the user entered for a credential, when there is one.
    pub fn credential(&self, name: &str) -> Option<String> {
        self.runtime.credential(name)
    }

    /// The value of a credential the provider cannot work without.
    pub fn key(&self, name: &str) -> Result<String> {
        self.credential(name)
            .ok_or_else(|| Error::NoKey { provider: self.runtime.provider.info().name.to_string() })
    }

    /// Marks a token the provider was given as something that must never be written out.
    pub fn conceal(&self, secret: &str) {
        self.runtime.concealed.write().unwrap_or_else(|e| e.into_inner()).push(secret.to_string());
    }

    /// How current everything read through this session so far is.
    pub fn age(&self) -> Age {
        *self.parts.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn note(&self, fetched: &Fetched) {
        let mut age = self.parts.lock().unwrap_or_else(|e| e.into_inner());
        let older =
            |known: Option<DateTime<Utc>>, new: DateTime<Utc>| Some(known.map_or(new, |k| k.min(new)));
        age.fetched_at = older(age.fetched_at, fetched.fetched_at);
        if let Some(since) = fetched.stale_since {
            age.stale_since = older(age.stale_since, since);
        }
    }

    fn name(&self) -> String {
        self.runtime.provider.info().name.to_string()
    }

    fn unexpected(&self, detail: impl AsRef<str>) -> Error {
        Error::Unexpected { provider: self.name(), detail: self.runtime.redact(detail.as_ref()) }
    }

    /// The answer as JSON.
    pub async fn json(&self, class: Class, ask: Ask) -> Result<serde_json::Value> {
        let fetched = self.text(class, ask).await?;
        serde_json::from_str(&fetched.body)
            .map_err(|error| self.unexpected(format!("the answer is not JSON: {error}")))
    }

    /// The answer as text, with how current it is.
    pub async fn text(&self, class: Class, ask: Ask) -> Result<Fetched> {
        let key = ask.key();
        if key.len() > LONGEST_KEY {
            return Err(Error::invalid("the request is too long to ask a provider"));
        }
        let covered = self.runtime.provider.info().hosts.iter().any(|host| host.covers(ask.host()));
        if !covered || ask.url.scheme() != "https" {
            return Err(Error::Internal(format!("{} is not a host of {}", ask.host(), self.name())));
        }
        if self.mode == Mode::Probe {
            let fetched = self.ask_provider(class, &ask, &key, None).await.map_err(Error::from)?;
            self.note(&fetched);
            return Ok(fetched);
        }
        let now = mediarr_db::now();
        // An answer of the local copy that nothing keeps current: it is good for as long as any
        // answer, and after that it stands in when the source cannot be asked.
        let mut copied = None;
        match self.shared.copies.answer(self.runtime.id(), &key).await {
            crate::mirror::Answer::Body { body, fetched_at, current } => {
                let expires_at = fetched_at + class.lifetime();
                let stale_since = (!current && expires_at <= now).then_some(expires_at);
                let fetched = Fetched { body: Arc::from(body), fetched_at, stale_since };
                if current {
                    self.note(&fetched);
                    return Ok(fetched);
                }
                copied = Some(fetched);
            }
            crate::mirror::Answer::Missing(what) => return Err(Error::NotFound(what)),
            crate::mirror::Answer::Failed(error) => return Err(error),
            crate::mirror::Answer::Pass => {}
        }
        let cached = self.shared.store.get(self.runtime.id(), &key).await?;
        let in_copy = copied.is_some();
        // The source may have said something else since the copy was written, which notes its
        // times in whole seconds.
        let second = chrono::TimeDelta::seconds(1);
        copied = copied
            .filter(|copied| cached.as_ref().is_none_or(|row| row.validated_at < copied.fetched_at + second));
        if self.mode == Mode::Normal {
            if let Some(fetched) = copied.take_if(|copied| copied.stale_since.is_none()) {
                self.note(&fetched);
                return Ok(fetched);
            }
            if let Some(row) = &cached
                && row.expires_at > now
            {
                self.shared.store.used(row).await?;
                return self.served(row, None);
            }
        }
        // The same question from the same user of the provider is put to it once.
        let name = format!(
            "{}\n{}\n{key}\n{:?}{:?}{:?}",
            self.runtime.id(),
            self.background,
            ask.secret_query,
            ask.secret_headers,
            ask.user_headers
        );
        let question = async {
            let answer = self.ask_provider(class, &ask, &key, cached.as_ref()).await;
            if let Ok(fetched) = &answer {
                self.shared.copies.keep(self.runtime.id(), &key, &fetched.body).await;
            }
            answer
        };
        match self.shared.asking.ask(name, question).await {
            Ok(fetched) => {
                self.note(&fetched);
                Ok(fetched)
            }
            Err(Unanswered::TurnedDown(error) | Unanswered::Unasked(error @ Error::NotFound(_))) => {
                Err(error)
            }
            // A refresh is to say what became of the question, not what was answered before.
            Err(Unanswered::Unasked(error)) if self.background => Err(error),
            Err(Unanswered::Unasked(error)) => {
                let unanswered = matches!(
                    error,
                    Error::RateLimited { .. } | Error::Unreachable { .. } | Error::Unexpected { .. }
                );
                // The local copy is there for good, whatever became of the key.
                let unanswered = unanswered
                    || (in_copy && matches!(error, Error::NoKey { .. } | Error::KeyRejected { .. }));
                // The provider cannot be asked: what it said last is better than nothing.
                match (copied, cached) {
                    (Some(fetched), _) if unanswered => {
                        self.note(&fetched);
                        Ok(fetched)
                    }
                    (None, Some(row)) if unanswered => {
                        self.shared.store.used(&row).await?;
                        let since = (row.expires_at <= now).then_some(row.expires_at);
                        self.served(&row, since)
                    }
                    _ => Err(error),
                }
            }
        }
    }

    /// A cached answer, as the body it is or as the absence it records.
    fn served(&self, row: &cache::Model, stale_since: Option<DateTime<Utc>>) -> Result<Fetched> {
        let fetched = Fetched { body: Arc::from(row.body.as_str()), fetched_at: row.fetched_at, stale_since };
        self.note(&fetched);
        if row.found { Ok(fetched) } else { Err(Error::NotFound(format!("{} at {}", row.key, self.name()))) }
    }

    async fn ask_provider(
        &self,
        class: Class,
        ask: &Ask,
        key: &str,
        cached: Option<&cache::Model>,
    ) -> std::result::Result<Fetched, Unanswered> {
        if self.mode != Mode::Probe && self.runtime.key_rests() {
            return Err(Error::KeyRejected { provider: self.name() }.into());
        }
        let patience =
            Duration::from_secs(self.shared.settings.get::<MetadataSettings>().longest_wait_seconds);
        let mut renewed = false;
        for attempt in 0..3 {
            let signed = self.runtime.provider.sign(self, ask.clone()).await?;
            self.wait(patience).await?;
            let mut request = self.request(Self::question(&signed), &signed)?;
            if let Some(row) = cached.filter(|row| row.found) {
                if let Some(etag) = &row.etag {
                    request =
                        request.header("if-none-match", etag).map_err(|e| self.unexpected(e.to_string()))?;
                }
                if let Some(modified) = &row.last_modified {
                    request = request
                        .header("if-modified-since", modified)
                        .map_err(|e| self.unexpected(e.to_string()))?;
                }
            }
            let response = match self.shared.http.execute(request).await {
                Ok(response) => response,
                Err(error) => {
                    let error = Error::Unreachable {
                        provider: self.name(),
                        detail: self.runtime.redact(&error.to_string()),
                    };
                    self.shared.failed(&self.runtime, &error).await;
                    return Err(error.into());
                }
            };
            let status = response.status();
            let header = |name: &str| {
                response.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_string)
            };
            let retry_after = header("retry-after").and_then(|value| retry_after(&value));
            if status == StatusCode::NOT_MODIFIED
                && let Some(row) = cached
            {
                self.shared.store.confirm(row.id, class.lifetime(), !self.background).await?;
                self.shared.succeeded(&self.runtime).await;
                return Ok(Fetched {
                    body: Arc::from(row.body.as_str()),
                    fetched_at: row.fetched_at,
                    stale_since: None,
                });
            }
            if status.is_success() {
                let (etag, last_modified) = (header("etag"), header("last-modified"));
                let body = self.body(response).await?;
                if let Err(error) = self.readable(ask, body.as_bytes()) {
                    self.shared.failed(&self.runtime, &error).await;
                    return Err(error.into());
                }
                let fetched_at = self
                    .shared
                    .store
                    .put(Entry {
                        provider: self.runtime.id(),
                        class,
                        key,
                        found: true,
                        body: &body,
                        etag,
                        last_modified,
                        lifetime: class.lifetime(),
                        used: !self.background,
                    })
                    .await?;
                self.shared.succeeded(&self.runtime).await;
                return Ok(Fetched { body: Arc::from(body), fetched_at, stale_since: None });
            }
            if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
                self.shared
                    .store
                    .put(Entry {
                        provider: self.runtime.id(),
                        class,
                        key,
                        found: false,
                        body: "",
                        etag: None,
                        last_modified: None,
                        lifetime: class.lifetime_of_absence(),
                        used: !self.background,
                    })
                    .await?;
                // The provider answered; that it has nothing is not a failure of the provider.
                self.shared.succeeded(&self.runtime).await;
                return Err(Error::NotFound(format!("{key} at {}", self.name())).into());
            }
            if status == StatusCode::UNAUTHORIZED && !ask.user_headers.is_empty() {
                // The user's own token was refused, which says nothing of the provider's key.
                let error = self.unexpected("it refused the access token of the account");
                return Err(Unanswered::TurnedDown(error));
            }
            // A sign-in that failed has noted why; only one that was refused is about the key.
            if status == StatusCode::UNAUTHORIZED && !renewed && self.runtime.provider.renew(self).await? {
                renewed = true;
                continue;
            }
            if status == StatusCode::TOO_MANY_REQUESTS
                || (status == StatusCode::SERVICE_UNAVAILABLE && retry_after.is_some())
            {
                let retry_after = retry_after.unwrap_or(UNSAID_RETRY);
                self.runtime.limiter.hold(retry_after);
                if retry_after <= patience && attempt < 2 {
                    continue;
                }
                let error = Error::RateLimited { provider: self.name(), retry_after };
                self.shared.failed(&self.runtime, &error).await;
                return Err(error.into());
            }
            let turned_down = self.turned_down(response, renewed).await;
            if let Unanswered::Unasked(error) = &turned_down {
                self.shared.failed(&self.runtime, error).await;
            }
            return Err(turned_down);
        }
        let error = Error::RateLimited { provider: self.name(), retry_after: UNSAID_RETRY };
        self.shared.failed(&self.runtime, &error).await;
        Err(error.into())
    }

    /// Whether an answer with status 200 is one that can be used: a protection service or a
    /// maintenance page answers with that status too, and must not take the place of what
    /// the provider said before.
    fn readable(&self, ask: &Ask, body: &[u8]) -> Result<()> {
        if ask.accept == "application/json"
            && let Err(error) = serde_json::from_slice::<serde::de::IgnoredAny>(body)
        {
            return Err(self.unexpected(format!("the answer is not JSON: {error}")));
        }
        match self.runtime.provider.unusable_answer(body) {
            Some(why) => Err(self.unexpected(why)),
            None => Ok(()),
        }
    }

    /// What an answer that is none comes to: a refused key, a key that is used up, one
    /// question the provider does not answer, something it was not given, or trouble at the
    /// provider. `renewed` says that
    /// the provider has just taken the key in exchange for a new token.
    async fn turned_down(&self, response: mediarr_http::Response, renewed: bool) -> Unanswered {
        let status = response.status();
        let body = if status.is_client_error() {
            self.body(response).await.unwrap_or_default()
        } else {
            String::new()
        };
        let error = match self.runtime.provider.refusal(status, &body) {
            Some(Refusal::Question(why)) => {
                return Unanswered::TurnedDown(self.unexpected(format!("it does not answer this: {why}")));
            }
            Some(Refusal::UsedUp(rest)) => {
                // That is said of the key, not of the address the questions come from: another
                // key is asked with at once.
                self.runtime.change(|state| state.used_up_until = Some(Instant::now() + rest));
                Error::RateLimited { provider: self.name(), retry_after: rest }
            }
            Some(Refusal::Key) => Error::KeyRejected { provider: self.name() },
            Some(Refusal::Incomplete(what)) => self.unexpected(what),
            None if status == StatusCode::UNAUTHORIZED && !renewed => {
                Error::KeyRejected { provider: self.name() }
            }
            None => self.unexpected(format!("it answered {status}")),
        };
        Unanswered::Unasked(error)
    }

    /// Waits for the provider's rate limit, or says how long it would have been. A key that is
    /// used up is not waited for.
    pub(crate) async fn wait(&self, patience: Duration) -> Result<()> {
        let limited = |retry_after| Error::RateLimited { provider: self.name(), retry_after };
        let used_up = || match self.runtime.state().used_up_for() {
            Some(rest) if self.mode != Mode::Probe => Err(limited(rest)),
            _ => Ok(()),
        };
        used_up()?;
        self.runtime.limiter.acquire(patience).await.map_err(limited)?;
        // Those who asked in the meantime may have used it up.
        used_up()
    }

    /// The bare request of a question: a GET, or a POST when it has a form. The form is packed,
    /// because what is asked this way is long.
    fn question(signed: &Ask) -> mediarr_http::Result<Request> {
        if signed.form.is_empty() {
            return Request::get(signed.url.as_str());
        }
        let form = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(&signed.form)
            .extend_pairs(&signed.secret_query)
            .finish();
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        let body = packed
            .write_all(form.as_bytes())
            .and_then(|()| packed.finish())
            .map_err(|error| mediarr_http::Error::Encode(error.to_string()))?;
        Request::post(signed.url.as_str())?
            .body("application/x-www-form-urlencoded", body)?
            .header("content-encoding", "gzip")
    }

    /// Puts the common headers and the signature on a request.
    fn request(&self, request: mediarr_http::Result<Request>, signed: &Ask) -> Result<Request> {
        let mut request = request
            .map_err(|error| self.unexpected(error.to_string()))?
            .timeout(mediarr_http::api_request_timeout(TIMEOUT));
        if !signed.secret_query.is_empty() && signed.form.is_empty() {
            request = request.query(&signed.secret_query);
        }
        let (agent, contact_missing) = self.shared.user_agent(&self.runtime);
        let mut headers =
            vec![("accept".to_string(), signed.accept.clone()), ("user-agent".to_string(), agent)];
        headers.extend(signed.headers.iter().cloned());
        headers.extend(
            signed
                .secret_headers
                .iter()
                .filter(|(name, _)| {
                    !signed.user_headers.iter().any(|(own, _)| own.eq_ignore_ascii_case(name))
                })
                .cloned(),
        );
        headers.extend(signed.user_headers.iter().cloned());
        for (name, value) in &headers {
            request = request.header(name, value).map_err(|_| {
                self.unexpected(format!("the header {name} cannot be sent with the value it was given"))
            })?;
        }
        if contact_missing {
            self.contact_missed();
        }
        Ok(request)
    }

    /// Records that the provider was asked without the contact it wants. The first time is
    /// saved and announced; the health page takes it from there.
    fn contact_missed(&self) {
        let first = self.runtime.change(|state| {
            let first = state.contact_missed_at.is_none();
            state.contact_missed_at.get_or_insert_with(mediarr_db::now);
            first
        });
        if first {
            let (shared, runtime) = (self.shared.clone(), self.runtime.clone());
            tokio::spawn(async move { shared.save(&runtime, true).await });
        }
    }

    async fn body(&self, response: mediarr_http::Response) -> Result<String> {
        let bytes = self.bytes(response, LARGEST_BODY).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn bytes(&self, mut response: mediarr_http::Response, largest: usize) -> Result<Vec<u8>> {
        let mut bytes: Vec<u8> = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if bytes.len() + chunk.len() > largest {
                        return Err(self.unexpected("the answer is larger than any answer should be"));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(error) => {
                    let error = Error::Unreachable {
                        provider: self.name(),
                        detail: self.runtime.redact(&error.to_string()),
                    };
                    self.shared.failed(&self.runtime, &error).await;
                    return Err(error);
                }
            }
        }
        Ok(bytes)
    }

    /// One GET for a local copy: within the provider's rate limit, signed when `sign` is
    /// set, and neither read from nor written to the cache. A refusal to go faster is waited
    /// out; a connection that fails or a server error is tried a few times. The body as it came,
    /// when it is of the kind asked for.
    pub(crate) async fn fetch_raw(&self, ask: &Ask, sign: bool) -> Result<Vec<u8>> {
        let covered = self.runtime.provider.info().hosts.iter().any(|host| host.covers(ask.host()));
        if !covered || ask.url.scheme() != "https" {
            return Err(Error::Internal(format!("{} is not a host of {}", ask.host(), self.name())));
        }
        let mut failures: u32 = 0;
        loop {
            let signed =
                if sign { self.runtime.provider.sign(self, ask.clone()).await? } else { ask.clone() };
            // As long as the source may have asked everybody to wait, and for its turn after that.
            self.wait(LONGEST_COPY_WAIT * 2).await?;
            // TMDB's lists of every title are large; they get the time they need.
            let request = self.request(Self::question(&signed), &signed)?.timeout(Duration::from_secs(900));
            let response = match self.shared.http.execute(request).await {
                Ok(response) => response,
                Err(error) => {
                    failures += 1;
                    if failures >= 4 {
                        return Err(Error::Unreachable {
                            provider: self.name(),
                            detail: self.runtime.redact(&error.to_string()),
                        });
                    }
                    tokio::time::sleep(Duration::from_secs(5 * u64::from(failures))).await;
                    continue;
                }
            };
            let status = response.status();
            if status.is_success() {
                let bytes = self.bytes(response, LARGEST_COPY_BODY).await?;
                self.readable(ask, &bytes)?;
                return Ok(bytes);
            }
            if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
                return Err(Error::NotFound(format!("{} at {}", ask.key(), self.name())));
            }
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(retry_after);
            if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                failures += 1;
                if failures >= 6 {
                    return Err(self.unexpected(format!("it answered {status}")));
                }
                let wait = retry_after.unwrap_or(UNSAID_RETRY * failures).min(LONGEST_COPY_WAIT);
                // Only a provider that asks for quiet is left alone by everybody: a server
                // error can be about this one title while the next is answered at once.
                if status == StatusCode::TOO_MANY_REQUESTS
                    || (status == StatusCode::SERVICE_UNAVAILABLE && retry_after.is_some())
                {
                    self.runtime.limiter.hold(wait);
                }
                tokio::time::sleep(wait).await;
                continue;
            }
            return Err(self.turned_down(response, false).await.into());
        }
    }

    /// One POST of `body` as JSON to a provider address, signed like any request of the
    /// provider and never cached: for the few calls that make something on the provider's
    /// side, such as a session for a user's account.
    pub async fn post_json(&self, ask: Ask, body: &serde_json::Value) -> Result<serde_json::Value> {
        let covered = self.runtime.provider.info().hosts.iter().any(|host| host.covers(ask.host()));
        if !covered || ask.url.scheme() != "https" {
            return Err(Error::Internal(format!("{} is not a host of {}", ask.host(), self.name())));
        }
        let patience =
            Duration::from_secs(self.shared.settings.get::<MetadataSettings>().longest_wait_seconds);
        let signed = self.runtime.provider.sign(self, ask).await?;
        self.wait(patience).await?;
        let request = Request::post(signed.url.as_str()).and_then(|request| request.json(body));
        let request = self.request(request, &signed)?;
        let response = match self.shared.http.execute(request).await {
            Ok(response) => response,
            Err(error) => {
                let error = Error::Unreachable {
                    provider: self.name(),
                    detail: self.runtime.redact(&error.to_string()),
                };
                self.shared.failed(&self.runtime, &error).await;
                return Err(error);
            }
        };
        let status = response.status();
        if !status.is_success() {
            let body = self.body(response).await.unwrap_or_default();
            return Err(self.unexpected(format!(
                "it answered {status}: {}",
                body.chars().take(300).collect::<String>()
            )));
        }
        let body = self.body(response).await?;
        serde_json::from_str(&body).map_err(|_| self.unexpected("the answer is not JSON"))
    }

    /// Exchanges the user's key for a token: one POST of `body` as JSON to the provider's
    /// sign-in address. Nothing of it is kept.
    pub async fn sign_in(&self, address: &str, body: &serde_json::Value) -> Result<serde_json::Value> {
        let patience =
            Duration::from_secs(self.shared.settings.get::<MetadataSettings>().longest_wait_seconds);
        self.wait(patience).await?;
        let ask = Ask::at(address)?;
        let request = Request::post(address).and_then(|request| request.json(body));
        let request = self.request(request, &ask)?;
        let response = match self.shared.http.execute(request).await {
            Ok(response) => response,
            Err(error) => {
                let error = Error::Unreachable {
                    provider: self.name(),
                    detail: self.runtime.redact(&error.to_string()),
                };
                self.shared.failed(&self.runtime, &error).await;
                return Err(error);
            }
        };
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            let error = Error::KeyRejected { provider: self.name() };
            self.shared.failed(&self.runtime, &error).await;
            return Err(error);
        }
        if !status.is_success() {
            let error = self.unexpected(format!("its sign-in answered {status}"));
            self.shared.failed(&self.runtime, &error).await;
            return Err(error);
        }
        let body = self.body(response).await?;
        serde_json::from_str(&body).map_err(|_| self.unexpected("the answer of its sign-in is not JSON"))
    }
}

/// The time a `Retry-After` header asks for: a number of seconds, or a date.
pub(crate) fn retry_after(value: &str) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let at = DateTime::parse_from_rfc2822(value).ok()?.with_timezone(&Utc);
    Some((at - mediarr_db::now()).to_std().unwrap_or(Duration::ZERO))
}
