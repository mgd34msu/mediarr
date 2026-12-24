//! The gateway: one place every question about metadata goes through.
//!
//! A question names a media type. The gateway looks up what that type declared it needs
//! ([`crate::needs::Needs`]) and the order of providers the user set for it, and asks the
//! providers in that order. A provider is passed over, and the next one asked, when
//!
//! - it needs a key and has none, or has refused the key it was given;
//! - its rate limit is further away than the user is willing to wait;
//! - it cannot be reached or answers with an error, and nothing of it is in the cache;
//! - it does not know the item, or cannot be asked with the identifiers at hand.
//!
//! A provider that cannot be reached but whose earlier answer is in the cache still
//! answers, from the cache, and the result says that it is stale and since when. Every
//! answer comes with a list of the providers that were considered and what became of each.
//!
//! How the answers of several providers are put together is described in [`crate::merge`].
//! A search or a lookup by identifier is not put together: the first provider that has
//! results gives them all.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use mediarr_core::entity::{item, title};
use mediarr_core::events::{Action, EventBus};
use mediarr_core::settings::SettingsStore;
use mediarr_db::Db;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use mediarr_fs::Fs;
use mediarr_http::HttpClient;

use crate::cache::{Class, ClassStatistics, Selection, Store};
use crate::entity::provider as provider_row;
use crate::error::{Error, Result};
use crate::fetch::{Age, Ask, Mode, ProviderStatus, Runtime, Session, Shared};
use crate::model::{
    Album, AnimeEntry, Artist, Credit, Freshness, Hit, Ids, Image, Movie, Outcome, SceneName, SceneNumber,
    Series, SourceReport,
};
use crate::needs::{Kind, Needs};
use crate::provider::{Provider, Query, Scope, has_details};
use crate::settings::{CacheLimits, MetadataSettings, SourceOrder};

/// After this many questions in a row without an answer, a refresh asks a provider no more.
const SILENT_TIMES: u32 = 3;
/// The event resource that tells of a change in the settings of the gateway.
pub const SETTINGS_EVENT: &str = "metadataSettings";
/// The event resource that tells that the keys of a provider were set or cleared.
pub const CREDENTIALS_EVENT: &str = "metadataCredentials";
/// The event resource that tells that the cache was emptied, refreshed or pruned.
pub const CACHE_EVENT: &str = "metadataCache";
/// The event resource that tells that a media type gained or lost its last usable provider.
pub const SOURCE_EVENT: &str = "metadataSource";

/// A media type that declared what metadata it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaType {
    pub id: String,
    /// What its titles are called, for messages: `Movies`.
    pub plural: String,
    pub needs: Needs,
}

/// What the gateway is built from.
#[derive(Debug)]
pub struct Parts {
    pub db: Db,
    pub fs: Fs,
    pub http: HttpClient,
    pub events: EventBus,
    pub settings: SettingsStore,
    pub media: Vec<MediaType>,
    pub providers: Vec<Arc<dyn Provider>>,
}

/// One title in full, in the shape of its kind.
#[derive(Debug, Clone, PartialEq)]
pub enum Title {
    Movie(Box<Movie>),
    Series(Box<Series>),
    Artist(Box<Artist>),
}

impl Title {
    fn ids(&self) -> &Ids {
        match self {
            Title::Movie(movie) => &movie.ids,
            Title::Series(series) => &series.ids,
            Title::Artist(artist) => &artist.ids,
        }
    }

    fn merge(&mut self, other: Title) {
        match (self, other) {
            (Title::Movie(into), Title::Movie(from)) => crate::merge::movie(into, *from),
            (Title::Series(into), Title::Series(from)) => crate::merge::series(into, *from),
            (Title::Artist(into), Title::Artist(from)) => crate::merge::artist(into, *from),
            // A provider answers in the shape of the kind it was asked for.
            _ => {}
        }
    }

    /// Fills what is empty with what another provider knows, but for the seasons and episodes
    /// of a series that has none: those of another provider count differently.
    fn complete(&mut self, mut other: Title) {
        if let (Title::Series(into), Title::Series(from)) = (&*self, &mut other) {
            if into.seasons.is_empty() {
                from.seasons.clear();
            }
            if into.episodes.is_empty() {
                from.episodes.clear();
            }
        }
        self.merge(other);
    }
}

/// How the release scene and AniDB number a series.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mappings {
    pub scene_numbers: Vec<SceneNumber>,
    pub scene_names: Vec<SceneName>,
    pub anime: Vec<AnimeEntry>,
    /// A source of scene numbers and names could not be asked: that there are none here says
    /// nothing about the series.
    pub scene_unanswered: bool,
    /// The same for a source of anime entries.
    pub anime_unanswered: bool,
}

/// The settings of the gateway as the user sees them: every media type that has metadata
/// with the order in force for it, whether the user set it or the type declared it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsView {
    /// How the operator of this installation can be reached, sent to providers that ask for
    /// it: an e-mail address or the address of a page. Empty to send none.
    pub contact: String,
    /// The longest a request waits for a provider's rate limit, in seconds, before the next
    /// provider or the cache is used instead. At most 120.
    pub longest_wait_seconds: u64,
    /// The order of providers for each media type, by the identifier of the type. A type
    /// that is left out goes back to the order it declared.
    pub sources: BTreeMap<String, SourceOrder>,
    pub cache: CacheLimits,
    /// Adult titles are left out of searches and lists to browse.
    #[serde(default)]
    pub hide_adult_titles: bool,
}

/// A media type that has metadata, and the providers it can take it from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaSources {
    /// The identifier of the media type.
    pub id: String,
    /// What its titles are called: `Movies`.
    pub plural: String,
    /// The kind of metadata it takes.
    pub kind: Kind,
    /// The order the media type declared, used until the user sets one.
    pub declared: SourceOrder,
    /// Every provider each list may hold, in no particular order.
    pub choices: SourceOrder,
}

/// What became of testing a provider.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    /// The provider answered and accepted the credentials.
    pub ok: bool,
    /// What the provider said, or why it could not be asked.
    pub message: String,
    pub provider: ProviderStatus,
}

/// What the cache holds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CacheStatistics {
    /// Answers kept, by provider and class.
    pub classes: Vec<ClassStatistics>,
    pub entries: i64,
    pub bytes: i64,
    /// Pictures kept in the data directory.
    pub images: i64,
    /// Bytes of those pictures, with their resized copies.
    pub image_bytes: i64,
    pub limits: CacheLimits,
}

/// What a purge removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Purged {
    pub answers: u64,
    pub images: u64,
}

/// What a refresh did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Answers the provider confirmed or replaced.
    pub current: u64,
    /// Answers the provider no longer has.
    pub gone: u64,
    /// Answers that could not be asked for.
    pub failed: u64,
}

pub struct Gateway {
    pub(crate) shared: Arc<Shared>,
    pub(crate) fs: Fs,
    pub(crate) runtimes: Vec<Arc<Runtime>>,
    media: Vec<MediaType>,
    /// Media types a question was asked about while none of their providers could be used.
    starved: Mutex<BTreeSet<String>>,
    /// Providers without a key that a title of the library was to be read from again.
    key_wanted: Mutex<BTreeSet<&'static str>>,
    /// The most megabytes of pictures that were allowed when pictures in use had to be removed
    /// for want of room. None since housekeeping last found enough.
    pub(crate) out_of_room: Mutex<Option<u32>>,
    pub(crate) fetching: crate::images::Fetching,
}

impl std::fmt::Debug for Gateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let providers: Vec<&str> = self.runtimes.iter().map(|r| r.id()).collect();
        f.debug_struct("Gateway").field("providers", &providers).field("media", &self.media).finish()
    }
}

fn outcome_of(error: &Error) -> Outcome {
    match error {
        Error::NotFound(_) => Outcome::Missing,
        Error::NoKey { .. } => Outcome::NoKey,
        Error::KeyRejected { .. } => Outcome::KeyRejected,
        Error::RateLimited { .. } => Outcome::RateLimited,
        Error::Invalid(_) => Outcome::NoIdentifier,
        Error::Unreachable { .. }
        | Error::NotYet { .. }
        | Error::Unexpected { .. }
        | Error::Unavailable { .. }
        | Error::Internal(_) => Outcome::Unreachable,
    }
}

/// Whether a source failed to say anything, so that nothing is known of what it would have said.
fn went_unanswered(error: &Error) -> bool {
    matches!(outcome_of(error), Outcome::Unreachable | Outcome::RateLimited)
}

fn skipped(runtime: &Runtime, outcome: Outcome, detail: impl Into<String>) -> SourceReport {
    SourceReport {
        provider: runtime.id().to_string(),
        outcome,
        detail: Some(detail.into()),
        ..SourceReport::default()
    }
}

fn failed(runtime: &Runtime, error: &Error) -> SourceReport {
    skipped(runtime, outcome_of(error), runtime.redact(&error.to_string()))
}

fn used(session: &Session) -> SourceReport {
    let Age { fetched_at, stale_since } = session.age();
    SourceReport {
        provider: session.provider().to_string(),
        outcome: Outcome::Used,
        detail: None,
        stale: stale_since.is_some(),
        stale_since,
        fetched_at,
    }
}

fn freshness(sources: Vec<SourceReport>) -> Freshness {
    let used = || sources.iter().filter(|report| report.outcome == Outcome::Used);
    Freshness {
        stale: used().any(|report| report.stale),
        stale_since: used().filter_map(|report| report.stale_since).min(),
        fetched_at: used().filter_map(|report| report.fetched_at).min(),
        sources,
    }
}

/// Runs one discovery question against the first usable provider that offers discovery.
macro_rules! discovering {
    ($gateway:expr, $what:expr, |$discovery:ident, $session:ident| $ask:expr) => {{
        let gateway = $gateway;
        let mut reports = Vec::new();
        let mut answer = None;
        for runtime in &gateway.runtimes {
            let Some($discovery) = runtime.provider.discovery() else { continue };
            if let Some(report) = gateway.unusable(runtime).await {
                reports.push(report);
                continue;
            }
            let session = gateway.session(runtime, Mode::Normal);
            let $session = &session;
            match $ask.await {
                Ok(found) => {
                    reports.push(used(&session));
                    answer = Some(Ok((found, freshness(std::mem::take(&mut reports)))));
                    break;
                }
                Err(Error::NotFound(found)) => {
                    answer = Some(Err(Error::NotFound(found)));
                    break;
                }
                Err(error) => reports.push(failed(runtime, &error)),
            }
        }
        match answer {
            Some(answer) => answer,
            None => Err(gateway.discovery_failed($what, reports)),
        }
    }};
}

/// Whether a provider can stand in a list of a media type's order.
type Ability = fn(&dyn Provider, Kind) -> bool;

impl Gateway {
    /// Builds the gateway and reads what was saved about each provider.
    pub async fn open(parts: Parts) -> Result<Arc<Self>> {
        let mut rows: BTreeMap<String, provider_row::Model> = provider_row::Entity::find()
            .all(parts.db.conn())
            .await?
            .into_iter()
            .map(|row| (row.id.clone(), row))
            .collect();
        let mut runtimes: Vec<Arc<Runtime>> = Vec::new();
        for provider in parts.providers {
            let id = provider.info().id;
            if runtimes.iter().any(|known| known.id() == id) {
                return Err(Error::Internal(format!("two metadata providers are called {id}")));
            }
            runtimes.push(Arc::new(Runtime::new(provider, rows.remove(id))));
        }
        let gateway = Self {
            shared: Arc::new(Shared {
                copies: Arc::new(crate::mirror::Copies::new(
                    parts.settings.clone(),
                    parts.fs.clone(),
                    parts.http.clone(),
                )),
                http: parts.http,
                store: Store::new(parts.db.clone()),
                db: parts.db,
                events: parts.events,
                settings: parts.settings,
                asking: Default::default(),
            }),
            fs: parts.fs,
            runtimes,
            media: parts.media,
            starved: Mutex::new(BTreeSet::new()),
            key_wanted: Mutex::new(BTreeSet::new()),
            out_of_room: Mutex::new(None),
            fetching: Default::default(),
        };
        for media in &gateway.media {
            gateway.check_order(media, &SourceOrder::from(&media.needs)).map_err(|problem| {
                Error::Internal(format!(
                    "the media type {} declared metadata it cannot have: {problem}",
                    media.id
                ))
            })?;
        }
        Ok(Arc::new(gateway))
    }

    // ----- what there is ---------------------------------------------------------------------

    /// The media types that have metadata.
    pub fn media_types(&self) -> &[MediaType] {
        &self.media
    }

    fn media(&self, id: &str) -> Result<&MediaType> {
        self.media.iter().find(|media| media.id == id).ok_or_else(|| {
            let known: Vec<&str> = self.media.iter().map(|media| media.id.as_str()).collect();
            Error::invalid(format!(
                "the media type {id:?} has no metadata; the types that have are: {}",
                known.join(", ")
            ))
        })
    }

    pub(crate) fn runtime(&self, id: &str) -> Result<&Arc<Runtime>> {
        self.runtimes
            .iter()
            .find(|runtime| runtime.id() == id)
            .ok_or_else(|| Error::not_found(format!("the metadata provider {id:?}")))
    }

    /// One answer of a provider's API as JSON, through the provider's own session: signed
    /// with the key the user entered, held to the provider's rate limit, kept in the cache
    /// as a fallback for when the provider cannot be reached. `address` is a full address
    /// on one of the provider's hosts. The answer is asked for again each time (`Mode::Refresh`)
    /// unless `mode` says otherwise. `secrets` are query parameters and `user_headers` headers that
    /// identify a user of the provider's own: they are sent and never kept.
    pub async fn provider_json(
        &self,
        provider_id: &str,
        address: &str,
        query: &[(&str, &str)],
        secrets: &[(&str, &str)],
        user_headers: &[(&str, &str)],
        mode: crate::fetch::Mode,
    ) -> Result<serde_json::Value> {
        let mut ask = crate::fetch::Ask::at(address)?;
        for (name, value) in query {
            ask = ask.query(name, value);
        }
        for (name, value) in secrets {
            ask = ask.secret_query(name, value);
        }
        for (name, value) in user_headers {
            ask = ask.user_header(name, value);
        }
        self.answer(provider_id, ask, mode).await
    }

    /// The answer of one provider to one question, as JSON.
    async fn answer(&self, provider_id: &str, ask: Ask, mode: Mode) -> Result<serde_json::Value> {
        let runtime = self.runtime(provider_id)?.clone();
        if let Some(report) = self.unusable(&runtime).await {
            return Err(Error::Unavailable {
                reason: report.detail.clone().unwrap_or_default(),
                sources: vec![report],
            });
        }
        self.session(&runtime, mode).json(Class::Search, ask).await
    }

    /// The MusicBrainz recordings an audio fingerprint is, from AcoustID with the user's own
    /// key. `duration` is the length of the fingerprinted file in seconds.
    pub async fn acoustid(
        &self,
        fingerprint: &str,
        duration: u32,
    ) -> Result<Vec<crate::providers::acoustid::AcoustIdMatch>> {
        use crate::providers::acoustid;
        let ask = acoustid::lookup_ask(fingerprint, duration)?;
        acoustid::matches(&self.answer(acoustid::ID, ask, Mode::Normal).await?)
    }

    /// The IMDb rating, the Rotten Tomatoes critics' score and the Metascore of a title, from
    /// OMDb with the user's own key, by the title's IMDb id.
    pub async fn external_ratings(&self, imdb_id: &str) -> Result<crate::providers::omdb::ExternalRatings> {
        let imdb_id = imdb_id.trim();
        if !imdb_id.starts_with("tt")
            || !imdb_id[2..].chars().all(|c| c.is_ascii_digit())
            || imdb_id.len() > 12
        {
            return Err(Error::invalid(format!("{imdb_id} is not an IMDb id")));
        }
        let found = self
            .provider_json(
                crate::providers::omdb::ID,
                crate::providers::omdb::API,
                &[("i", imdb_id)],
                &[],
                &[],
                crate::fetch::Mode::Normal,
            )
            .await?;
        crate::providers::omdb::ratings(imdb_id, &found)
    }

    /// Whether the user gave an OMDb key.
    pub fn has_omdb_key(&self) -> bool {
        self.provider(crate::providers::omdb::ID).is_ok_and(|status| status.configured)
    }

    /// Whether the user gave an AcoustID key.
    pub fn has_acoustid_key(&self) -> bool {
        self.provider(crate::providers::acoustid::ID).is_ok_and(|status| status.configured)
    }

    /// One POST of a provider's API, signed with the user's key and never cached.
    pub async fn provider_post_json(
        &self,
        provider_id: &str,
        address: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let runtime = self.runtime(provider_id)?.clone();
        if let Some(report) = self.unusable(&runtime).await {
            return Err(Error::Unavailable {
                reason: report.detail.clone().unwrap_or_default(),
                sources: vec![report],
            });
        }
        let session = self.session(&runtime, crate::fetch::Mode::Probe);
        session.post_json(crate::fetch::Ask::at(address)?, body).await
    }

    pub fn providers(&self) -> Vec<ProviderStatus> {
        self.runtimes.iter().map(|runtime| runtime.status()).collect()
    }

    pub fn provider(&self, id: &str) -> Result<ProviderStatus> {
        Ok(self.runtime(id)?.status())
    }

    pub(crate) fn session(&self, runtime: &Arc<Runtime>, mode: Mode) -> Session {
        Session::new(self.shared.clone(), runtime.clone(), mode)
    }

    // ----- credentials and settings ------------------------------------------------------------

    /// Sets or clears credentials of a provider. A name that is left out stays as it is; a
    /// name given without a value, or with an empty one, is cleared. The values are kept and
    /// never given out again.
    pub async fn set_credentials(
        &self,
        id: &str,
        values: BTreeMap<String, Option<String>>,
    ) -> Result<ProviderStatus> {
        let runtime = self.runtime(id)?;
        let info = runtime.provider.info();
        let mut credentials = runtime.credentials();
        for (name, value) in values {
            if info.credentials.iter().all(|known| known.name != name) {
                let known: Vec<&str> = info.credentials.iter().map(|c| c.name).collect();
                return Err(Error::invalid(if known.is_empty() {
                    format!("{} takes no credentials", info.name)
                } else {
                    format!("{} has no credential called {name:?}; it takes: {}", info.name, known.join(", "))
                }));
            }
            match value.map(|value| value.trim().to_string()).filter(|value| !value.is_empty()) {
                Some(value) => {
                    if value.len() > 2000 || value.chars().any(|c| c.is_control() || c.is_whitespace()) {
                        return Err(Error::invalid(format!(
                            "the value of {name} is one word of at most 2000 characters"
                        )));
                    }
                    credentials.insert(name, value);
                }
                None => {
                    credentials.remove(&name);
                }
            }
        }
        runtime.replace_credentials(credentials);
        runtime.forgive();
        self.shared.save(runtime, true).await;
        let body = serde_json::json!({ "provider": runtime.id() });
        self.shared.events.publish(CREDENTIALS_EVENT, Action::Updated, None, &body);
        Ok(runtime.status())
    }

    /// Asks the provider for something small, past the cache, and says how it went.
    pub async fn test(&self, id: &str) -> Result<TestResult> {
        let runtime = self.runtime(id)?;
        let (ok, message) = if !runtime.configured() {
            (false, Error::NoKey { provider: runtime.provider.info().name.to_string() }.to_string())
        } else {
            let session = self.session(runtime, Mode::Probe);
            match runtime.provider.test(&session).await {
                Ok(message) => (true, runtime.redact(&message)),
                Err(error) => (false, runtime.redact(&error.to_string())),
            }
        };
        self.shared.events.publish(crate::fetch::PROVIDER_EVENT, Action::Updated, None, &runtime.status());
        Ok(TestResult { ok, message, provider: runtime.status() })
    }

    /// The order in force for a media type: the user's, or the one the type declared.
    fn order(&self, media: &MediaType) -> SourceOrder {
        let settings = self.shared.settings.get::<MetadataSettings>();
        settings.sources.get(&media.id).cloned().unwrap_or_else(|| SourceOrder::from(&media.needs))
    }

    /// The providers named in a list that exist, in the order of the list.
    fn ordered(&self, names: &[String]) -> Vec<Arc<Runtime>> {
        names.iter().filter_map(|name| self.runtime(name).ok().cloned()).collect()
    }

    /// Every media type that has metadata, with the order it declared and the providers
    /// each of its lists can hold.
    pub fn media_sources(&self) -> Vec<MediaSources> {
        self.media
            .iter()
            .map(|media| {
                let kind = media.needs.kind;
                let able = |can: Ability| -> Vec<String> {
                    self.runtimes
                        .iter()
                        .filter(|runtime| {
                            let provider = runtime.provider.as_ref();
                            provider.info().kinds.contains(&kind) && can(provider, kind)
                        })
                        .map(|runtime| runtime.id().to_string())
                        .collect()
                };
                MediaSources {
                    id: media.id.clone(),
                    plural: media.plural.clone(),
                    kind,
                    declared: SourceOrder::from(&media.needs),
                    choices: SourceOrder {
                        lookup: able(has_details),
                        artwork: able(|provider, _| provider.artwork().is_some()),
                        mappings: able(|provider, _| {
                            provider.scene_mappings().is_some() || provider.anime_mappings().is_some()
                        }),
                    },
                }
            })
            .collect()
    }

    /// Why an order cannot be used for a media type, when it cannot.
    fn check_order(&self, media: &MediaType, order: &SourceOrder) -> std::result::Result<(), String> {
        let kind = media.needs.kind;
        let lists: [(&str, &[String], Ability); 3] = [
            ("lookup", &order.lookup, has_details),
            ("artwork", &order.artwork, |provider, _| provider.artwork().is_some()),
            ("mappings", &order.mappings, |provider, _| {
                provider.scene_mappings().is_some() || provider.anime_mappings().is_some()
            }),
        ];
        for (list, names, can) in lists {
            for (index, name) in names.iter().enumerate() {
                let Ok(runtime) = self.runtime(name) else {
                    let known: Vec<&str> = self.runtimes.iter().map(|r| r.id()).collect();
                    return Err(format!(
                        "{name:?} in the {list} order of {} is not a metadata provider; the providers are: {}",
                        media.id,
                        known.join(", ")
                    ));
                };
                let provider = runtime.provider.as_ref();
                if !provider.info().kinds.contains(&kind) {
                    return Err(format!(
                        "{} does not serve {}",
                        provider.info().name,
                        media.plural.to_lowercase()
                    ));
                }
                if !can(provider, kind) {
                    return Err(format!(
                        "{} cannot be in the {list} order of {}: it does not provide that",
                        provider.info().name,
                        media.id
                    ));
                }
                if names[..index].contains(name) {
                    return Err(format!("{name} is in the {list} order of {} twice", media.id));
                }
            }
        }
        if order.lookup.is_empty() {
            return Err(format!("the lookup order of {} needs at least one provider", media.id));
        }
        Ok(())
    }

    pub fn settings(&self) -> SettingsView {
        let stored = self.shared.settings.get::<MetadataSettings>();
        SettingsView {
            contact: stored.contact,
            longest_wait_seconds: stored.longest_wait_seconds,
            sources: self.media.iter().map(|media| (media.id.clone(), self.order(media))).collect(),
            cache: stored.cache,
            hide_adult_titles: stored.hide_adult_titles,
        }
    }

    /// Checks and saves the settings. Nothing is saved when any part is refused.
    pub async fn set_settings(&self, view: SettingsView) -> Result<SettingsView> {
        for (id, order) in &view.sources {
            let media = self.media(id)?;
            self.check_order(media, order).map_err(Error::Invalid)?;
        }
        let stored = MetadataSettings {
            contact: view.contact.trim().to_string(),
            longest_wait_seconds: view.longest_wait_seconds,
            sources: view.sources,
            cache: view.cache,
            hide_adult_titles: view.hide_adult_titles,
        };
        self.shared.settings.set(&stored).await?;
        let view = self.settings();
        self.shared.events.publish(SETTINGS_EVENT, Action::Updated, None, &view);
        Ok(view)
    }

    // ----- asking ----------------------------------------------------------------------------

    /// Why a provider is not asked at all, when it is not. A key that was refused some time
    /// ago is tried again by whatever is asked next, and a provider whose local copy is filled
    /// answers from the copy without a key.
    async fn unusable(&self, runtime: &Runtime) -> Option<SourceReport> {
        let report = self.lacks_key(runtime)?;
        let try_again = runtime.configured() && !runtime.key_rests();
        (!try_again && !self.shared.copies.can_answer(runtime.id()).await).then_some(report)
    }

    /// Whether a provider is without a key it needs, or has refused the one it was given.
    fn lacks_key(&self, runtime: &Runtime) -> Option<SourceReport> {
        let name = runtime.provider.info().name;
        if !runtime.configured() {
            return Some(skipped(runtime, Outcome::NoKey, format!("{name} needs a key, and none is set")));
        }
        if runtime.state().key_rejected {
            return Some(skipped(
                runtime,
                Outcome::KeyRejected,
                format!("{name} refused the key that is set"),
            ));
        }
        None
    }

    /// Notes whether a media type could be served at all, for the health page.
    fn note_served(&self, media: &MediaType, reports: &[SourceReport]) {
        let asked = |report: &SourceReport| !matches!(report.outcome, Outcome::NoKey | Outcome::KeyRejected);
        let starved = !reports.is_empty() && !reports.iter().any(asked);
        let changed = {
            let mut known = self.starved.lock().unwrap_or_else(|e| e.into_inner());
            if starved { known.insert(media.id.clone()) } else { known.remove(&media.id) }
        };
        if changed {
            let body = serde_json::json!({ "mediaType": media.id, "usable": !starved });
            self.shared.events.publish(SOURCE_EVENT, Action::Updated, None, &body);
        }
    }

    /// Notes whether a title could not be read again because the provider it comes from has no
    /// key, for the health page.
    fn note_key_wanted(&self, runtime: &Runtime, wanted: bool) {
        let changed = {
            let mut known = self.key_wanted.lock().unwrap_or_else(|e| e.into_inner());
            if wanted { known.insert(runtime.id()) } else { known.remove(runtime.id()) }
        };
        if changed {
            let body = serde_json::json!({ "provider": runtime.id(), "usable": !wanted });
            self.shared.events.publish(SOURCE_EVENT, Action::Updated, None, &body);
        }
    }

    /// Refuses a title by identifiers of a source that no provider of the media type can start
    /// from, with or without a key. Asked all the same, each provider would only tell what it
    /// lacks, such as a key.
    fn check_source(&self, media: &MediaType, source: &str) -> Result<()> {
        let kind = media.needs.kind;
        let mut known = Vec::new();
        for provider in self.runtimes.iter().map(|runtime| runtime.provider.as_ref()) {
            if !has_details(provider, kind) {
                continue;
            }
            let others = provider.cross_references().map_or(&[][..], |others| others.known_schemes(kind));
            for scheme in std::iter::once(&provider.info().id).chain(others) {
                if !known.contains(scheme) {
                    known.push(*scheme);
                }
            }
        }
        if known.contains(&source) {
            return Ok(());
        }
        Err(Error::invalid(format!(
            "{source} is not a source of ids for {}: name one of {}",
            media.plural.to_lowercase(),
            known.join(", ")
        )))
    }

    /// The error for a question no provider answered. `source` says whose identifier was asked
    /// for: only that provider can say that there is no such thing. That another one does not
    /// know the identifier means nothing.
    fn unanswered(
        &self,
        media: &MediaType,
        source: Option<&str>,
        what: &str,
        mut reports: Vec<SourceReport>,
    ) -> Error {
        self.note_served(media, &reports);
        if reports.iter().all(|report| report.outcome == Outcome::NoIdentifier) {
            return Error::invalid(format!("no provider of {} can find {what}", media.plural.to_lowercase()));
        }
        let any = |outcome: Outcome| reports.iter().any(|report| report.outcome == outcome);
        let issuer = source.and_then(|source| self.runtime(source).ok());
        let told = issuer.and_then(|issuer| reports.iter().find(|report| report.provider == issuer.id()));
        let gone = match issuer {
            Some(_) => told.is_some_and(|report| report.outcome == Outcome::Missing),
            // Nobody here gave the identifier out, so everybody has to have been asked.
            None => any(Outcome::Missing) && !any(Outcome::NoKey) && !any(Outcome::KeyRejected),
        };
        if gone && !any(Outcome::Unreachable) && !any(Outcome::RateLimited) {
            return Error::not_found(what);
        }
        if let Some(issuer) = issuer.filter(|_| told.is_none()) {
            let detail = format!(
                "{} is not among the providers that are asked for {}",
                issuer.provider.info().name,
                media.plural.to_lowercase()
            );
            reports.push(skipped(issuer, Outcome::NotAsked, detail));
        }
        let reason: Vec<String> = reports
            .iter()
            .filter(|report| report.outcome != Outcome::Missing && report.outcome != Outcome::NoIdentifier)
            .filter_map(|report| report.detail.clone())
            .collect();
        Error::Unavailable { reason: reason.join("; "), sources: reports }
    }

    /// The identifier a provider knows the title by, looked up through the provider's own
    /// cross-references when only identifiers of other providers are known.
    async fn own_id(
        &self,
        runtime: &Runtime,
        session: &Session,
        kind: Kind,
        ids: &mut Ids,
    ) -> Result<String> {
        let own = runtime.id();
        if let Some(id) = ids.get(own) {
            return Ok(id.clone());
        }
        // A TMDB number means something only to TMDB: another site may hold the same number for
        // another title. So TMDB is asked first what the title is called elsewhere.
        let tmdb = crate::providers::tmdb::ID;
        if own != tmdb
            && let Some(number) = ids.get(tmdb).cloned()
            && let Ok(issuer) = self.runtime(tmdb)
            && let Some(references) = issuer.provider.cross_references()
            && self.unusable(issuer).await.is_none()
        {
            let asking = self.session(issuer, Mode::Normal);
            // When TMDB does not answer, the provider is left to find the number itself.
            if let Ok(found) = references.cross_references(&asking, kind, tmdb, &number).await {
                for (scheme, id) in found {
                    ids.entry(scheme).or_insert(id);
                }
            }
            if let Some(id) = ids.get(own) {
                return Ok(id.clone());
            }
        }
        let Some(references) = runtime.provider.cross_references() else {
            return Err(Error::invalid(format!("{own} cannot be asked with the identifiers that are known")));
        };
        for scheme in references.known_schemes(kind) {
            let Some(id) = ids.get(*scheme).cloned() else { continue };
            match references.cross_references(session, kind, scheme, &id).await {
                Ok(found) => {
                    for (scheme, id) in found {
                        ids.entry(scheme).or_insert(id);
                    }
                    if let Some(id) = ids.get(own) {
                        return Ok(id.clone());
                    }
                }
                Err(Error::NotFound(_) | Error::Invalid(_)) => {}
                Err(other) => return Err(other),
            }
        }
        if references.known_schemes(kind).iter().any(|scheme| ids.contains_key(*scheme)) {
            Err(Error::not_found(format!("the title at {own}")))
        } else {
            Err(Error::invalid(format!("{own} cannot be asked with the identifiers that are known")))
        }
    }

    /// Every identifier the providers of a media type know for a title, starting from one.
    async fn known_ids(&self, media: &MediaType, order: &SourceOrder, source: &str, id: &str) -> Ids {
        let mut ids = crate::model::id(source, id);
        for runtime in self.ordered(&order.lookup) {
            let Some(references) = runtime.provider.cross_references() else { continue };
            if self.unusable(&runtime).await.is_some() {
                continue;
            }
            let session = self.session(&runtime, Mode::Normal);
            for scheme in references.known_schemes(media.needs.kind) {
                let Some(known) = ids.get(*scheme).cloned() else { continue };
                if let Ok(found) =
                    references.cross_references(&session, media.needs.kind, scheme, &known).await
                {
                    for (scheme, id) in found {
                        ids.entry(scheme).or_insert(id);
                    }
                    break;
                }
            }
        }
        ids
    }

    /// Titles, or items below them, by words: the results of the first provider that has any.
    pub async fn search(&self, media_type: &str, query: &Query) -> Result<(Vec<Hit>, Freshness)> {
        let media = self.media(media_type)?;
        if query.term.trim().is_empty() {
            return Err(Error::invalid("a search needs at least one word"));
        }
        if query.scope == Scope::Item && media.needs.kind != Kind::Music {
            return Err(Error::invalid(format!(
                "{} have nothing below a title that can be searched on its own",
                media.plural
            )));
        }
        let mut reports = Vec::new();
        for runtime in self.ordered(&self.order(media).lookup) {
            let Some(search) = runtime.provider.search() else { continue };
            if let Some(report) = self.unusable(&runtime).await {
                reports.push(report);
                continue;
            }
            let session = self.session(&runtime, Mode::Normal);
            match search.search(&session, media.needs.kind, query).await {
                Ok(hits) if !hits.is_empty() => {
                    reports.push(used(&session));
                    self.note_served(media, &reports);
                    return Ok((hits, freshness(reports)));
                }
                Ok(_) => reports.push(skipped(&runtime, Outcome::Missing, "nothing matches")),
                Err(error) => reports.push(failed(&runtime, &error)),
            }
        }
        if reports.iter().any(|report| report.outcome == Outcome::Missing) {
            self.note_served(media, &reports);
            return Ok((Vec::new(), freshness(reports)));
        }
        Err(self.unanswered(media, None, "anything", reports))
    }

    // ----- discovery ---------------------------------------------------------------------------

    /// Asks the first usable provider that offers discovery, with `$ask` given the provider's
    /// discovery and a session. Discovery is not ordered per media type: one provider (TMDB)
    /// lists both films and series.
    fn discovery_failed(&self, what: &str, reports: Vec<SourceReport>) -> Error {
        if reports.is_empty() {
            return Error::invalid("no metadata provider offers discovery");
        }
        let reason: Vec<String> = reports.iter().filter_map(|report| report.detail.clone()).collect();
        Error::Unavailable { reason: format!("{what}: {}", reason.join("; ")), sources: reports }
    }

    /// One page of a discovery list.
    pub async fn discover(
        &self,
        query: &crate::discover::DiscoverQuery,
    ) -> Result<(crate::discover::DiscoverPage, Freshness)> {
        discovering!(self, "the list", |discovery, session| discovery.list(session, query))
    }

    /// The choices of one discovery catalog.
    pub async fn discover_catalog(
        &self,
        catalog: crate::discover::DiscoverCatalog,
        kind: crate::discover::DiscoverMedia,
        region: Option<&str>,
    ) -> Result<(Vec<crate::discover::DiscoverOption>, Freshness)> {
        discovering!(self, "the catalog", |discovery, session| discovery
            .catalog(session, catalog, kind, region))
    }

    /// A studio, or with `network` a network.
    pub async fn discover_company(
        &self,
        network: bool,
        id: i64,
    ) -> Result<(crate::discover::DiscoverCompany, Freshness)> {
        discovering!(self, "the company", |discovery, session| discovery.company(session, network, id))
    }

    pub async fn discover_keyword(&self, id: i64) -> Result<(crate::discover::DiscoverKeyword, Freshness)> {
        discovering!(self, "the keyword", |discovery, session| discovery.keyword(session, id))
    }

    /// Keywords, or studios, whose names match words, with the number of pages there are.
    pub async fn discover_named(
        &self,
        keywords: bool,
        term: &str,
        page: u32,
    ) -> Result<((Vec<crate::discover::DiscoverOption>, u32), Freshness)> {
        discovering!(self, "the search", |discovery, session| discovery
            .search_named(session, keywords, term, page))
    }

    pub async fn person(&self, id: &str) -> Result<(crate::discover::PersonDetail, Freshness)> {
        discovering!(self, "the person", |discovery, session| discovery.person(session, id))
    }

    pub async fn collection(&self, id: &str) -> Result<(crate::discover::CollectionDetail, Freshness)> {
        discovering!(self, "the collection", |discovery, session| discovery.collection(session, id))
    }

    /// The titles that carry an identifier of some provider: the results of the first
    /// provider in the order that can look that kind of identifier up and knows it.
    pub async fn lookup(&self, media_type: &str, scheme: &str, id: &str) -> Result<(Vec<Hit>, Freshness)> {
        let media = self.media(media_type)?;
        let kind = media.needs.kind;
        let mut reports = Vec::new();
        for runtime in self.ordered(&self.order(media).lookup) {
            let Some(lookup) = runtime.provider.lookup() else { continue };
            if !lookup.schemes(kind).contains(&scheme) {
                reports.push(skipped(
                    &runtime,
                    Outcome::NoIdentifier,
                    format!("it has no {scheme} identifiers"),
                ));
                continue;
            }
            if let Some(report) = self.unusable(&runtime).await {
                reports.push(report);
                continue;
            }
            let session = self.session(&runtime, Mode::Normal);
            match lookup.lookup(&session, kind, scheme, id).await {
                Ok(hits) if !hits.is_empty() => {
                    reports.push(used(&session));
                    self.note_served(media, &reports);
                    return Ok((hits, freshness(reports)));
                }
                Ok(_) => reports.push(skipped(&runtime, Outcome::Missing, "it knows no such identifier")),
                Err(error) => reports.push(failed(&runtime, &error)),
            }
        }
        if reports.iter().any(|report| report.outcome == Outcome::Missing) {
            self.note_served(media, &reports);
            return Ok((Vec::new(), freshness(reports)));
        }
        Err(self.unanswered(media, None, &format!("a title by the {scheme} identifier {id}"), reports))
    }

    /// What one provider knows about a title.
    async fn details(
        &self,
        runtime: &Runtime,
        session: &Session,
        kind: Kind,
        ids: &mut Ids,
    ) -> Result<Title> {
        let provider = runtime.provider.as_ref();
        let own = self.own_id(runtime, session, kind, ids).await?;
        let none = || Error::invalid(format!("{} has no details of this kind", provider.info().name));
        Ok(match kind {
            Kind::Movie => {
                Title::Movie(Box::new(provider.movies().ok_or_else(none)?.movie(session, &own).await?))
            }
            Kind::Series => {
                Title::Series(Box::new(provider.series().ok_or_else(none)?.series(session, &own).await?))
            }
            Kind::Music => {
                Title::Artist(Box::new(provider.music().ok_or_else(none)?.artist(session, &own).await?))
            }
        })
    }

    /// What the providers of a media type know about a title, in the order of the settings. The
    /// provider called `asked` has been asked already.
    async fn all_details(
        &self,
        media: &MediaType,
        asked: Option<&str>,
        mode: Mode,
        ids: &mut Ids,
        reports: &mut Vec<SourceReport>,
    ) -> Vec<Title> {
        let mut titles = Vec::new();
        let kind = media.needs.kind;
        for runtime in self.ordered(&self.order(media).lookup) {
            if !has_details(runtime.provider.as_ref(), kind) || asked == Some(runtime.id()) {
                continue;
            }
            if let Some(report) = self.unusable(&runtime).await {
                reports.push(report);
                continue;
            }
            let session = self.session(&runtime, mode);
            match self.details(&runtime, &session, kind, ids).await {
                Ok(found) => {
                    reports.push(used(&session));
                    for (scheme, id) in found.ids() {
                        ids.entry(scheme.clone()).or_insert_with(|| id.clone());
                    }
                    titles.push(found);
                }
                Err(error) => reports.push(failed(&runtime, &error)),
            }
        }
        titles
    }

    /// One title in full, put together from the providers of its media type (see
    /// [`crate::merge`]). `source` says which provider's identifier `id` is.
    ///
    /// The first provider that knows the title is its primary source, so a series can come
    /// back with other seasons and episodes than before when another provider answers first.
    /// What reads a title of the library again uses [`Gateway::title_from`].
    pub async fn title(
        &self,
        media_type: &str,
        source: &str,
        id: &str,
        mode: Mode,
    ) -> Result<(Title, Freshness)> {
        let media = self.media(media_type)?;
        self.check_source(media, source)?;
        let mut ids = crate::model::id(source, id);
        let mut reports = Vec::new();
        let mut titles = self.all_details(media, None, mode, &mut ids, &mut reports).await.into_iter();
        match titles.next() {
            Some(mut title) => {
                titles.for_each(|other| title.merge(other));
                self.note_served(media, &reports);
                Ok((title, freshness(reports)))
            }
            None => Err(self.unanswered(
                media,
                Some(source),
                &format!("the title with the {source} identifier {id}"),
                reports,
            )),
        }
    }

    /// One title in full as the provider called `primary` has it, which is the one the library
    /// took the title from. The other providers of the media type only fill what it leaves
    /// empty, and never its seasons or episodes, because every provider counts them its own
    /// way. When `primary` cannot be asked or does not answer, the question fails, whatever the
    /// others know, so that what is in the library stays as it is. `Error::NotFound` means that
    /// `primary` was asked with its own identifier and has no such title any more.
    ///
    /// `source` says which provider's identifier `id` is.
    pub async fn title_from(
        &self,
        media_type: &str,
        primary: &str,
        source: &str,
        id: &str,
        mode: Mode,
    ) -> Result<(Title, Freshness)> {
        let media = self.media(media_type)?;
        let runtime = self.runtime(primary).cloned().map_err(|error| Error::invalid(error.to_string()))?;
        let name = runtime.provider.info().name;
        if !has_details(runtime.provider.as_ref(), media.needs.kind) {
            return Err(Error::invalid(format!("{name} has no {}", media.plural.to_lowercase())));
        }
        self.check_source(media, source)?;
        let mut ids = crate::model::id(source, id);
        let session = self.session(&runtime, mode);
        let found = match self.unusable(&runtime).await {
            Some(report) => Err(report),
            None => match self.details(&runtime, &session, media.needs.kind, &mut ids).await {
                Ok(found) => Ok(found),
                Err(Error::NotFound(_)) if source == primary => {
                    return Err(Error::not_found(format!("the title with the {source} identifier {id}")));
                }
                Err(error) => Err(failed(&runtime, &error)),
            },
        };
        let lacks_key = matches!(&found, Err(report) if report.outcome == Outcome::NoKey);
        self.note_key_wanted(&runtime, lacks_key);
        let mut title = match found {
            Ok(title) => title,
            Err(report) => {
                let reason = report.detail.clone().unwrap_or_default();
                return Err(Error::Unavailable { reason, sources: vec![report] });
            }
        };
        let mut reports = vec![used(&session)];
        for (scheme, id) in title.ids() {
            ids.entry(scheme.clone()).or_insert_with(|| id.clone());
        }
        for other in self.all_details(media, Some(primary), mode, &mut ids, &mut reports).await {
            title.complete(other);
        }
        self.note_served(media, &reports);
        Ok((title, freshness(reports)))
    }

    /// One item below a title that is looked up on its own: an album, with its releases.
    pub async fn album(
        &self,
        media_type: &str,
        source: &str,
        id: &str,
        mode: Mode,
    ) -> Result<(Album, Freshness)> {
        let media = self.media(media_type)?;
        if media.needs.kind != Kind::Music {
            return Err(Error::invalid(format!(
                "{} have nothing below a title that is looked up on its own",
                media.plural
            )));
        }
        let mut album: Option<Album> = None;
        let mut reports = Vec::new();
        for runtime in self.ordered(&self.order(media).lookup) {
            let Some(music) = runtime.provider.music() else { continue };
            if runtime.id() != source {
                reports.push(skipped(
                    &runtime,
                    Outcome::NoIdentifier,
                    format!("it has no {source} identifiers"),
                ));
                continue;
            }
            if let Some(report) = self.unusable(&runtime).await {
                reports.push(report);
                continue;
            }
            let session = self.session(&runtime, mode);
            match music.album(&session, id).await {
                Ok(found) => {
                    reports.push(used(&session));
                    match &mut album {
                        Some(primary) => crate::merge::album(primary, found),
                        None => album = Some(found),
                    }
                }
                Err(error) => reports.push(failed(&runtime, &error)),
            }
        }
        match album {
            Some(album) => {
                self.note_served(media, &reports);
                Ok((album, freshness(reports)))
            }
            None => Err(self.unanswered(
                media,
                Some(source),
                &format!("the album with the {source} identifier {id}"),
                reports,
            )),
        }
    }

    /// The people of a title, from the first provider in the order that lists any.
    pub async fn credits(
        &self,
        media_type: &str,
        source: &str,
        id: &str,
    ) -> Result<(Vec<Credit>, Freshness)> {
        let media = self.media(media_type)?;
        self.check_source(media, source)?;
        let kind = media.needs.kind;
        let mut ids = crate::model::id(source, id);
        let mut reports = Vec::new();
        for runtime in self.ordered(&self.order(media).lookup) {
            let Some(credits) = runtime.provider.credits() else { continue };
            if let Some(report) = self.unusable(&runtime).await {
                reports.push(report);
                continue;
            }
            let session = self.session(&runtime, Mode::Normal);
            let found = match self.own_id(&runtime, &session, kind, &mut ids).await {
                Ok(own) => credits.credits(&session, kind, &own).await,
                Err(error) => Err(error),
            };
            match found {
                Ok(people) if !people.is_empty() => {
                    reports.push(used(&session));
                    self.note_served(media, &reports);
                    return Ok((people, freshness(reports)));
                }
                Ok(_) => reports.push(skipped(&runtime, Outcome::Missing, "it lists nobody")),
                Err(error) => reports.push(failed(&runtime, &error)),
            }
        }
        // A media type none of whose providers lists people has none to show.
        if reports.is_empty() || reports.iter().any(|report| report.outcome == Outcome::Missing) {
            return Ok((Vec::new(), freshness(reports)));
        }
        Err(self.unanswered(
            media,
            None,
            &format!("the people of the title with the {source} identifier {id}"),
            reports,
        ))
    }

    /// Pictures of a title, or of an item below it, from every artwork provider of the media
    /// type that can be asked, in the order of the settings. Artwork is an extra: a provider
    /// that has no key or no pictures leaves the list shorter, and only providers that could
    /// not be reached make the question fail.
    pub async fn artwork(
        &self,
        media_type: &str,
        scope: Scope,
        source: &str,
        id: &str,
    ) -> Result<(Vec<Image>, Freshness)> {
        let media = self.media(media_type)?;
        let kind = media.needs.kind;
        let order = self.order(media);
        let mut ids: Option<Ids> = None;
        let mut images: Vec<Image> = Vec::new();
        let mut reports = Vec::new();
        for runtime in self.ordered(&order.artwork) {
            let Some(artwork) = runtime.provider.artwork() else { continue };
            let Some(scheme) = artwork.artwork_scheme(kind) else { continue };
            if let Some(report) = self.unusable(&runtime).await {
                reports.push(report);
                continue;
            }
            // An item is known by its own identifier only; a title can be translated.
            let own = if scheme == source {
                Some(id.to_string())
            } else if scope == Scope::Title {
                if ids.is_none() {
                    ids = Some(self.known_ids(media, &order, source, id).await);
                }
                ids.as_ref().and_then(|ids| ids.get(scheme).cloned())
            } else {
                None
            };
            let Some(own) = own else {
                reports.push(skipped(
                    &runtime,
                    Outcome::NoIdentifier,
                    format!("no {scheme} identifier is known"),
                ));
                continue;
            };
            let session = self.session(&runtime, Mode::Normal);
            match artwork.artwork(&session, kind, scope, &own).await {
                Ok(found) if !found.is_empty() => {
                    reports.push(used(&session));
                    for image in found {
                        if images.iter().all(|known| known.url != image.url) {
                            images.push(image);
                        }
                    }
                }
                Ok(_) => reports.push(skipped(&runtime, Outcome::Missing, "it has no pictures of this")),
                Err(error) => reports.push(failed(&runtime, &error)),
            }
        }
        let unanswered =
            |report: &SourceReport| matches!(report.outcome, Outcome::Unreachable | Outcome::RateLimited);
        if images.is_empty() && reports.iter().any(unanswered) {
            let reason: Vec<String> = reports.iter().filter_map(|report| report.detail.clone()).collect();
            return Err(Error::Unavailable { reason: reason.join("; "), sources: reports });
        }
        Ok((images, freshness(reports)))
    }

    /// How the release scene and AniDB number a series: each list from the first provider of
    /// mappings that has entries for it. A series nobody maps has empty lists.
    pub async fn mappings(&self, media_type: &str, source: &str, id: &str) -> Result<(Mappings, Freshness)> {
        let media = self.media(media_type)?;
        let order = self.order(media);
        let mut ids: Option<Ids> = None;
        let mut mappings = Mappings::default();
        let mut reports = Vec::new();
        for runtime in self.ordered(&order.mappings) {
            let provider = runtime.provider.as_ref();
            if let Some(report) = self.unusable(&runtime).await {
                reports.push(report);
                continue;
            }
            let wanted: Vec<&str> = provider
                .scene_mappings()
                .map(|scene| scene.scene_scheme())
                .into_iter()
                .chain(
                    provider
                        .anime_mappings()
                        .into_iter()
                        .flat_map(|anime| anime.anime_schemes().iter().copied()),
                )
                .collect();
            if !wanted.contains(&source) && ids.is_none() {
                ids = Some(self.known_ids(media, &order, source, id).await);
            }
            let known = |scheme: &str| -> Option<String> {
                if scheme == source {
                    return Some(id.to_string());
                }
                ids.as_ref().and_then(|ids| ids.get(scheme).cloned())
            };
            let session = self.session(&runtime, Mode::Normal);
            let mut outcome: Result<bool> = Err(Error::invalid("no identifier it maps by is known"));
            if let Some(scene) = provider.scene_mappings()
                && let Some(own) = known(scene.scene_scheme())
            {
                outcome = async {
                    let numbers = scene.scene_numbers(&session, &own).await?;
                    let names = scene.scene_names(&session, &own).await?;
                    let any = !numbers.is_empty() || !names.is_empty();
                    if mappings.scene_numbers.is_empty() {
                        mappings.scene_numbers = numbers;
                    }
                    if mappings.scene_names.is_empty() {
                        mappings.scene_names = names;
                    }
                    Ok(any)
                }
                .await;
                mappings.scene_unanswered |= outcome.as_ref().is_err_and(went_unanswered);
            }
            if let Some(anime) = provider.anime_mappings()
                && let Some((scheme, own)) =
                    anime.anime_schemes().iter().find_map(|scheme| known(scheme).map(|own| (*scheme, own)))
            {
                outcome = match anime.anime(&session, scheme, &own).await {
                    Ok(entries) => {
                        let any = !entries.is_empty();
                        if mappings.anime.is_empty() {
                            mappings.anime = entries;
                        }
                        Ok(any || outcome.unwrap_or(false))
                    }
                    Err(error) => {
                        mappings.anime_unanswered |= went_unanswered(&error);
                        Err(error)
                    }
                };
            }
            match outcome {
                Ok(true) => reports.push(used(&session)),
                Ok(false) => {
                    reports.push(skipped(&runtime, Outcome::Missing, "it maps nothing for this series"))
                }
                Err(error) => reports.push(failed(&runtime, &error)),
            }
        }
        let nothing =
            mappings.scene_numbers.is_empty() && mappings.scene_names.is_empty() && mappings.anime.is_empty();
        let unanswered =
            |report: &SourceReport| matches!(report.outcome, Outcome::Unreachable | Outcome::RateLimited);
        if nothing && reports.iter().any(unanswered) {
            let reason: Vec<String> = reports.iter().filter_map(|report| report.detail.clone()).collect();
            return Err(Error::Unavailable { reason: reason.join("; "), sources: reports });
        }
        Ok((mappings, freshness(reports)))
    }

    // ----- the cache -------------------------------------------------------------------------

    pub async fn statistics(&self) -> Result<CacheStatistics> {
        let classes = self.shared.store.statistics().await?;
        let (images, image_bytes) = self.image_totals().await?;
        Ok(CacheStatistics {
            entries: classes.iter().map(|class| class.entries).sum(),
            bytes: classes.iter().map(|class| class.bytes).sum(),
            classes,
            images,
            image_bytes,
            limits: self.shared.settings.get::<MetadataSettings>().cache,
        })
    }

    /// Removes cached answers, and the pictures too when asked.
    pub async fn purge(&self, selection: &Selection, images: bool) -> Result<Purged> {
        if let Some(provider) = &selection.provider {
            self.runtime(provider)?;
        }
        let purged = Purged {
            answers: self.shared.store.purge(selection).await?,
            images: if images { self.purge_images(selection.provider.as_deref()).await? } else { 0 },
        };
        self.shared.events.publish(
            CACHE_EVENT,
            Action::Sync,
            None,
            &serde_json::json!({ "removed": purged.answers, "removedImages": purged.images }),
        );
        Ok(purged)
    }

    /// Asks the providers again for the answers that are past their time and still used, or
    /// for all of them, each with its validators. Stops early when `stop` says so.
    pub async fn refresh(
        &self,
        provider: Option<&str>,
        all: bool,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Refreshed> {
        if let Some(provider) = provider {
            self.runtime(provider)?;
        }
        let mut done = Refreshed::default();
        // A provider that asked us to stay away, or that does not answer at all, is left alone
        // for the rest of this run.
        let mut resting: BTreeSet<String> = BTreeSet::new();
        // How many questions in a row each provider has left without an answer.
        let mut silent: BTreeMap<String, u32> = BTreeMap::new();
        let mut after = 0;
        loop {
            let due = self.shared.store.due(provider, all, after, 100).await?;
            let Some(last) = due.last() else { break };
            after = last.id;
            for row in due {
                if stop() {
                    return Ok(done);
                }
                let (Ok(runtime), Some(class)) = (self.runtime(&row.provider), Class::named(&row.class))
                else {
                    continue;
                };
                if resting.contains(&row.provider) || self.unusable(runtime).await.is_some() {
                    done.failed += 1;
                    continue;
                }
                let session = self.session(runtime, Mode::Refresh).in_background();
                let accept = if class == Class::AnimeList { "*/*" } else { "application/json" };
                let outcome = match Ask::at(&row.key) {
                    Ok(ask) => session.text(class, ask.accept(accept)).await,
                    Err(error) => Err(error),
                };
                let unreachable = matches!(&outcome, Err(Error::Unreachable { .. }));
                match outcome {
                    Ok(fetched) if fetched.stale_since.is_none() => done.current += 1,
                    Ok(_) => done.failed += 1,
                    Err(Error::NotFound(_)) => done.gone += 1,
                    Err(error) => {
                        if matches!(error, Error::RateLimited { .. }) {
                            resting.insert(row.provider.clone());
                        }
                        done.failed += 1;
                    }
                }
                if unreachable {
                    let times = silent.entry(row.provider.clone()).or_default();
                    *times += 1;
                    if *times >= SILENT_TIMES {
                        resting.insert(row.provider.clone());
                    }
                } else {
                    silent.remove(&row.provider);
                }
            }
        }
        self.shared.events.publish(
            CACHE_EVENT,
            Action::Sync,
            None,
            &serde_json::json!({ "refreshed": done.current, "gone": done.gone, "failed": done.failed }),
        );
        Ok(done)
    }

    /// Housekeeping: removes what the limits of the settings no longer allow.
    pub async fn prune(&self) -> Result<String> {
        let limits = self.shared.settings.get::<MetadataSettings>().cache;
        let day = std::time::Duration::from_secs(24 * 3600);
        let megabyte = 1024 * 1024;
        let (answers, bytes) = self
            .shared
            .store
            .prune(day * limits.keep_stale_days, u64::from(limits.max_megabytes) * megabyte)
            .await?;
        let bad = self.remove_bad_images().await?;
        let pictures = bad
            + self
                .prune_images(day * limits.image_keep_days, u64::from(limits.image_max_megabytes) * megabyte)
                .await?;
        if answers > 0 || pictures > 0 {
            self.shared.events.publish(
                CACHE_EVENT,
                Action::Sync,
                None,
                &serde_json::json!({ "removed": answers, "removedImages": pictures }),
            );
        }
        Ok(format!(
            "removed {answers} cached answers ({bytes} bytes) and {pictures} pictures, {bad} of them damaged or missing"
        ))
    }

    // ----- for the health page ---------------------------------------------------------------

    /// How many series of the library take their seasons and episodes from a provider that
    /// needs a key and has none, by the name of the provider. They are not read again until
    /// there is a key. TheTVDB is left out: the module for series has a message of its own about
    /// it, which also counts a key that was refused.
    pub async fn series_without_key(&self) -> Result<Vec<(&'static str, usize)>> {
        let mut lacking: BTreeMap<&'static str, usize> = BTreeMap::new();
        for runtime in &self.runtimes {
            if !runtime.configured()
                && runtime.id() != crate::providers::tvdb::ID
                && runtime.provider.series().is_some()
                && !self.shared.copies.can_answer(runtime.id()).await
            {
                lacking.insert(runtime.id(), 0);
            }
        }
        let types: Vec<&str> = self
            .media
            .iter()
            .filter(|media| media.needs.kind == Kind::Series)
            .map(|media| media.id.as_str())
            .collect();
        let mut after = 0;
        while !lacking.is_empty() {
            let page: Vec<(i64, serde_json::Value)> = title::Entity::find()
                .select_only()
                .columns([title::Column::Id, title::Column::Data])
                .filter(title::Column::MediaType.is_in(types.iter().copied()))
                .filter(title::Column::Id.gt(after))
                .order_by_asc(title::Column::Id)
                .limit(200)
                .into_tuple()
                .all(self.shared.db.conn())
                .await?;
            let Some((last, _)) = page.last() else { break };
            after = *last;
            // A series brought over from another application does not say where it is from, but
            // its episodes carry the identifiers of the provider.
            let mut unsaid = Vec::new();
            for (id, data) in &page {
                match data["sources"][0].as_str() {
                    Some(source) => {
                        if let Some(count) = lacking.get_mut(source) {
                            *count += 1;
                        }
                    }
                    None => unsaid.push(*id),
                }
            }
            for (provider, count) in &mut lacking {
                let titles: Vec<i64> = item::Entity::find()
                    .select_only()
                    .column(item::Column::TitleId)
                    .distinct()
                    .filter(item::Column::TitleId.is_in(unsaid.iter().copied()))
                    .filter(item::Column::ForeignId.starts_with(format!("{provider}:")))
                    .into_tuple()
                    .all(self.shared.db.conn())
                    .await?;
                *count += titles.len();
            }
        }
        let name = |id: &str| self.runtime(id).map(|runtime| runtime.provider.info().name);
        Ok(lacking
            .into_iter()
            .filter(|(_, count)| *count > 0)
            .filter_map(|(id, count)| Some((name(id).ok()?, count)))
            .collect())
    }

    /// Media types in use none of whose providers of details can be asked, each with why.
    /// A type is in use when the library holds titles of it, or when a question about it
    /// went unanswered for that reason since the application started.
    pub async fn starving(&self) -> Vec<(MediaType, Vec<String>)> {
        let mut out = Vec::new();
        for media in &self.media {
            let providers = self.ordered(&self.order(media).lookup);
            let mut reasons = Vec::new();
            for runtime in &providers {
                if let Some(report) = self.lacks_key(runtime)
                    && !self.shared.copies.can_answer(runtime.id()).await
                {
                    reasons.extend(report.detail);
                }
            }
            if reasons.len() < providers.len() {
                continue;
            }
            let asked = self.starved.lock().unwrap_or_else(|e| e.into_inner()).contains(&media.id);
            if asked || self.has_titles(&media.id).await {
                out.push((media.clone(), reasons));
            }
        }
        out
    }

    async fn has_titles(&self, media_type: &str) -> bool {
        let found = title::Entity::find()
            .filter(title::Column::MediaType.eq(media_type))
            .one(self.shared.db.conn())
            .await;
        matches!(found, Ok(Some(_)))
    }

    /// Providers that ask for a contact and were asked without one, while none is set.
    pub fn asked_without_contact(&self) -> Vec<&'static str> {
        if !self.shared.settings.get::<MetadataSettings>().contact.trim().is_empty() {
            return Vec::new();
        }
        self.runtimes
            .iter()
            .filter(|runtime| {
                runtime.provider.info().asks_for_contact && runtime.state().contact_missed_at.is_some()
            })
            .map(|runtime| runtime.provider.info().name)
            .collect()
    }

    /// Providers that refused the key they were given.
    pub fn refused_keys(&self) -> Vec<&'static str> {
        self.runtimes
            .iter()
            .filter(|runtime| runtime.state().key_rejected)
            .map(|runtime| runtime.provider.info().name)
            .collect()
    }
}

impl From<&Needs> for SourceOrder {
    fn from(needs: &Needs) -> Self {
        Self {
            lookup: needs.lookup.clone(),
            artwork: needs.artwork.clone(),
            mappings: needs.mappings.clone(),
        }
    }
}
