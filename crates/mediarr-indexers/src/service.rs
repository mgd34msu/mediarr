//! The indexer service: the indexers a user added, their schema, tests, searches across them,
//! downloads through them, and what they did (history, statistics, status).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use aws_lc_rs::{aead, hmac};
use chrono::{DateTime, Utc};
use mediarr_core::error::{Error, Result};
use mediarr_core::events::{Action, EventBus};
use mediarr_core::settings::{Section, SettingsStore};
use mediarr_core::tags::{Tags, replace_links};
use mediarr_core::text;
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::{Expr, OnConflict};
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use sha1::Digest;
use utoipa::ToSchema;

use crate::cardigann::definition::Definition;
use crate::cardigann::engine::{Cardigann, CardigannSettings, SettingValue, definition_info};
use crate::cardigann::{self, Entry};
use crate::categories::{self, Category};
use crate::http::{FlareSolverr, HttpError, HttpRequest, HttpResponse, IndexerHttp, PROXY_SIGN_IN};
use crate::indexer::{
    self, FeedPosition, FetchResult, Indexer, IndexerError, IndexerInfo, LibrarySearch, Session,
};
use crate::model::{Capabilities, Privacy, Protocol, Release, SearchParam};
use crate::native::{self, NativeSettings};
use crate::newznab::{self, Newznab, NewznabSettings};
use crate::search::{SearchQuery, SearchType};
use crate::store::{
    BackOff, app_profile, indexer as indexer_row, indexer_feed, indexer_history, indexer_proxy,
    indexer_status,
};
use mediarr_http::{OutboundProxy, ProxyKind, Url};

/// The kind of resource indexers are, for tags and events.
pub const RESOURCE: &str = "indexer";

/// The generic implementations an indexer can have; the native ones are in [`native::all`].
pub const IMPLEMENTATIONS: &[&str] = &["Cardigann", "Newznab", "Torznab"];

/// Whether an implementation name is one an indexer can have.
pub fn is_implementation(name: &str) -> bool {
    IMPLEMENTATIONS.contains(&name) || native::find(name).is_some()
}

/// Settings of the indexer service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct IndexerSettings {
    /// How long a search waits for an indexer, in seconds.
    pub search_timeout_secs: u32,
    /// How long the history of searches and grabs is kept, in days; 0 keeps it for ever.
    pub history_retention_days: u32,
}

impl Default for IndexerSettings {
    fn default() -> Self {
        Self { search_timeout_secs: 100, history_retention_days: 30 }
    }
}

impl Section for IndexerSettings {
    const KEY: &'static str = "indexers";

    fn validate(&self) -> std::result::Result<(), String> {
        if !(5..=600).contains(&self.search_timeout_secs) {
            return Err("the search timeout is 5 to 600 seconds".into());
        }
        if self.history_retention_days > 3650 {
            return Err("history is kept for at most 3650 days".into());
        }
        Ok(())
    }
}

/// A media type's use of the indexers: the categories its searches ask for. A media type puts
/// one into its declarations; the indexers it can use are those with any of these categories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexerUse {
    pub categories: Vec<u32>,
    /// The indexer setting that can narrow the categories for this media type, such as
    /// `movieCategories`.
    pub setting: &'static str,
}

// ----- resources ----------------------------------------------------------------------------

/// One setting of an indexer, by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldValue {
    pub name: String,
    #[schema(value_type = serde_json::Value)]
    pub value: Json,
}

/// An option of a select field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FieldOption {
    pub value: String,
    pub name: String,
}

/// A setting an indexer asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SchemaField {
    pub name: String,
    pub label: String,
    /// `textbox`, `password`, `number`, `checkbox`, `select`, `multiselect` (its value a list of
    /// option values) or `info`.
    #[serde(rename = "type")]
    pub kind: String,
    #[schema(value_type = serde_json::Value)]
    pub value: Json,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<FieldOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help_text: Option<String>,
    pub advanced: bool,
    /// A secret, shown as dots and left out of logs.
    pub secret: bool,
}

impl SchemaField {
    pub fn new(name: &str, label: &str, kind: &str, value: Json) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            kind: kind.into(),
            value,
            options: Vec::new(),
            help_text: None,
            advanced: false,
            secret: false,
        }
    }

    pub fn help(mut self, text: &str) -> Self {
        self.help_text = Some(text.into());
        self
    }

    pub fn advanced(mut self) -> Self {
        self.advanced = true;
        self
    }

    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    pub fn options(mut self, options: Vec<FieldOption>) -> Self {
        self.options = options;
        self
    }
}

/// What an indexer can search for, as the interface shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitiesResource {
    pub limits_max: Option<u32>,
    pub limits_default: Option<u32>,
    pub supports_raw_search: bool,
    pub search_params: Vec<SearchParam>,
    pub tv_search_params: Vec<SearchParam>,
    pub movie_search_params: Vec<SearchParam>,
    pub music_search_params: Vec<SearchParam>,
    pub book_search_params: Vec<SearchParam>,
    pub categories: Vec<Category>,
}

impl From<&Capabilities> for CapabilitiesResource {
    fn from(c: &Capabilities) -> Self {
        Self {
            limits_max: c.limits_max,
            limits_default: c.limits_default,
            supports_raw_search: c.supports_raw_search,
            search_params: c.search.clone(),
            tv_search_params: c.tv_search.clone(),
            movie_search_params: c.movie_search.clone(),
            music_search_params: c.music_search.clone(),
            book_search_params: c.book_search.clone(),
            categories: c.categories.clone(),
        }
    }
}

/// An indexer that can be added: a definition, or a Newznab or Torznab preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IndexerSchema {
    pub implementation: String,
    pub definition: Option<String>,
    pub name: String,
    pub description: String,
    pub language: String,
    pub protocol: Protocol,
    pub privacy: Privacy,
    pub links: Vec<String>,
    pub supports_rss: bool,
    pub supports_search: bool,
    pub supports_redirect: bool,
    pub supports_pagination: bool,
    pub capabilities: CapabilitiesResource,
    pub fields: Vec<SchemaField>,
    /// Where the definition comes from: `bundled`, `custom`, or `preset`.
    pub source: String,
}

/// How an indexer has been doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IndexerStatus {
    pub indexer_id: i64,
    pub initial_failure: Option<DateTime<Utc>>,
    pub most_recent_failure: Option<DateTime<Utc>>,
    pub escalation_level: i32,
    pub disabled_till: Option<DateTime<Utc>>,
    pub message: Option<String>,
}

/// An indexer a user added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IndexerResource {
    pub id: i64,
    pub name: String,
    pub implementation: String,
    pub definition: Option<String>,
    pub enable: bool,
    pub redirect: bool,
    pub priority: i32,
    pub app_profile_id: i64,
    pub protocol: Protocol,
    pub privacy: Privacy,
    pub language: String,
    pub description: String,
    pub site_link: String,
    pub links: Vec<String>,
    pub supports_rss: bool,
    pub supports_search: bool,
    pub supports_redirect: bool,
    pub supports_pagination: bool,
    pub capabilities: CapabilitiesResource,
    pub fields: Vec<SchemaField>,
    pub tags: Vec<i64>,
    pub added: DateTime<Utc>,
    pub status: Option<IndexerStatus>,
    /// Set when the definition the indexer was added from is no longer available.
    pub definition_missing: bool,
}

/// What is sent to add or change an indexer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IndexerInput {
    pub name: String,
    pub implementation: String,
    #[serde(default)]
    pub definition: Option<String>,
    #[serde(default = "yes")]
    pub enable: bool,
    #[serde(default)]
    pub redirect: bool,
    #[serde(default = "default_priority")]
    pub priority: i32,
    #[serde(default)]
    pub app_profile_id: Option<i64>,
    #[serde(default)]
    pub fields: Vec<FieldValue>,
    #[serde(default)]
    pub tags: Vec<i64>,
}

fn yes() -> bool {
    true
}

fn default_priority() -> i32 {
    25
}

/// The outcome of a test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IndexerTestResult)]
pub struct TestResult {
    pub ok: bool,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<FieldProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FieldProblem {
    pub field: String,
    pub message: String,
}

/// A release found by a search, with the indexer that found it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseResource {
    #[serde(flatten)]
    pub release: Release,
    pub indexer_id: i64,
    pub indexer: String,
    pub protocol: Protocol,
    pub privacy: Privacy,
    pub indexer_priority: i32,
    pub age: i64,
    pub age_hours: f64,
    pub leechers: Option<i32>,
    /// The address the file is fetched through Mediarr, for the search page and feed clients.
    pub proxied_download_url: Option<String>,
    pub file_name: String,
}

/// How a search went on one indexer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IndexerOutcome {
    pub indexer_id: i64,
    pub indexer: String,
    pub releases: usize,
    pub elapsed_ms: i64,
    pub error: Option<String>,
    /// Why the indexer was not asked at all.
    pub skipped: Option<String>,
}

/// The releases of a search across indexers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub releases: Vec<ReleaseResource>,
    pub indexers: Vec<IndexerOutcome>,
}

/// Why a search is made: it decides which indexers take part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SearchMode {
    /// A person searching.
    Interactive,
    /// A media type looking for something it wants.
    Automatic,
    /// A media type reading the newest releases.
    Rss,
}

/// A search across indexers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchRequest {
    pub query: SearchQuery,
    /// The indexers to ask; empty asks every enabled one.
    #[serde(default)]
    pub indexer_ids: Vec<i64>,
    #[serde(default = "interactive")]
    pub mode: SearchMode,
}

fn interactive() -> SearchMode {
    SearchMode::Interactive
}

/// A file fetched through an indexer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Download {
    Magnet(String),
    File { data: Vec<u8>, content_type: String, file_name: String },
}

/// An entry of the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRecord {
    pub id: i64,
    pub indexer_id: i64,
    pub date: DateTime<Utc>,
    /// `query`, `rss`, `grab`, `auth`, or `info` when the indexer's capabilities were read.
    /// Another value comes from a newer version and is an unknown event.
    pub event_type: String,
    pub successful: bool,
    pub source: String,
    pub query: Option<String>,
    pub query_type: Option<String>,
    pub categories: Option<String>,
    pub results: Option<i32>,
    pub elapsed_ms: Option<i64>,
    pub title: Option<String>,
    pub message: Option<String>,
}

impl From<indexer_history::Model> for HistoryRecord {
    fn from(m: indexer_history::Model) -> Self {
        Self {
            id: m.id,
            indexer_id: m.indexer_id,
            date: m.date,
            event_type: m.event_type,
            successful: m.successful,
            source: m.source,
            query: m.query,
            query_type: m.query_type,
            categories: m.categories,
            results: m.results,
            elapsed_ms: m.elapsed_ms,
            title: m.title,
            message: m.message,
        }
    }
}

/// A page of the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub page: u64,
    pub page_size: u64,
    pub total_records: u64,
    pub records: Vec<HistoryRecord>,
}

/// What one indexer did in a period.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IndexerStats {
    pub indexer_id: i64,
    pub indexer_name: String,
    pub average_response_time: i64,
    pub average_grab_response_time: i64,
    pub number_of_queries: i64,
    pub number_of_grabs: i64,
    pub number_of_rss_queries: i64,
    pub number_of_auth_queries: i64,
    pub number_of_failed_queries: i64,
    pub number_of_failed_grabs: i64,
    pub number_of_failed_rss_queries: i64,
    pub number_of_failed_auth_queries: i64,
}

/// Queries and grabs by where they came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceStats {
    pub source: String,
    pub number_of_queries: i64,
    pub number_of_grabs: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub indexers: Vec<IndexerStats>,
    pub sources: Vec<SourceStats>,
}

/// Which kinds of search an indexer takes part in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AppProfile {
    pub id: i64,
    pub name: String,
    pub enable_rss: bool,
    pub enable_automatic_search: bool,
    pub enable_interactive_search: bool,
    pub minimum_seeders: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppProfileInput {
    pub name: String,
    #[serde(default = "yes")]
    pub enable_rss: bool,
    #[serde(default = "yes")]
    pub enable_automatic_search: bool,
    #[serde(default = "yes")]
    pub enable_interactive_search: bool,
    #[serde(default = "one")]
    pub minimum_seeders: i32,
}

fn one() -> i32 {
    1
}

impl From<app_profile::Model> for AppProfile {
    fn from(m: app_profile::Model) -> Self {
        Self {
            id: m.id,
            name: m.name,
            enable_rss: m.enable_rss,
            enable_automatic_search: m.enable_automatic_search,
            enable_interactive_search: m.enable_interactive_search,
            minimum_seeders: m.minimum_seeders,
        }
    }
}

/// A proxy indexer requests go through.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProxyResource {
    pub id: i64,
    pub name: String,
    pub implementation: String,
    pub fields: Vec<SchemaField>,
    pub tags: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProxyInput {
    pub name: String,
    pub implementation: String,
    #[serde(default)]
    pub fields: Vec<FieldValue>,
    #[serde(default)]
    pub tags: Vec<i64>,
}

// ----- fields -------------------------------------------------------------------------------

fn info_text(kind: &str, name: &str) -> (String, String) {
    match kind {
        "info_cookie" => (
            "How to get the cookie".into(),
            "Log in to the site in your browser (tick Remember me if it has one), open the search page, open the browser's developer tools (F12), \
             reload the page, select the first request in the Network tab and copy the whole value of the cookie request header here."
                .into(),
        ),
        "info_useragent" => (
            "How to get the user agent".into(),
            "In the same request the cookie was copied from, copy the whole value of the user-agent request header here.".into(),
        ),
        "info_flaresolverr" => (
            "Cloudflare".into(),
            "This site may be behind Cloudflare's DDoS protection. If searches fail with a challenge, add a FlareSolverr indexer proxy and give it a tag this indexer has too."
                .into(),
        ),
        "info_category_8000" => (
            format!("About {name} categories"),
            format!("{name} does not give categories with its results; they are all filed under Other (8000)."),
        ),
        _ => ("Information".into(), String::new()),
    }
}

fn common_fields(protocol: Protocol) -> Vec<SchemaField> {
    let mut out = vec![
        SchemaField::new("queryLimit", "Query limit", "number", Json::Null)
            .help(
                "The most requests for releases sent to the indexer in one limits period; empty for no limit",
            )
            .advanced(),
        SchemaField::new("grabLimit", "Grab limit", "number", Json::Null)
            .help("The most grabs from the indexer in one limits period; empty for no limit")
            .advanced(),
        SchemaField::new("limitsUnit", "Limits period", "select", json!("day"))
            .options(vec![
                FieldOption { value: "day".into(), name: "Day".into() },
                FieldOption { value: "hour".into(), name: "Hour".into() },
            ])
            .advanced(),
    ];
    if protocol == Protocol::Torrent {
        out.extend([
            SchemaField::new("minimumSeeders", "Minimum seeders", "number", Json::Null)
                .help("Releases with fewer seeders are left out of automatic searches; empty uses the app profile's")
                .advanced(),
            SchemaField::new("seedRatio", "Seed ratio", "number", Json::Null).help("The ratio a torrent should reach before it is stopped; empty uses the download client's").advanced(),
            SchemaField::new("seedTime", "Seed time", "number", Json::Null).help("Minutes a torrent should be seeded before it is stopped; empty uses the download client's").advanced(),
            SchemaField::new("packSeedTime", "Season pack seed time", "number", Json::Null).help("Minutes a season pack should be seeded; empty uses the seed time").advanced(),
            SchemaField::new("preferMagnetUrl", "Prefer magnet links", "checkbox", json!(false)).help("Take the magnet link where a release has both: in the indexer's feed, and in Mediarr's own grabs even when the download client prefers torrent files").advanced(),
            SchemaField::new("rejectBlocklistedTorrentHashesWhileGrabbing", "Reject blocklisted torrent hashes while grabbing", "checkbox", json!(true))
                .help("A torrent whose info hash is on the blocklist is refused when it is grabbed, even when the indexer gave it another name")
                .advanced(),
            SchemaField::new("requiredFlags", "Required flags", "multiselect", json!([]))
                .options(REQUIRED_FLAGS.iter().map(|(value, name)| FieldOption { value: (*value).into(), name: (*name).into() }).collect())
                .help("A release must carry at least one of these flags to be grabbed automatically; none chosen allows every release")
                .advanced(),
        ]);
    }
    out.push(
        SchemaField::new(DOWNLOAD_CLIENT_FIELD, "Download client", "select", json!("0"))
            .options(vec![FieldOption { value: "0".into(), name: "Any".into() }])
            .help("The download client releases from this indexer are sent to; any picks one as usual")
            .advanced(),
    );
    out.extend(media_fields());
    out
}

/// The setting naming the download client an indexer's releases go to; the server lists the
/// download clients as its options.
pub const DOWNLOAD_CLIENT_FIELD: &str = "downloadClientId";

/// The flags a release can be required to carry: Mediarr's names, the same for every kind of
/// media; the ones only movie trackers set say so.
pub const REQUIRED_FLAGS: &[(&str, &str)] = &[
    ("Freeleech", "Freeleech"),
    ("Halfleech", "Halfleech"),
    ("DoubleUpload", "Double upload"),
    ("Internal", "Internal"),
    ("Scene", "Scene"),
    ("Freeleech75", "Freeleech 75%"),
    ("Freeleech25", "Freeleech 25%"),
    ("Nuked", "Nuked"),
    ("PTP_Golden", "Golden (PassThePopcorn, movies)"),
    ("PTP_Approved", "Approved (PassThePopcorn, movies)"),
    ("AHD_Internal", "Internal (AvistaZ family, movies)"),
    ("AHD_UserRelease", "User release (AvistaZ family, movies)"),
];

/// The languages a release marked MULTI can be taken to hold.
pub const MULTI_LANGUAGES: &[&str] = &[
    "English",
    "French",
    "Spanish",
    "German",
    "Italian",
    "Danish",
    "Dutch",
    "Japanese",
    "Icelandic",
    "Chinese",
    "Russian",
    "Polish",
    "Vietnamese",
    "Swedish",
    "Norwegian",
    "Finnish",
    "Turkish",
    "Portuguese",
    "Flemish",
    "Greek",
    "Korean",
    "Hungarian",
    "Hebrew",
    "Lithuanian",
    "Czech",
    "Hindi",
    "Romanian",
    "Thai",
    "Bulgarian",
    "Portuguese (Brazil)",
    "Arabic",
    "Ukrainian",
    "Persian",
    "Bengali",
    "Slovak",
    "Latvian",
    "Spanish (Latino)",
    "Catalan",
    "Croatian",
    "Serbian",
    "Bosnian",
    "Estonian",
    "Tamil",
    "Indonesian",
    "Telugu",
    "Macedonian",
    "Slovenian",
    "Malayalam",
    "Kannada",
    "Albanian",
    "Afrikaans",
    "Marathi",
    "Tagalog",
    "Urdu",
    "Romansh",
    "Mongolian",
    "Georgian",
    "Irish",
    "Azerbaijani",
    "Uzbek",
    "Malay",
    "Original",
];

/// What a finished download may hold before it is failed instead of waiting for a person
/// (upstream's `FailDownloads`); the values are upstream's.
pub const FAIL_DOWNLOADS: &[(&str, &str)] = &[("0", "Executables"), ("1", "Potentially dangerous files")];

/// The settings of how Mediarr's own movies, series and music use the indexer.
fn media_fields() -> Vec<SchemaField> {
    let family = |low: u32, high: u32| -> Vec<FieldOption> {
        categories::STANDARD
            .iter()
            .filter(|(id, _)| (low..high).contains(id))
            .map(|(id, name)| FieldOption { value: id.to_string(), name: (*name).to_string() })
            .collect()
    };
    vec![
        SchemaField::new("movieCategories", "Movie categories", "multiselect", json!([]))
            .options(family(2000, 3000))
            .help("The categories movies are searched in on this indexer; none chosen searches every movie category")
            .advanced(),
        SchemaField::new("tvCategories", "Series categories", "multiselect", json!([]))
            .options(family(5000, 6000))
            .help("The categories series are searched in on this indexer; none chosen searches every TV category")
            .advanced(),
        SchemaField::new("animeCategories", "Anime categories", "multiselect", json!([]))
            .options(family(5000, 6000))
            .help("The categories anime series are searched in on this indexer; none chosen uses the series categories. The regular check for new releases asks for both")
            .advanced(),
        SchemaField::new("animeStandardFormatSearch", "Anime standard format search", "checkbox", json!(true))
            .help("Search anime by season and episode number as well as by absolute number")
            .advanced(),
        SchemaField::new("musicCategories", "Music categories", "multiselect", json!([]))
            .options(family(3000, 4000))
            .help("The categories music is searched in on this indexer; none chosen searches every audio category")
            .advanced(),
        SchemaField::new("removeYear", "Remove year", "checkbox", json!(false))
            .help("Leave the year out of movie searches by name")
            .advanced(),
        SchemaField::new("earlyReleaseLimit", "Early download limit", "number", Json::Null)
            .help("Days before a release date that a release from this indexer is grabbed automatically; empty for no limit")
            .advanced(),
        SchemaField::new("seasonSearchMaximumSingleEpisodeAge", "Season search maximum single episode age", "number", Json::Null)
            .help("Days after which a season of a series is searched only as a season pack, not episode by episode; empty for no limit")
            .advanced(),
        SchemaField::new("multiLanguages", "Multi languages", "multiselect", json!([]))
            .options(MULTI_LANGUAGES.iter().map(|name| FieldOption { value: (*name).into(), name: (*name).into() }).collect())
            .help("The languages a release marked MULTI from this indexer holds")
            .advanced(),
        SchemaField::new("failDownloads", "Fail downloads", "multiselect", json!([]))
            .options(FAIL_DOWNLOADS.iter().map(|(value, name)| FieldOption { value: (*value).into(), name: (*name).into() }).collect())
            .help("A finished download holding any of these is failed, blocklisted and searched for again, instead of waiting for a person")
            .advanced(),
    ]
}

/// Whether a setting a definition declares as plain text holds a secret, going by its name:
/// definitions ask for keys, tokens, second-factor codes and even passwords as text.
fn holds_secret(name: &str) -> bool {
    const PARTS: &[&str] = &["2fa", "cookie", "csrf", "key", "otp", "pass", "secret", "token"];
    let name = name.to_ascii_lowercase();
    PARTS.iter().any(|part| name.contains(part))
        || name.split(['_', '-']).any(|word| matches!(word, "pid" | "pin"))
}

/// The fields of a Cardigann definition.
pub fn cardigann_fields(def: &Definition) -> Vec<SchemaField> {
    let mut out = Vec::new();
    let links: Vec<FieldOption> =
        def.links.iter().map(|l| FieldOption { value: l.clone(), name: l.clone() }).collect();
    out.push(
        SchemaField::new(
            "baseUrl",
            "Base URL",
            "select",
            json!(def.links.first().cloned().unwrap_or_default()),
        )
        .options(links)
        .help("The address of the site to use"),
    );
    for s in &def.settings {
        let label = s.label.clone().unwrap_or_else(|| s.name.clone());
        let field = match s.kind.as_str() {
            "text" => {
                let mut f = SchemaField::new(
                    &s.name,
                    &label,
                    "textbox",
                    json!(s.default.clone().unwrap_or_default()),
                );
                if holds_secret(&s.name) {
                    f = f.secret();
                }
                f
            }
            "password" => SchemaField::new(&s.name, &label, "password", json!("")).secret(),
            "checkbox" => SchemaField::new(
                &s.name,
                &label,
                "checkbox",
                json!(s.default.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("true"))),
            ),
            "select" => {
                let options: Vec<FieldOption> = s
                    .options
                    .iter()
                    .map(|(k, v)| FieldOption { value: k.clone(), name: v.clone() })
                    .collect();
                let default = s
                    .default
                    .as_ref()
                    .and_then(|d| {
                        s.options
                            .iter()
                            .find(|(k, _)| k == d)
                            .or_else(|| s.options.iter().find(|(k, _)| k.eq_ignore_ascii_case(d)))
                    })
                    .or(s.options.first())
                    .map(|(k, _)| k.clone())
                    .unwrap_or_default();
                SchemaField::new(&s.name, &label, "select", json!(default)).options(options)
            }
            "info" => SchemaField::new(&s.name, &label, "info", json!(s.default.clone().unwrap_or_default())),
            kind if kind.starts_with("info_") => {
                let (l, v) = info_text(kind, &def.name);
                SchemaField::new(&s.name, &l, "info", json!(v))
            }
            _ => continue,
        };
        out.push(field);
    }
    if def.login.as_ref().is_some_and(|l| l.captcha.is_some()) {
        out.push(
            SchemaField::new(CAPTCHA_FIELD, "Captcha", "textbox", json!(""))
                .help("The text of the picture the site shows when signing in"),
        );
    }
    out.extend(common_fields(Protocol::Torrent));
    out
}

/// What is known of an indexer whose definition cannot be bundled: the settings that every
/// indexer with a definition has. None for any other definition.
pub fn unbundled_schema(id: &str) -> Option<IndexerSchema> {
    if !cardigann::NOT_BUNDLED.contains(&id) {
        return None;
    }
    let mut fields = vec![SchemaField::new("baseUrl", "Base URL", "textbox", json!(""))];
    fields.extend(common_fields(Protocol::Torrent));
    Some(IndexerSchema {
        implementation: "Cardigann".into(),
        definition: Some(id.into()),
        name: id.into(),
        description: cardigann::missing_definition(id),
        language: String::new(),
        protocol: Protocol::Torrent,
        privacy: Privacy::Private,
        links: Vec::new(),
        supports_rss: false,
        supports_search: false,
        supports_redirect: false,
        supports_pagination: false,
        capabilities: CapabilitiesResource::from(&Capabilities::default()),
        fields,
        source: "custom".into(),
    })
}

/// The fields of a Newznab or Torznab indexer.
pub fn newznab_fields(protocol: Protocol, base_url: &str, api_path: &str) -> Vec<SchemaField> {
    let mut out = vec![
        SchemaField::new("baseUrl", "URL", "textbox", json!(base_url)),
        SchemaField::new("apiPath", "API path", "textbox", json!(api_path))
            .help("Where the API is below the URL, usually /api")
            .advanced(),
        SchemaField::new("apiKey", "API key", "textbox", json!("")).secret(),
        SchemaField::new("additionalParameters", "Additional parameters", "textbox", json!(""))
            .help("Added to every request, written as &name=value")
            .advanced(),
        SchemaField::new("vipExpiration", "VIP expiration", "textbox", json!(""))
            .help("The date (yyyy-mm-dd) the account's VIP status ends, to be warned before it does"),
    ];
    out.extend(common_fields(protocol));
    out
}

/// Newznab and Torznab indexers that can be added with their address filled in.
pub const NEWZNAB_PRESETS: &[(&str, &str, &str, &[u32])] = &[
    ("abNZB", "https://abnzb.com", "/api", &[2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("altHUB", "https://api.althub.co.za", "/api", &[2000, 3000, 4000, 5000, 7000]),
    ("AnimeTosho (Usenet)", "https://feed.animetosho.org", "/api", &[2020, 5070]),
    ("DOGnzb", "https://api.dognzb.cr", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("DrunkenSlug", "https://drunkenslug.com", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000]),
    ("GingaDADDY", "https://www.gingadaddy.com", "/api", &[]),
    ("Miatrix", "https://www.miatrix.com", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("Newz69", "https://newz69.keagaming.com", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("NinjaCentral", "https://ninjacentral.co.za", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("Nzb.life", "https://api.nzb.life", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("NZBCat", "https://nzb.cat", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000]),
    ("NZBFinder", "https://nzbfinder.ws", "/api", &[2000, 3000, 5000, 6000, 7000]),
    ("NZBgeek", "https://api.nzbgeek.info", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("NzbNoob", "https://www.nzbnoob.com", "/api", &[2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("NZBNDX", "https://www.nzbndx.com", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("NzbPlanet", "https://api.nzbplanet.net", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000]),
    ("NZBStars", "https://nzbstars.com", "/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000]),
    ("Tabula Rasa", "https://www.tabula-rasa.pw", "/api/v1/api", &[1000, 2000, 3000, 4000, 5000, 6000, 7000]),
];

fn preset_caps(cats: &[u32]) -> Capabilities {
    let mut map = categories::CategoryMap::new();
    for c in cats {
        if let Some(cat) = categories::standard(*c) {
            map.add(&c.to_string(), cat, None);
        }
    }
    Capabilities { search: vec![SearchParam::Q], categories: map.tree(false), ..Capabilities::default() }
}

fn field_text(fields: &[FieldValue], name: &str) -> Option<String> {
    fields.iter().find(|f| f.name == name).and_then(|f| match &f.value {
        Json::String(s) => Some(s.clone()),
        Json::Number(n) => Some(n.to_string()),
        Json::Bool(b) => Some(b.to_string()),
        _ => None,
    })
}

fn fields_from_json(settings: &Json) -> Vec<FieldValue> {
    settings
        .as_object()
        .map(|o| o.iter().map(|(k, v)| FieldValue { name: k.clone(), value: v.clone() }).collect())
        .unwrap_or_default()
}

/// Puts stored values into a schema's fields; secrets are not sent back.
fn fill(mut schema: Vec<SchemaField>, values: &[FieldValue]) -> Vec<SchemaField> {
    for f in &mut schema {
        if let Some(v) = values.iter().find(|v| v.name == f.name)
            && f.kind != "info"
        {
            f.value = if f.secret && v.value.as_str().is_some_and(|s| !s.is_empty()) {
                json!(SECRET_MASK)
            } else {
                v.value.clone()
            };
        }
    }
    schema
}

/// Sent in place of a stored secret, and taken to mean "keep the stored one".
pub const SECRET_MASK: &str = "********";

// ----- the service --------------------------------------------------------------------------

/// The definitions that can be used: the bundled ones and those the user put in the custom
/// definitions folder.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    entries: BTreeMap<String, Entry>,
}

impl Catalog {
    pub fn new(custom: Vec<(String, String)>) -> Self {
        let mut entries = cardigann::with_custom(custom);
        // A custom file that cannot be read must not take the indexers of the bundled
        // definition it was meant to correct out of use.
        for (file, bundled) in cardigann::bundled() {
            let Some(entry) = entries.get_mut(file).filter(|e| e.custom) else { continue };
            if let Err(e) = &entry.definition {
                tracing::warn!(file = %e.file, problems = %e.problems.join("; "), "a custom definition does not follow the schema; the bundled one is used");
                *entry = bundled.clone();
            }
        }
        Self { entries }
    }

    /// A definition by the name it is offered under, its file name. The name with its ending
    /// and the id written in the definition are taken too.
    fn entry(&self, name: &str) -> Option<&Entry> {
        let has_id = |e: &&Entry| e.definition.as_ref().is_ok_and(|d| d.id == name);
        self.entries
            .get(name)
            .or_else(|| self.entries.get(name.strip_suffix(".yml")?))
            .or_else(|| self.entries.values().filter(has_id).max_by_key(|e| e.custom))
    }

    pub fn get(&self, id: &str) -> Option<Arc<Definition>> {
        self.entry(id).and_then(|e| e.definition.as_ref().ok().cloned())
    }

    /// The file name a definition is stored under, whichever of its names it is asked by.
    fn file_of(&self, id: &str) -> Option<String> {
        self.entry(id).map(|e| e.file.clone())
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }
}

/// A built indexer with the row it was built from.
type LiveIndexer = (indexer_row::Model, Arc<dyn Indexer>);

/// How long the login a captcha was fetched for is kept for its answer.
const CAPTCHA_KEPT: Duration = Duration::from_secs(10 * 60);

/// The setting a Cardigann login reads the answer to its captcha from.
const CAPTCHA_FIELD: &str = "cardigannCaptcha";

/// A login a captcha was fetched for, until the indexer with its answer is saved.
struct CaptchaLogin {
    definition: String,
    site: Url,
    /// Holds the login page the captcha belongs to, and the session it was given.
    account: Account,
    fetched: std::time::Instant,
}

/// The client one indexer asks its site with, and so its session there: a cookie store of its
/// own, kept while it stays signed in to the same site as the same user.
#[derive(Clone)]
struct Account {
    /// [`Indexers::account_of`] the settings the session was made with.
    signed_in_as: Json,
    http: IndexerHttp,
    /// The same client, sending through the indexer's HTTP or SOCKS proxy.
    proxied: Arc<Mutex<Option<(OutboundProxy, IndexerHttp)>>>,
}

impl Account {
    fn through(&self, proxy: &OutboundProxy) -> Result<IndexerHttp> {
        let mut slot = self.proxied.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((used, http)) = slot.as_ref()
            && used == proxy
        {
            return Ok(http.clone());
        }
        let own = self.http.client();
        let client = own
            .via_proxy(proxy)
            .and_then(|client| client.with_cookies(own.cookies()))
            .map_err(|e| Error::invalid(e.to_string()))?;
        let http = self.http.with_client(client);
        *slot = Some((proxy.clone(), http.clone()));
        Ok(http)
    }
}

#[derive(Clone)]
pub struct Indexers {
    db: Db,
    events: EventBus,
    tags: Tags,
    settings: SettingsStore,
    http: IndexerHttp,
    catalog: Arc<RwLock<Catalog>>,
    started: DateTime<Utc>,
    /// Built indexers, kept while their record is unchanged for what they learn while running
    /// (capabilities, access tokens, renewed sessions).
    live: Arc<Mutex<HashMap<i64, LiveIndexer>>>,
    secret: Arc<Mutex<Option<String>>>,
    /// The clients of the saved indexers, by indexer id.
    accounts: Arc<Mutex<HashMap<i64, Account>>>,
    captchas: Arc<Mutex<Vec<CaptchaLogin>>>,
    /// What each media type declared about its use of the indexers, by media type id.
    uses: Arc<RwLock<Vec<(String, IndexerUse)>>>,
    /// Where the checks for new releases made in safe mode ended.
    safe_mode_feeds: Arc<Mutex<HashMap<(i64, SearchType), FeedPosition>>>,
}

impl std::fmt::Debug for Indexers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Indexers").finish_non_exhaustive()
    }
}

fn not_found(id: i64) -> Error {
    Error::not_found(format!("indexer {id}"))
}

fn protocol_of(implementation: &str) -> Protocol {
    match native::find(implementation) {
        Some(n) => (n.info)().protocol,
        None if implementation == "Newznab" => Protocol::Usenet,
        None => Protocol::Torrent,
    }
}

/// The queries an hour a tracker is added with when it limits them: asking these more often
/// gets the key refused for the rest of the hour (Prowlarr's defaults).
fn hourly_query_limit(implementation: &str) -> Option<i64> {
    matches!(implementation, "BroadcastheNet" | "FileList" | "PassThePopcorn").then_some(150)
}

/// The fields of a native indexer: the site address chosen from its links, its own settings,
/// and those every indexer has.
pub fn native_fields(n: &native::NativeDefinition) -> Vec<SchemaField> {
    let info = (n.info)();
    let mut out = Vec::new();
    if !info.links.is_empty() {
        let links: Vec<FieldOption> =
            info.links.iter().map(|l| FieldOption { value: l.clone(), name: l.clone() }).collect();
        out.push(
            SchemaField::new(
                "baseUrl",
                "Base URL",
                "select",
                json!(info.links.first().cloned().unwrap_or_default()),
            )
            .options(links)
            .help("The address of the site to use"),
        );
    }
    out.extend((n.fields)());
    out.extend(common_fields(info.protocol));
    if let Some(limit) = hourly_query_limit(n.implementation) {
        for field in &mut out {
            match field.name.as_str() {
                "queryLimit" => field.value = json!(limit),
                "limitsUnit" => field.value = json!("hour"),
                _ => {}
            }
        }
    }
    out
}

fn indexer_error(e: &IndexerError) -> String {
    e.to_string()
}

impl Indexers {
    pub fn new(
        db: Db,
        events: EventBus,
        tags: Tags,
        settings: SettingsStore,
        http: IndexerHttp,
        catalog: Catalog,
    ) -> Self {
        Self {
            db,
            events,
            tags,
            settings,
            http,
            catalog: Arc::new(RwLock::new(catalog)),
            started: Utc::now(),
            live: Arc::new(Mutex::new(HashMap::new())),
            secret: Arc::new(Mutex::new(None)),
            accounts: Arc::new(Mutex::new(HashMap::new())),
            captchas: Arc::default(),
            uses: Arc::new(RwLock::new(Vec::new())),
            safe_mode_feeds: Arc::default(),
        }
    }

    pub fn catalog(&self) -> Catalog {
        self.catalog.read().map(|c| c.clone()).unwrap_or_default()
    }

    /// Replaces the definitions, after the custom folder changed.
    pub fn set_catalog(&self, catalog: Catalog) {
        if let Ok(mut c) = self.catalog.write() {
            *c = catalog;
        }
        // The other indexers are not built from definitions, and go on with the session they have.
        if let Ok(mut live) = self.live.lock() {
            live.retain(|_, (row, _)| row.implementation != "Cardigann");
        }
    }

    pub(crate) fn safe_mode(&self) -> bool {
        self.http.safe_mode()
    }

    pub fn settings(&self) -> IndexerSettings {
        self.settings.get::<IndexerSettings>()
    }

    // ----- schema --------------------------------------------------------------------------

    /// Everything that can be added.
    pub fn schema(&self) -> Vec<IndexerSchema> {
        let mut out = Vec::new();
        for (name, url, path, cats) in NEWZNAB_PRESETS {
            out.push(self.newznab_schema(Protocol::Usenet, name, url, path, &preset_caps(cats)));
        }
        out.push(self.newznab_schema(Protocol::Usenet, "Generic Newznab", "", "/api", &preset_caps(&[])));
        out.push(self.newznab_schema(Protocol::Torrent, "Generic Torznab", "", "/api", &preset_caps(&[])));
        for n in native::all().iter().filter(|n| !native::is_obsolete(n.implementation)) {
            out.push(Self::native_schema(n));
        }
        for entry in self.catalog().entries() {
            let Ok(def) = &entry.definition else { continue };
            if !entry.custom && cardigann::BLOCKLIST.contains(&entry.file.as_str()) {
                continue;
            }
            out.push(Self::cardigann_schema(entry, def));
        }
        out
    }

    /// The native kinds that are no longer offered. Those that are set up keep working, and one
    /// can still be brought over from another program.
    pub fn retired_schema(&self) -> Vec<IndexerSchema> {
        let retired = native::all().iter().filter(|n| native::is_obsolete(n.implementation));
        retired.map(Self::native_schema).collect()
    }

    fn native_schema(n: &native::NativeDefinition) -> IndexerSchema {
        let info = (n.info)();
        IndexerSchema {
            implementation: n.implementation.into(),
            definition: None,
            name: info.name.clone(),
            description: info.description.clone(),
            language: info.language.clone(),
            protocol: info.protocol,
            privacy: info.privacy,
            links: info.links.clone(),
            supports_rss: info.supports_rss,
            supports_search: info.supports_search,
            supports_redirect: info.supports_redirect,
            supports_pagination: info.supports_pagination,
            capabilities: CapabilitiesResource::from(&info.capabilities),
            fields: native_fields(n),
            source: "native".into(),
        }
    }

    fn newznab_schema(
        &self,
        protocol: Protocol,
        name: &str,
        url: &str,
        path: &str,
        caps: &Capabilities,
    ) -> IndexerSchema {
        IndexerSchema {
            implementation: if protocol == Protocol::Usenet { "Newznab".into() } else { "Torznab".into() },
            definition: None,
            name: name.into(),
            description: if protocol == Protocol::Usenet {
                "Newznab is an API search specification for Usenet".into()
            } else {
                "Torznab is a Newznab-like API for torrent trackers".into()
            },
            language: "en-US".into(),
            protocol,
            privacy: Privacy::Private,
            links: if url.is_empty() { Vec::new() } else { vec![url.to_string()] },
            supports_rss: true,
            supports_search: true,
            supports_redirect: true,
            supports_pagination: true,
            capabilities: CapabilitiesResource::from(caps),
            fields: newznab_fields(protocol, url, path),
            source: "preset".into(),
        }
    }

    fn cardigann_schema(entry: &Entry, def: &Definition) -> IndexerSchema {
        let info = definition_info(def);
        IndexerSchema {
            implementation: "Cardigann".into(),
            // The file name is what definitions are filed under, and what Prowlarr stores.
            definition: Some(entry.file.clone()),
            name: def.name.clone(),
            description: def.description.clone(),
            language: def.language.clone(),
            protocol: Protocol::Torrent,
            privacy: def.privacy(),
            links: def.links.clone(),
            supports_rss: info.supports_rss,
            supports_search: info.supports_search,
            supports_redirect: info.supports_redirect,
            supports_pagination: info.supports_pagination,
            capabilities: CapabilitiesResource::from(&info.capabilities),
            fields: cardigann_fields(def),
            source: if entry.custom { "custom" } else { "bundled" }.into(),
        }
    }

    // ----- building ------------------------------------------------------------------------

    /// Builds an indexer from its record.
    fn build(&self, row: &indexer_row::Model) -> Result<Arc<dyn Indexer>> {
        let fields = fields_from_json(&row.settings);
        match row.implementation.as_str() {
            "Cardigann" => {
                let id = row.definition.clone().unwrap_or_default();
                let def = self
                    .catalog()
                    .get(&id)
                    .ok_or_else(|| Error::invalid(cardigann::missing_definition(&id)))?;
                Ok(Arc::new(Cardigann::new(def, cardigann_settings(&fields))))
            }
            "Newznab" | "Torznab" => {
                let protocol = protocol_of(&row.implementation);
                let settings = newznab_settings(&fields);
                let known = stored_caps(row)
                    .and_then(|(xml, read_at)| Some((newznab::parse_caps(xml, "").ok()?, read_at)));
                Ok(Arc::new(Newznab::new(protocol, settings, known)))
            }
            other => match native::find(other) {
                Some(n) => {
                    let info = (n.info)();
                    (n.build)(NativeSettings::new(&fields, &info.links))
                        .map_err(|e| Error::invalid(e.to_string()))
                }
                None => Err(Error::invalid(format!("{other:?} is not an indexer implementation"))),
            },
        }
    }

    /// The built indexer of a record, kept while the record does not change.
    fn live(&self, row: &indexer_row::Model) -> Result<Arc<dyn Indexer>> {
        if let Ok(live) = self.live.lock()
            && let Some((kept, built)) = live.get(&row.id)
            && kept == row
        {
            return Ok(built.clone());
        }
        let built = self.build(row)?;
        if let Ok(mut live) = self.live.lock() {
            live.insert(row.id, (row.clone(), built.clone()));
        }
        Ok(built)
    }

    /// Drops a built indexer after a failure that what it learned while running may have
    /// caused (a token or passkey the site no longer takes), so that the next request starts
    /// from its record again.
    fn forget_after(&self, id: i64, error: &IndexerError) {
        if matches!(error, IndexerError::Auth(_) | IndexerError::Parse(_) | IndexerError::Download(_))
            && let Ok(mut live) = self.live.lock()
        {
            live.remove(&id);
        }
    }

    /// The proxies of an indexer with these tags: the first FlareSolverr and the first other
    /// proxy that share one of them.
    async fn proxies_for(&self, tags: &[i64]) -> Result<(Option<FlareSolverr>, Option<OutboundProxy>)> {
        let (mut solver, mut outbound) = (None, None);
        if tags.is_empty() {
            return Ok((solver, outbound));
        }
        for proxy in
            indexer_proxy::Entity::find().order_by_asc(indexer_proxy::Column::Id).all(self.db.conn()).await?
        {
            let proxy_tags = self.tags.of(PROXY_RESOURCE, proxy.id).await?;
            if !proxy_tags.iter().any(|t| tags.contains(t)) {
                continue;
            }
            match proxy_choice(&proxy.implementation, &fields_from_json(&proxy.settings)) {
                Some(ProxyChoice::FlareSolverr(found)) => {
                    solver.get_or_insert(found);
                }
                Some(ProxyChoice::Outbound(found)) => {
                    outbound.get_or_insert(found);
                }
                None => {}
            }
        }
        Ok((solver, outbound))
    }

    /// What of an indexer's settings says which site it signs in to, and as whom: the address
    /// and what a person typed in (names, passwords, keys). The choices and switches beside
    /// them only say how the site is searched. A change to any of this ends the session.
    fn account_of(&self, implementation: &str, definition: Option<&str>, settings: &Json) -> Json {
        let schema = match implementation {
            "Cardigann" => {
                definition.and_then(|id| self.catalog.read().ok()?.get(id)).map(|def| cardigann_fields(&def))
            }
            "Newznab" | "Torznab" => Some(newznab_fields(protocol_of(implementation), "", "")),
            other => native::find(other).map(native_fields),
        }
        .unwrap_or_default();
        let typed = |name: &str| {
            name == "baseUrl"
                || name != "vipExpiration"
                    && schema
                        .iter()
                        .any(|f| f.name == name && matches!(f.kind.as_str(), "textbox" | "password"))
        };
        let own: BTreeMap<&String, &Json> = settings
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, value)| typed(name) && !value.is_null() && value.as_str() != Some(""))
            .collect();
        json!([implementation, definition, own])
    }

    /// An account nobody has signed in to yet.
    fn new_account(&self, row: &indexer_row::Model) -> Result<Account> {
        let client = self.http.client().with_own_cookies().map_err(|e| Error::invalid(e.to_string()))?;
        Ok(Account {
            signed_in_as: self.account_of(&row.implementation, row.definition.as_deref(), &row.settings),
            http: self.http.for_account(client),
            proxied: Arc::default(),
        })
    }

    /// The account of a saved indexer. A new one starts with the cookies stored for it.
    fn account(&self, row: &indexer_row::Model, cookies: Option<&str>) -> Result<Account> {
        let wanted = self.account_of(&row.implementation, row.definition.as_deref(), &row.settings);
        if let Some(kept) = self.accounts.lock().unwrap_or_else(|e| e.into_inner()).get(&row.id)
            && kept.signed_in_as == wanted
        {
            return Ok(kept.clone());
        }
        let made = self.new_account(row)?;
        if let Some(cookies) = cookies
            && let Some(site) = self.site_of(row)
        {
            made.http.client().cookies().put(&site, cookies);
        }
        let mut accounts = self.accounts.lock().unwrap_or_else(|e| e.into_inner());
        let slot = accounts.entry(row.id).or_insert_with(|| made.clone());
        if slot.signed_in_as != wanted {
            *slot = made;
        }
        Ok(slot.clone())
    }

    /// The site an indexer is set to ask.
    fn site_of(&self, row: &indexer_row::Model) -> Option<Url> {
        let chosen = field_text(&fields_from_json(&row.settings), "baseUrl").filter(|u| !u.trim().is_empty());
        let site = chosen.or_else(|| {
            let links = match row.implementation.as_str() {
                "Cardigann" => self.catalog().get(row.definition.as_deref()?)?.links.clone(),
                other => (native::find(other)?.info)().links,
            };
            links.first().cloned()
        })?;
        Url::parse(&site).ok()
    }

    /// Keeps the account a captcha was fetched with, for the settings that bring its answer.
    fn keep_captcha(&self, row: &indexer_row::Model, account: Account) {
        let (Some(definition), Some(site)) = (row.definition.clone(), self.site_of(row)) else { return };
        let mut captchas = self.captchas.lock().unwrap_or_else(|e| e.into_inner());
        captchas
            .retain(|c| c.fetched.elapsed() < CAPTCHA_KEPT && (c.definition != definition || c.site != site));
        captchas.push(CaptchaLogin { definition, site, account, fetched: std::time::Instant::now() });
    }

    /// The account to sign these settings in with, when they answer a captcha fetched for
    /// their definition and site: it becomes the account of these settings.
    fn captcha_account(&self, row: &indexer_row::Model) -> Option<Account> {
        field_text(&fields_from_json(&row.settings), CAPTCHA_FIELD).filter(|c| !c.trim().is_empty())?;
        let site = self.site_of(row)?;
        let captchas = self.captchas.lock().unwrap_or_else(|e| e.into_inner());
        let kept = captchas.iter().find(|c| {
            row.definition.as_deref() == Some(c.definition.as_str())
                && c.site == site
                && c.fetched.elapsed() < CAPTCHA_KEPT
        })?;
        Some(Account {
            signed_in_as: self.account_of(&row.implementation, row.definition.as_deref(), &row.settings),
            ..kept.account.clone()
        })
    }

    /// Gives a saved indexer the account its captcha was answered with.
    fn adopt_captcha_account(&self, row: &indexer_row::Model) {
        let Some(account) = self.captcha_account(row) else { return };
        self.accounts.lock().unwrap_or_else(|e| e.into_inner()).insert(row.id, account);
        let site = self.site_of(row);
        self.captchas.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| {
            row.definition.as_deref() != Some(c.definition.as_str()) || Some(&c.site) != site.as_ref()
        });
    }

    async fn session(&self, row: &indexer_row::Model) -> Result<Session> {
        let tags = self.tags.of(RESOURCE, row.id).await?;
        self.tagged_session(row, &tags).await
    }

    /// The session of a saved indexer, through the proxies of these tags.
    async fn tagged_session(&self, row: &indexer_row::Model, tags: &[i64]) -> Result<Session> {
        let status = indexer_status::Entity::find_by_id(row.id).one(self.db.conn()).await?;
        let now = Utc::now();
        let cookies = status.and_then(|s| s.cookies.filter(|_| s.cookies_expire.is_none_or(|e| e > now)));
        let account = self.account(row, cookies.as_deref())?;
        self.session_as(row, tags, &account, cookies).await
    }

    /// The session of an indexer with an account's client, through the proxies that apply to
    /// an indexer with these tags.
    async fn session_as(
        &self,
        row: &indexer_row::Model,
        tags: &[i64],
        account: &Account,
        cookies: Option<String>,
    ) -> Result<Session> {
        let (solver, own) = self.proxies_for(tags).await?;
        let proxy = own.or_else(|| self.settings.get::<mediarr_core::proxy::ProxySettings>().outbound());
        let mut http = match &proxy {
            Some(proxy) => account.through(proxy)?,
            None => account.http.clone(),
        };
        if let Some(solver) = solver {
            http = http.with_flaresolverr(FlareSolverr { proxy, ..solver });
        }
        Ok(Session {
            // Settings that are not saved yet have the id 0.
            http: http.of_indexer(Some(row.id).filter(|id| *id > 0)),
            now: Utc::now(),
            cookies,
            timeout: Duration::from_secs(u64::from(self.settings().search_timeout_secs)),
        })
    }

    // ----- records -------------------------------------------------------------------------

    async fn row(&self, id: i64) -> Result<indexer_row::Model> {
        indexer_row::Entity::find_by_id(id).one(self.db.conn()).await?.ok_or_else(|| not_found(id))
    }

    async fn resource(
        &self,
        row: &indexer_row::Model,
        status: Option<indexer_status::Model>,
        tags: Vec<i64>,
    ) -> IndexerResource {
        let fields = fields_from_json(&row.settings);
        let protocol = protocol_of(&row.implementation);
        let (info, schema_fields, missing): (Option<IndexerInfo>, Vec<SchemaField>, bool) = match row
            .implementation
            .as_str()
        {
            "Cardigann" => match row.definition.as_deref().and_then(|d| self.catalog().get(d)) {
                Some(def) => (
                    Some(self.live(row).map(|i| i.info().clone()).unwrap_or_else(|_| definition_info(&def))),
                    cardigann_fields(&def),
                    false,
                ),
                None => (None, Vec::new(), true),
            },
            "Newznab" | "Torznab" => {
                let s = newznab_settings(&fields);
                (
                    self.live(row).ok().map(|i| i.info().clone()),
                    newznab_fields(protocol, &s.base_url, &s.api_path),
                    false,
                )
            }
            other => match native::find(other) {
                Some(n) => (
                    Some(self.live(row).map(|i| i.info().clone()).unwrap_or_else(|_| (n.info)())),
                    native_fields(n),
                    false,
                ),
                None => (None, Vec::new(), true),
            },
        };
        // Where it is known why the definition is not there, that stands in place of what the
        // definition would say.
        let why_missing = row
            .definition
            .as_deref()
            .filter(|d| cardigann::NOT_BUNDLED.contains(d))
            .map(cardigann::missing_definition);
        let info = info.unwrap_or_else(|| IndexerInfo {
            name: row.name.clone(),
            description: why_missing.unwrap_or_default(),
            language: String::new(),
            protocol,
            privacy: Privacy::Private,
            links: Vec::new(),
            legacy_links: Vec::new(),
            capabilities: Capabilities::default(),
            categories: categories::CategoryMap::new(),
            supports_rss: false,
            supports_search: false,
            supports_pagination: false,
            supports_redirect: false,
        });
        let site_link = field_text(&fields, "baseUrl")
            .filter(|u| !u.trim().is_empty())
            .or_else(|| info.links.first().cloned())
            .unwrap_or_default();
        IndexerResource {
            id: row.id,
            name: row.name.clone(),
            implementation: row.implementation.clone(),
            definition: row.definition.clone(),
            enable: row.enable,
            redirect: row.redirect,
            priority: row.priority,
            app_profile_id: row.app_profile_id,
            protocol,
            privacy: info.privacy,
            language: info.language.clone(),
            description: info.description.clone(),
            site_link,
            links: info.links.clone(),
            supports_rss: info.supports_rss,
            supports_search: info.supports_search,
            supports_redirect: info.supports_redirect,
            supports_pagination: info.supports_pagination,
            capabilities: CapabilitiesResource::from(&info.capabilities),
            fields: fill(schema_fields, &fields),
            tags,
            added: row.added_at,
            status: status
                .filter(|s| s.escalation_level > 0 || s.disabled_till.is_some())
                .map(status_resource),
            definition_missing: missing,
        }
    }

    pub async fn list(&self) -> Result<Vec<IndexerResource>> {
        let rows =
            indexer_row::Entity::find().order_by_asc(indexer_row::Column::Name).all(self.db.conn()).await?;
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        let mut tags = self.tags.of_many(RESOURCE, &ids).await?;
        let statuses: HashMap<i64, indexer_status::Model> = indexer_status::Entity::find()
            .all(self.db.conn())
            .await?
            .into_iter()
            .map(|s| (s.indexer_id, s))
            .collect();
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(
                self.resource(row, statuses.get(&row.id).cloned(), tags.remove(&row.id).unwrap_or_default())
                    .await,
            );
        }
        out.sort_by_cached_key(|r| (text::order_key(&r.name), r.id));
        Ok(out)
    }

    pub async fn get(&self, id: i64) -> Result<IndexerResource> {
        let row = self.row(id).await?;
        let status = indexer_status::Entity::find_by_id(id).one(self.db.conn()).await?;
        let tags = self.tags.of(RESOURCE, id).await?;
        Ok(self.resource(&row, status, tags).await)
    }

    /// Whether this input would be stored: as the indexer `id`, or without one as a new indexer.
    /// Stores nothing.
    pub async fn check(&self, input: &IndexerInput, id: Option<i64>) -> Result<()> {
        let existing = match id {
            Some(id) => Some(self.row(id).await?),
            None => None,
        };
        self.checked(input, existing.as_ref()).await.map(drop)
    }

    /// Checks an input and turns it into the values to store.
    async fn checked(
        &self,
        input: &IndexerInput,
        existing: Option<&indexer_row::Model>,
    ) -> Result<(String, Json, i64)> {
        let name = text::required("the name of an indexer", &input.name, 190)?;
        if !is_implementation(&input.implementation) {
            return Err(Error::invalid(format!(
                "{:?} is not an indexer implementation",
                input.implementation
            )));
        }
        if input.implementation == "Cardigann" {
            let id = input
                .definition
                .as_deref()
                .ok_or_else(|| Error::invalid("a Cardigann indexer needs a definition"))?;
            // An indexer that lost its definition can still be renamed or switched off, and one
            // whose definition cannot be bundled can still be brought over from Prowlarr.
            let known = self.catalog().get(id).is_some()
                || existing.is_some_and(|e| e.definition.as_deref() == Some(id))
                || cardigann::NOT_BUNDLED.contains(&id);
            if !known {
                return Err(Error::invalid(cardigann::missing_definition(id)));
            }
        }
        if !(1..=50).contains(&input.priority) {
            return Err(Error::invalid("the priority is 1 to 50"));
        }
        let mut stored = existing.map(|e| e.settings.clone()).unwrap_or_else(|| json!({}));
        let map = stored
            .as_object_mut()
            .ok_or_else(|| Error::Internal("stored settings are not an object".into()))?;
        for f in &input.fields {
            text::check("a field name", &f.name, 100)?;
            match &f.value {
                Json::String(s) if s == SECRET_MASK => {
                    if map.contains_key(&f.name) {
                        continue;
                    }
                    return Err(nothing_to_keep(&f.name));
                }
                Json::String(s) => {
                    let value = text::line(&format!("the field {}", f.name), s, 4000)?;
                    map.insert(f.name.clone(), Json::String(value));
                }
                Json::Bool(_) | Json::Number(_) | Json::Null => {
                    map.insert(f.name.clone(), f.value.clone());
                }
                Json::Array(items)
                    if items.len() <= 500
                        && items
                            .iter()
                            .all(|v| v.is_number() || v.as_str().is_some_and(|s| s.len() <= 200)) =>
                {
                    map.insert(f.name.clone(), f.value.clone());
                }
                _ => {
                    return Err(Error::invalid(format!(
                        "the field {} must be text, a number or true/false",
                        f.name
                    )));
                }
            }
        }
        text::check_json("the settings of an indexer", &stored)?;
        let fields = fields_from_json(&stored);
        let problems = self.validate_fields(input, &fields);
        if let Some(p) = problems.first() {
            return Err(Error::invalid(format!("{}: {}", p.field, p.message)));
        }
        let profile = match input.app_profile_id {
            Some(id) => {
                app_profile::Entity::find_by_id(id)
                    .one(self.db.conn())
                    .await?
                    .ok_or_else(|| Error::invalid(format!("there is no app profile {id}")))?
                    .id
            }
            None => self.default_profile().await?.id,
        };
        Ok((name, stored, profile))
    }

    fn validate_fields(&self, input: &IndexerInput, fields: &[FieldValue]) -> Vec<FieldProblem> {
        let mut out = Vec::new();
        let problem =
            |field: &str, message: &str| FieldProblem { field: field.into(), message: message.into() };
        match input.implementation.as_str() {
            "Cardigann" => {
                if let Some(def) = input.definition.as_deref().and_then(|d| self.catalog().get(d)) {
                    if let Some(url) = field_text(fields, "baseUrl").filter(|u| !u.trim().is_empty()) {
                        match Url::parse(&url) {
                            Ok(u)
                                if matches!(u.scheme(), "http" | "https")
                                    && u.host_str().is_some()
                                    && url.ends_with('/') => {}
                            _ => out.push(problem("baseUrl", "must be an http or https address ending in /")),
                        }
                    }
                    for s in &def.settings {
                        if s.kind == "select"
                            && let Some(v) = field_text(fields, &s.name)
                            && !s.options.iter().any(|(k, _)| *k == v)
                        {
                            out.push(problem(&s.name, "is not one of the options"));
                        }
                    }
                }
            }
            other if native::find(other).is_some() => {
                if let Some(n) = native::find(other) {
                    let info = (n.info)();
                    if let Some(url) = field_text(fields, "baseUrl").filter(|u| !u.trim().is_empty())
                        && !info.links.is_empty()
                    {
                        match Url::parse(&url) {
                            Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {}
                            _ => out.push(problem("baseUrl", "must be an http or https address")),
                        }
                    }
                    for (field, message) in (n.validate)(&NativeSettings::new(fields, &info.links)) {
                        out.push(FieldProblem { field, message });
                    }
                }
            }
            _ => {
                for (field, message) in newznab_settings(fields).validate() {
                    out.push(FieldProblem { field, message });
                }
                if let Some(vip) = field_text(fields, "vipExpiration").filter(|v| !v.trim().is_empty())
                    && chrono::NaiveDate::parse_from_str(vip.trim(), "%Y-%m-%d").is_err()
                {
                    out.push(problem("vipExpiration", "must be a date written yyyy-mm-dd"));
                }
            }
        }
        for name in [
            "queryLimit",
            "grabLimit",
            "minimumSeeders",
            "seedTime",
            "packSeedTime",
            "earlyReleaseLimit",
            "seasonSearchMaximumSingleEpisodeAge",
        ] {
            if let Some(f) = fields.iter().find(|f| f.name == name)
                && !f.value.is_null()
                && !f.value.as_str().is_some_and(str::is_empty)
                && f.value
                    .as_i64()
                    .or_else(|| f.value.as_str().and_then(|s| s.parse().ok()))
                    .is_none_or(|n| n < 0)
            {
                out.push(problem(name, "must be a whole number of at least 0"));
            }
        }
        if let Some(f) = fields.iter().find(|f| f.name == "seedRatio")
            && !f.value.is_null()
            && !f.value.as_str().is_some_and(str::is_empty)
            && f.value
                .as_f64()
                .or_else(|| f.value.as_str().and_then(|s| s.parse().ok()))
                .is_none_or(|n| n < 0.0)
        {
            out.push(problem("seedRatio", "must be a number of at least 0"));
        }
        out
    }

    /// The definition an indexer is stored with, by its file name.
    fn stored_definition(&self, input: &IndexerInput) -> Option<String> {
        let asked = input.definition.as_deref().filter(|_| input.implementation == "Cardigann")?;
        Some(self.catalog().file_of(asked).unwrap_or_else(|| asked.to_string()))
    }

    pub async fn create(&self, input: IndexerInput) -> Result<IndexerResource> {
        self.events.allow_change()?;
        let (name, settings, profile) = self.checked(&input, None).await?;
        for t in &input.tags {
            self.tags.get(*t).await?;
        }
        let row = indexer_row::ActiveModel {
            name: Set(name.clone()),
            implementation: Set(input.implementation.clone()),
            definition: Set(self.stored_definition(&input)),
            settings: Set(settings),
            enable: Set(input.enable),
            redirect: Set(input.redirect),
            priority: Set(input.priority),
            app_profile_id: Set(profile),
            added_at: Set(mediarr_db::now()),
            capabilities: Set(None),
            ..Default::default()
        }
        .insert(self.db.conn())
        .await
        .map_err(|e| conflict(e, &name))?;
        self.adopt_captcha_account(&row);
        self.tags.set_for(RESOURCE, row.id, &input.tags).await?;
        let resource = self.get(row.id).await?;
        self.events.publish(RESOURCE, Action::Created, Some(row.id), &resource);
        Ok(resource)
    }

    pub async fn update(&self, id: i64, input: IndexerInput) -> Result<IndexerResource> {
        self.events.allow_change()?;
        let existing = self.row(id).await?;
        if existing.implementation != input.implementation {
            return Err(Error::invalid("the implementation of an indexer cannot change"));
        }
        let (name, settings, profile) = self.checked(&input, Some(&existing)).await?;
        for t in &input.tags {
            self.tags.get(*t).await?;
        }
        let keep_caps = same_service(&existing.settings, &settings);
        let signed_in =
            self.account_of(&existing.implementation, existing.definition.as_deref(), &existing.settings);
        let mut active: indexer_row::ActiveModel = existing.clone().into();
        active.name = Set(name.clone());
        active.settings = Set(settings);
        active.enable = Set(input.enable);
        active.redirect = Set(input.redirect);
        active.priority = Set(input.priority);
        active.app_profile_id = Set(profile);
        if input.implementation == "Cardigann" {
            active.definition = Set(self.stored_definition(&input));
        }
        if !keep_caps {
            active.capabilities = Set(None);
        }
        let saved = active.update(self.db.conn()).await.map_err(|e| conflict(e, &name))?;
        // Another site or another user: the old session must not be used for them.
        if self.account_of(&saved.implementation, saved.definition.as_deref(), &saved.settings) != signed_in {
            self.accounts.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            self.store_cookies(id, None).await?;
            self.adopt_captcha_account(&saved);
        }
        self.tags.set_for(RESOURCE, id, &input.tags).await?;
        let resource = self.get(id).await?;
        self.events.publish(RESOURCE, Action::Updated, Some(id), &resource);
        Ok(resource)
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.bulk_delete(&[id]).await
    }

    /// Changes several indexers at once: enabled, priority, app profile, tags. All of them
    /// change or none does.
    pub async fn bulk_update(&self, change: BulkChange) -> Result<Vec<IndexerResource>> {
        self.events.allow_change()?;
        if let Some(p) = change.priority
            && !(1..=50).contains(&p)
        {
            return Err(Error::invalid("the priority is 1 to 50"));
        }
        if let Some(profile) = change.app_profile_id {
            app_profile::Entity::find_by_id(profile)
                .one(self.db.conn())
                .await?
                .ok_or_else(|| Error::invalid(format!("there is no app profile {profile}")))?;
        }
        let mut ids = Vec::new();
        for id in &change.ids {
            if ids.iter().any(|(known, _)| known == id) {
                continue;
            }
            let tags = match &change.tags {
                Some(tags) => {
                    let mut current = self.tags.of(RESOURCE, *id).await?;
                    match change.apply_tags {
                        TagChange::Add => {
                            for t in tags {
                                if !current.contains(t) {
                                    current.push(*t);
                                }
                            }
                        }
                        TagChange::Remove => current.retain(|t| !tags.contains(t)),
                        TagChange::Replace => current = tags.clone(),
                    }
                    Some(current)
                }
                None => None,
            };
            ids.push((*id, tags));
        }
        let (enable, priority, profile) = (change.enable, change.priority, change.app_profile_id);
        self.db
            .write(|txn| {
                let ids = ids.clone();
                async move {
                    for (id, tags) in ids {
                        let row = indexer_row::Entity::find_by_id(id)
                            .one(&*txn)
                            .await?
                            .ok_or_else(|| not_found(id))?;
                        let mut active: indexer_row::ActiveModel = row.into();
                        if let Some(e) = enable {
                            active.enable = Set(e);
                        }
                        if let Some(p) = priority {
                            active.priority = Set(p);
                        }
                        if let Some(p) = profile {
                            active.app_profile_id = Set(p);
                        }
                        if active.is_changed() {
                            active.update(&*txn).await?;
                        }
                        if let Some(tags) = tags {
                            replace_links(&txn, RESOURCE, id, &tags).await?;
                        }
                    }
                    Ok::<_, Error>(())
                }
            })
            .await?;
        if change.tags.is_some() {
            self.tags_changed();
        }
        let mut out = Vec::new();
        for (id, _) in ids {
            let resource = self.get(id).await?;
            self.events.publish(RESOURCE, Action::Updated, Some(id), &resource);
            out.push(resource);
        }
        Ok(out)
    }

    /// Deletes several indexers: all of them, or none when one of them does not exist.
    pub async fn bulk_delete(&self, ids: &[i64]) -> Result<()> {
        self.events.allow_change()?;
        let mut wanted: Vec<i64> = Vec::new();
        for id in ids {
            if !wanted.contains(id) {
                wanted.push(*id);
            }
        }
        self.db
            .write(|txn| {
                let wanted = wanted.clone();
                async move {
                    for id in wanted {
                        replace_links(&txn, RESOURCE, id, &[]).await?;
                        let deleted = indexer_row::Entity::delete_by_id(id).exec(&*txn).await?;
                        if deleted.rows_affected == 0 {
                            return Err(not_found(id));
                        }
                    }
                    Ok::<_, Error>(())
                }
            })
            .await?;
        self.tags_changed();
        for id in wanted {
            if let Ok(mut live) = self.live.lock() {
                live.remove(&id);
            }
            self.accounts.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            self.events.deleted(RESOURCE, id);
        }
        Ok(())
    }

    /// Says that what carries which tag changed, as the tags service does after its own writes.
    fn tags_changed(&self) {
        self.events.publish("tag", Action::Sync, None, &Json::Null);
    }

    // ----- tests ---------------------------------------------------------------------------

    /// The saved indexer a form is of, whose stored secrets its masks stand for: the one with
    /// the id it gives, or else the one of its name.
    async fn saved_as(&self, id: Option<i64>, input: &IndexerInput) -> Result<Option<indexer_row::Model>> {
        let found = match id {
            Some(id) => indexer_row::Entity::find_by_id(id),
            None => indexer_row::Entity::find().filter(indexer_row::Column::Name.eq(input.name.trim())),
        };
        let found = found.one(self.db.conn()).await?;
        Ok(found.filter(|row| row.implementation == input.implementation))
    }

    /// Tests settings before they are saved: a search the indexer must answer. `saved` is the
    /// id of the indexer being edited.
    pub async fn test(&self, input: IndexerInput, saved: Option<i64>) -> Result<TestResult> {
        let existing = self.saved_as(saved, &input).await?;
        let (_, settings, profile) = match self.checked(&input, existing.as_ref()).await {
            Ok(v) => v,
            Err(Error::Invalid(message)) => {
                return Ok(TestResult { ok: false, message: message.clone(), problems: Vec::new() });
            }
            Err(e) => return Err(e),
        };
        let row = indexer_row::Model {
            id: existing.as_ref().map_or(0, |e| e.id),
            name: input.name.clone(),
            implementation: input.implementation.clone(),
            definition: self.stored_definition(&input),
            settings,
            enable: input.enable,
            redirect: input.redirect,
            priority: input.priority,
            app_profile_id: profile,
            added_at: Utc::now(),
            capabilities: None,
        };
        let built = self.build(&row)?;
        // The saved indexer's session stands for these settings only while they sign in to the
        // same site as the same user. Anything else is tried without one.
        let signs_in = self.account_of(&row.implementation, row.definition.as_deref(), &row.settings);
        let saved = existing
            .filter(|e| self.account_of(&e.implementation, e.definition.as_deref(), &e.settings) == signs_in);
        let answered = self.captcha_account(&row);
        // The proxies are those of the tags in the form, which may not be saved yet.
        let session = match (&answered, &saved) {
            (Some(account), _) => self.session_as(&row, &input.tags, account, None).await,
            (None, Some(_)) => self.tagged_session(&row, &input.tags).await,
            (None, None) => match self.new_account(&row) {
                Ok(account) => self.session_as(&row, &input.tags, &account, None).await,
                Err(e) => Err(e),
            },
        };
        let mut session = match session {
            Ok(session) => session,
            Err(e) => return Ok(test_result(Err(e.to_string()))),
        };
        // The answer to a captcha signs in before anything else is asked: a search would be
        // sent on to the login page, and some sites make a new captcha each time it is opened.
        if answered.is_some_and(|account| account.http.holds_page()) {
            match built.login(&session).await {
                Ok(login) => session.cookies = login.cookies.flatten(),
                Err(e) => return Ok(test_result(Err(e.to_string()))),
            }
        }
        let outcome = test_indexer(built.as_ref(), &mut session).await;
        if saved.is_some() {
            self.keep_session(&row, &session, &outcome).await?;
            // The site may have renewed the session for this test, and take the earlier one no
            // more: the next request starts from what was just stored.
            if let Ok(mut live) = self.live.lock() {
                live.remove(&row.id);
            }
        }
        Ok(outcome)
    }

    /// An action an indexer's settings form asks for: `checkCaptcha` fetches the captcha of a
    /// Cardigann login for a person to read; `getUrls` lists the addresses the site can be
    /// reached at. Other names answer nothing, as upstream does.
    pub async fn action(&self, name: &str, input: IndexerInput, saved: Option<i64>) -> Result<Json> {
        match name {
            "getUrls" => {
                let links: Vec<String> = match input.implementation.as_str() {
                    "Cardigann" => input
                        .definition
                        .as_deref()
                        .and_then(|d| self.catalog().get(d))
                        .map(|d| d.links.clone())
                        .unwrap_or_default(),
                    other => native::find(other).map(|n| (n.info)().links).unwrap_or_default(),
                };
                Ok(
                    json!({ "options": links.iter().map(|l| json!({ "value": l, "name": l })).collect::<Vec<_>>() }),
                )
            }
            "checkCaptcha" if input.implementation == "Cardigann" => {
                let id = input
                    .definition
                    .as_deref()
                    .ok_or_else(|| Error::invalid("a Cardigann indexer needs a definition"))?;
                let def = self
                    .catalog()
                    .get(id)
                    .ok_or_else(|| Error::invalid(format!("the definition {id:?} is not available")))?;
                let existing = self.saved_as(saved, &input).await?;
                let mut stored = existing.as_ref().map(|r| r.settings.clone()).unwrap_or_else(|| json!({}));
                if let Some(map) = stored.as_object_mut() {
                    for f in &input.fields {
                        if f.value.as_str() != Some(SECRET_MASK) {
                            map.insert(f.name.clone(), f.value.clone());
                        }
                    }
                }
                let built = Cardigann::new(def, cardigann_settings(&fields_from_json(&stored)));
                // A captcha is asked for in order to sign in anew, so no session is brought to it.
                let row = indexer_row::Model {
                    id: existing.as_ref().map_or(0, |e| e.id),
                    name: input.name.clone(),
                    implementation: input.implementation.clone(),
                    definition: self.stored_definition(&input),
                    settings: stored,
                    enable: input.enable,
                    redirect: input.redirect,
                    priority: input.priority,
                    app_profile_id: 0,
                    added_at: Utc::now(),
                    capabilities: None,
                };
                let account = self.new_account(&row)?;
                let session = self.session_as(&row, &input.tags, &account, None).await?;
                session.http.hold_next_page();
                match built.captcha(&session).await {
                    Ok(Some((content_type, image))) => {
                        use base64::Engine as _;
                        self.keep_captcha(&row, account);
                        Ok(
                            json!({ "captchaRequest": { "type": "image", "contentType": content_type, "imageData": base64::engine::general_purpose::STANDARD.encode(image) } }),
                        )
                    }
                    Ok(None) => Ok(json!({ "captchaRequest": null })),
                    Err(e) => Err(Error::invalid(e.to_string())),
                }
            }
            _ => Ok(Json::Null),
        }
    }

    /// Tests every saved indexer proxy.
    pub async fn test_all_proxies(&self) -> Result<Vec<(i64, TestResult)>> {
        let mut out = Vec::new();
        for row in
            indexer_proxy::Entity::find().order_by_asc(indexer_proxy::Column::Id).all(self.db.conn()).await?
        {
            out.push((row.id, self.test_saved_proxy(row.id).await?));
        }
        Ok(out)
    }

    async fn keep_session(
        &self,
        row: &indexer_row::Model,
        session: &Session,
        outcome: &TestResult,
    ) -> Result<()> {
        if outcome.ok {
            self.record_success(row.id).await?;
        }
        self.keep_cookies(row, session.cookies.clone()).await
    }

    /// Stores the cookies a request of an indexer ended with, unless it was deleted or given
    /// another site or user in the meantime.
    async fn keep_cookies(&self, row: &indexer_row::Model, cookies: Option<String>) -> Result<()> {
        let Some(now) = indexer_row::Entity::find_by_id(row.id).one(self.db.conn()).await? else {
            return Ok(());
        };
        let of =
            |r: &indexer_row::Model| self.account_of(&r.implementation, r.definition.as_deref(), &r.settings);
        if of(&now) != of(row) {
            return Ok(());
        }
        self.store_cookies(row.id, cookies).await
    }

    /// Tests a saved indexer.
    pub async fn test_saved(&self, id: i64) -> Result<TestResult> {
        let row = self.row(id).await?;
        let built = match self.live(&row) {
            Ok(b) => b,
            Err(e) => return Ok(TestResult { ok: false, message: e.to_string(), problems: Vec::new() }),
        };
        let mut session = match self.session(&row).await {
            Ok(session) => session,
            Err(e) => return Ok(test_result(Err(e.to_string()))),
        };
        let outcome = try_indexer(built.as_ref(), &mut session).await;
        match &outcome {
            Ok(_) => self.record_success(id).await?,
            Err(e) if self.refused_by_safe_mode(e) => {}
            Err(e) => self.record_failure(id, &e.to_string(), chrono::Duration::zero(), true).await?,
        }
        self.keep_cookies(&row, session.cookies.clone()).await?;
        if let Some(caps) = known_caps(built.as_ref()) {
            self.store_caps(&row, &caps).await?;
        }
        Ok(test_result(outcome.map_err(|e| e.to_string())))
    }

    /// Asks a Newznab or Torznab indexer what it can do when it has not said so yet, as after it
    /// was added. The inner error is why that is not known.
    pub async fn learn_caps(
        &self,
        indexer: IndexerResource,
    ) -> Result<std::result::Result<IndexerResource, String>> {
        if !indexer.enable || !capabilities_unknown(&indexer) {
            return Ok(Ok(indexer));
        }
        let paused = indexer.status.as_ref().and_then(|s| s.disabled_till).is_some_and(|t| t > Utc::now());
        if paused {
            return Ok(Err(PAUSED.into()));
        }
        let row = self.row(indexer.id).await?;
        let built = self.live(&row)?;
        let Some(newznab) = built.as_any().downcast_ref::<Newznab>() else { return Ok(Ok(indexer)) };
        let session = match self.session(&row).await {
            Ok(session) => session,
            Err(e) => return Ok(Err(e.to_string())),
        };
        if let Err(e) = newznab.fetch_caps(&session).await {
            return Ok(Err(indexer_error(&e)));
        }
        if let Some(caps) = known_caps(built.as_ref()) {
            self.store_caps(&row, &caps).await?;
        }
        Ok(Ok(self.get(indexer.id).await?))
    }

    /// Tests every enabled indexer.
    pub async fn test_all(&self) -> Result<Vec<(i64, TestResult)>> {
        let rows = indexer_row::Entity::find()
            .filter(indexer_row::Column::Enable.eq(true))
            .all(self.db.conn())
            .await?;
        let mut out = Vec::new();
        for row in rows {
            out.push((row.id, self.test_saved(row.id).await?));
        }
        Ok(out)
    }

    // ----- status ----------------------------------------------------------------------------

    async fn status_row(&self, id: i64) -> Result<indexer_status::Model> {
        Ok(indexer_status::Entity::find_by_id(id).one(self.db.conn()).await?.unwrap_or(
            indexer_status::Model {
                indexer_id: id,
                initial_failure: None,
                most_recent_failure: None,
                escalation_level: 0,
                disabled_till: None,
                last_failure_message: None,
                cookies: None,
                cookies_expire: None,
            },
        ))
    }

    /// Writes a status row. An existing one is changed only in the `changed` columns, so that
    /// a failure noted by one job does not undo the session another stored.
    async fn save_status<const N: usize>(
        &self,
        status: indexer_status::Model,
        changed: [indexer_status::Column; N],
    ) -> Result<()> {
        let id = status.indexer_id;
        let active = indexer_status::ActiveModel {
            indexer_id: Set(id),
            initial_failure: Set(status.initial_failure),
            most_recent_failure: Set(status.most_recent_failure),
            escalation_level: Set(status.escalation_level),
            disabled_till: Set(status.disabled_till),
            last_failure_message: Set(status.last_failure_message.clone()),
            cookies: Set(status.cookies.clone()),
            cookies_expire: Set(status.cookies_expire),
        };
        indexer_status::Entity::insert(active)
            .on_conflict(
                OnConflict::column(indexer_status::Column::IndexerId).update_columns(changed).to_owned(),
            )
            .exec(self.db.conn())
            .await?;
        self.events.publish("indexerStatus", Action::Updated, Some(id), &status_resource(status));
        Ok(())
    }

    pub async fn record_success(&self, id: i64) -> Result<()> {
        let mut status = self.status_row(id).await?;
        let mut b = backoff(&status);
        if b.success() {
            apply_backoff(&mut status, &b);
            self.save_status(status, FAILURE_COLUMNS).await?;
        }
        Ok(())
    }

    pub async fn record_failure(
        &self,
        id: i64,
        message: &str,
        minimum: chrono::Duration,
        escalate: bool,
    ) -> Result<()> {
        let mut status = self.status_row(id).await?;
        let mut b = backoff(&status);
        b.failure(Utc::now(), self.started, minimum, escalate);
        apply_backoff(&mut status, &b);
        status.last_failure_message = Some(text::fitted(message, 2000));
        self.save_status(status, FAILURE_COLUMNS).await
    }

    async fn store_cookies(&self, id: i64, cookies: Option<String>) -> Result<()> {
        let mut status = self.status_row(id).await?;
        if status.cookies == cookies {
            return Ok(());
        }
        status.cookies_expire = cookies.as_ref().map(|_| Utc::now() + chrono::Duration::days(30));
        status.cookies = cookies;
        let changed = [indexer_status::Column::Cookies, indexer_status::Column::CookiesExpire];
        self.save_status(status, changed).await
    }

    /// Keeps what the indexer said it can do. When that is new or changed, the history gets an
    /// information event (upstream's `IndexerInfo`), so a change of an indexer's categories or
    /// search modes can be traced.
    async fn store_caps(
        &self,
        row: &indexer_row::Model,
        (xml, read_at): &(String, DateTime<Utc>),
    ) -> Result<()> {
        let is_news = |row: &indexer_row::Model| stored_caps(row).is_none_or(|(_, at)| at < *read_at);
        if !is_news(row) {
            return Ok(());
        }
        // While it was asked, the indexer may have been deleted or given another address, or
        // another search may have kept the same answer.
        let Some(current) = indexer_row::Entity::find_by_id(row.id)
            .one(self.db.conn())
            .await?
            .filter(|now| same_service(&now.settings, &row.settings))
            .filter(is_news)
        else {
            return Ok(());
        };
        let first = current.capabilities.is_none();
        let unchanged = stored_caps(&current).is_some_and(|(kept, _)| kept == xml);
        let mut active: indexer_row::ActiveModel = current.into();
        active.capabilities = Set(Some(json!({ "xml": xml, "readAt": read_at })));
        active.update(self.db.conn()).await?;
        if unchanged {
            return Ok(());
        }
        self.add_history(indexer_history::ActiveModel {
            indexer_id: Set(row.id),
            date: Set(mediarr_db::now()),
            event_type: Set("info".into()),
            successful: Set(true),
            source: Set("Mediarr".into()),
            query: Set(None),
            query_type: Set(None),
            categories: Set(None),
            results: Set(None),
            elapsed_ms: Set(None),
            title: Set(None),
            message: Set(Some(
                if first {
                    "The indexer's capabilities were read"
                } else {
                    "The indexer's capabilities changed"
                }
                .into(),
            )),
            ..Default::default()
        })
        .await
    }

    /// Where the last check for new releases of this kind ended.
    async fn feed_position(&self, id: i64, kind: SearchType) -> Result<Option<FeedPosition>> {
        let in_safe_mode =
            self.safe_mode_feeds.lock().unwrap_or_else(|e| e.into_inner()).get(&(id, kind)).cloned();
        if in_safe_mode.is_some() {
            return Ok(in_safe_mode);
        }
        Ok(indexer_feed::Entity::find_by_id((id, kind.as_str().to_string()))
            .one(self.db.conn())
            .await?
            .map(|p| FeedPosition { published_at: p.published_at, guid: p.guid }))
    }

    /// Safe mode grabs nothing, so what its checks saw is still to be looked at without it: only
    /// this run of the program goes on from where they ended.
    async fn store_feed_position(&self, id: i64, kind: SearchType, at: &FeedPosition) -> Result<()> {
        if self.safe_mode() {
            let mut in_safe_mode = self.safe_mode_feeds.lock().unwrap_or_else(|e| e.into_inner());
            in_safe_mode.insert((id, kind), at.clone());
            return Ok(());
        }
        indexer_feed::Entity::insert(indexer_feed::ActiveModel {
            indexer_id: Set(id),
            kind: Set(kind.as_str().into()),
            published_at: Set(at.published_at),
            guid: Set(at.guid.as_deref().map(|g| text::fitted(g, 2000))),
        })
        .on_conflict(
            OnConflict::columns([indexer_feed::Column::IndexerId, indexer_feed::Column::Kind])
                .update_columns([indexer_feed::Column::PublishedAt, indexer_feed::Column::Guid])
                .to_owned(),
        )
        .exec(self.db.conn())
        .await?;
        Ok(())
    }

    pub async fn statuses(&self) -> Result<Vec<IndexerStatus>> {
        Ok(indexer_status::Entity::find()
            .all(self.db.conn())
            .await?
            .into_iter()
            .filter(|s| s.escalation_level > 0 || s.disabled_till.is_some())
            .map(status_resource)
            .collect())
    }

    // ----- searching -----------------------------------------------------------------------

    async fn limit_reached(&self, row: &indexer_row::Model, grab: bool) -> Result<bool> {
        Ok(self.left_of_limit(row, grab).await? == Some(0))
    }

    /// How many grabs, or requests for releases, the indexer's limit still allows in the period
    /// it is set for. None when it has no limit.
    async fn left_of_limit(&self, row: &indexer_row::Model, grab: bool) -> Result<Option<u64>> {
        let fields = fields_from_json(&row.settings);
        let name = if grab { "grabLimit" } else { "queryLimit" };
        // A setting that was never stored has its tracker's default; one stored empty does not.
        let usual = hourly_query_limit(&row.implementation);
        let limit = match fields.iter().find(|f| f.name == name) {
            Some(f) => f.value.as_i64().or_else(|| f.value.as_str().and_then(|s| s.parse().ok())),
            None => usual.filter(|_| !grab),
        };
        let Some(limit) = limit else { return Ok(None) };
        let unit = field_text(&fields, "limitsUnit").or_else(|| usual.map(|_| "hour".to_string()));
        let period = if unit.as_deref() == Some("hour") {
            chrono::Duration::hours(1)
        } else {
            chrono::Duration::days(1)
        };
        let since = Utc::now() - period;
        let types: &[&str] = if grab { &["grab"] } else { &["query", "rss"] };
        let count = indexer_history::Entity::find()
            .filter(indexer_history::Column::IndexerId.eq(row.id))
            .filter(indexer_history::Column::Date.gte(since))
            .filter(indexer_history::Column::EventType.is_in(types.iter().copied()))
            .count(self.db.conn())
            .await?;
        Ok(Some(u64::try_from(limit).unwrap_or(0).saturating_sub(count)))
    }

    /// The indexers a search goes to, with the reason each other one is left out.
    async fn candidates(
        &self,
        request: &SearchRequest,
    ) -> Result<(Vec<indexer_row::Model>, Vec<IndexerOutcome>)> {
        let profiles: HashMap<i64, app_profile::Model> =
            app_profile::Entity::find().all(self.db.conn()).await?.into_iter().map(|p| (p.id, p)).collect();
        let statuses: HashMap<i64, indexer_status::Model> = indexer_status::Entity::find()
            .all(self.db.conn())
            .await?
            .into_iter()
            .map(|s| (s.indexer_id, s))
            .collect();
        let now = Utc::now();
        let mut rows = indexer_row::Entity::find()
            .order_by_asc(indexer_row::Column::Priority)
            .order_by_asc(indexer_row::Column::Id)
            .all(self.db.conn())
            .await?;
        if !request.indexer_ids.is_empty() {
            rows.retain(|r| request.indexer_ids.contains(&r.id));
        }
        let mut go = Vec::new();
        let mut skipped = Vec::new();
        for row in rows {
            let skip = |why: &str| IndexerOutcome {
                indexer_id: row.id,
                indexer: row.name.clone(),
                releases: 0,
                elapsed_ms: 0,
                error: None,
                skipped: Some(why.into()),
            };
            if !row.enable {
                if !request.indexer_ids.is_empty() {
                    skipped.push(skip("disabled"));
                }
                continue;
            }
            if let Some(p) = profiles.get(&row.app_profile_id) {
                let allowed = match request.mode {
                    SearchMode::Interactive => p.enable_interactive_search,
                    SearchMode::Automatic => p.enable_automatic_search,
                    SearchMode::Rss => p.enable_rss,
                };
                if !allowed {
                    skipped.push(skip("its app profile leaves it out of this kind of search"));
                    continue;
                }
            }
            if statuses.get(&row.id).is_some_and(|s| s.disabled_till.is_some_and(|d| d > now)) {
                skipped.push(skip(PAUSED));
                continue;
            }
            if self.limit_reached(&row, false).await? {
                skipped.push(skip("its query limit is reached"));
                continue;
            }
            go.push(row);
        }
        Ok((go, skipped))
    }

    /// The fewest seeders a torrent release of an automatic or RSS search may have: the
    /// indexer's own setting, or its app profile's.
    async fn minimum_seeders(&self, row: &indexer_row::Model) -> Result<Option<i64>> {
        let fields = fields_from_json(&row.settings);
        if let Some(own) = field_text(&fields, "minimumSeeders").and_then(|v| v.trim().parse::<i64>().ok()) {
            return Ok(Some(own));
        }
        Ok(app_profile::Entity::find_by_id(row.app_profile_id)
            .one(self.db.conn())
            .await?
            .map(|p| i64::from(p.minimum_seeders)))
    }

    /// Searches indexers in parallel. An indexer that does not know something the search asks by
    /// is left out.
    pub async fn search(&self, request: SearchRequest, source: &str) -> Result<SearchResults> {
        self.run_search(request, source, None).await
    }

    /// Searches indexers in parallel: as asked, or for the library, which asks each indexer in
    /// the ways that one knows.
    async fn run_search(
        &self,
        request: SearchRequest,
        source: &str,
        library: Option<LibrarySearch>,
    ) -> Result<SearchResults> {
        let source = text::fitted(source, 100);
        let (rows, mut outcomes) = self.candidates(&request).await?;
        let mut tasks = Vec::new();
        for row in rows {
            let mut query = request.query.clone();
            let built = match self.live(&row) {
                Ok(b) => b,
                Err(e) => {
                    outcomes.push(not_searched(&row, e.to_string()));
                    continue;
                }
            };
            // Indexers of the other kind are not asked when the search is for one kind.
            if request.query.protocol.is_some_and(|wanted| built.info().protocol != wanted) {
                continue;
            }
            if library.is_some() && remove_year(&fields_from_json(&row.settings)) {
                query.year = None;
            }
            let mut library = library.clone();
            if let Some(library) = library.as_mut().filter(|_| request.mode == SearchMode::Rss) {
                library.position = self.feed_position(row.id, request.query.kind).await?;
                library.requests_left = self.left_of_limit(&row, false).await?;
            }
            let session = match self.session(&row).await {
                Ok(session) => session,
                Err(e) => {
                    outcomes.push(not_searched(&row, e.to_string()));
                    continue;
                }
            };
            let timeout = Duration::from_secs(u64::from(self.settings().search_timeout_secs));
            let (id, name) = (row.id, row.name.clone());
            let task = tokio::spawn(async move {
                let mut session = session;
                let started = std::time::Instant::now();
                let fetched =
                    indexer::fetch_within(built.as_ref(), &mut session, &query, library.as_ref(), timeout)
                        .await;
                (row, built, session, fetched, started.elapsed())
            });
            tasks.push((id, name, task));
        }
        let mut releases = Vec::new();
        for (id, name, task) in tasks {
            let (row, built, session, fetched, elapsed) = match task.await {
                Ok(done) => done,
                Err(error) => {
                    tracing::error!(indexer = %name, %error, "the search of an indexer stopped unexpectedly");
                    outcomes.push(self.search_broke(id, name, &request.query, &source).await);
                    continue;
                }
            };
            let elapsed_ms = i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX);
            let error = fetched.error.as_ref().map(indexer_error);
            // What was found stands when it cannot be written down, such as when the indexer
            // was deleted while it was being asked.
            if let Err(error) = self
                .after_fetch(&row, built.as_ref(), &session, &fetched, &request, &source, elapsed_ms)
                .await
            {
                tracing::warn!(indexer = %row.name, %error, "the outcome of a search could not be saved");
            }
            // Sites may answer with more than the categories asked for, and an indexer none
            // of them maps to is asked without any.
            let mut found = fetched.releases;
            if !request.query.categories.is_empty() {
                let has = built.capabilities().categories;
                found.retain(|r| categories::answers(&has, &request.query.categories, &r.categories));
            }
            outcomes.push(IndexerOutcome {
                indexer_id: row.id,
                indexer: row.name.clone(),
                releases: found.len(),
                elapsed_ms,
                error,
                skipped: fetched.skipped,
            });
            let info = built.info();
            let minimum_seeders =
                if request.mode == SearchMode::Interactive || info.protocol != Protocol::Torrent {
                    None
                } else {
                    self.minimum_seeders(&row).await?
                };
            for r in found {
                if minimum_seeders.is_some_and(|min| r.seeders.is_some_and(|s| i64::from(s) < min)) {
                    continue;
                }
                releases.push(self.release_resource(&row, info, r));
            }
        }
        releases.sort_by(|a, b| {
            b.release
                .publish_date
                .cmp(&a.release.publish_date)
                .then(a.indexer_priority.cmp(&b.indexer_priority))
        });
        outcomes.sort_by_key(|o| o.indexer_id);
        Ok(SearchResults { releases, indexers: outcomes })
    }

    /// Counts a search that did not come back (the code reading the answer panicked) as a
    /// failure of the indexer, so that it is seen and backed off like any other.
    async fn search_broke(&self, id: i64, name: String, q: &SearchQuery, source: &str) -> IndexerOutcome {
        let message = "the indexer's answer could not be read".to_string();
        if let Ok(mut live) = self.live.lock() {
            live.remove(&id);
        }
        let kept = async {
            self.record_failure(id, &message, chrono::Duration::zero(), true).await?;
            self.add_history(indexer_history::ActiveModel {
                indexer_id: Set(id),
                date: Set(mediarr_db::now()),
                event_type: Set(if q.is_rss() { "rss" } else { "query" }.into()),
                successful: Set(false),
                source: Set(source.to_string()),
                query: Set(Some(text::fitted(&describe_query(q), 2000))),
                query_type: Set(Some(q.kind.as_str().into())),
                categories: Set(Some(described_categories(q))),
                results: Set(Some(0)),
                elapsed_ms: Set(None),
                title: Set(None),
                message: Set(Some(message.clone())),
                ..Default::default()
            })
            .await
        };
        if let Err(error) = kept.await {
            tracing::warn!(indexer = %name, %error, "the failed search could not be saved");
        }
        IndexerOutcome {
            indexer_id: id,
            indexer: name,
            releases: 0,
            elapsed_ms: 0,
            error: Some(message),
            skipped: None,
        }
    }

    /// Whether an error is a request safe mode did not let out. It says nothing about how the
    /// indexer is doing.
    fn refused_by_safe_mode(&self, error: &IndexerError) -> bool {
        self.http.safe_mode() && matches!(error, IndexerError::Http(HttpError::Refused(_)))
    }

    #[allow(clippy::too_many_arguments)]
    async fn after_fetch(
        &self,
        row: &indexer_row::Model,
        built: &dyn Indexer,
        session: &Session,
        fetched: &FetchResult,
        request: &SearchRequest,
        source: &str,
        elapsed_ms: i64,
    ) -> Result<()> {
        if let Some(cookies) = &fetched.session.cookies {
            self.keep_cookies(row, cookies.clone()).await?;
        } else if session.cookies.is_some() {
            self.keep_cookies(row, session.cookies.clone()).await?;
        }
        if let Some(caps) = known_caps(built) {
            self.store_caps(row, &caps).await?;
        }
        // An indexer nothing was asked of neither worked nor failed.
        if let Some(why) = &fetched.skipped {
            tracing::debug!(indexer = %row.name, query = %describe_query(&request.query), %why, "indexer not asked");
            return Ok(());
        }
        if fetched.error.as_ref().is_some_and(|e| self.refused_by_safe_mode(e)) {
            return Ok(());
        }
        if request.mode == SearchMode::Rss
            && let Some(feed) = &fetched.feed
        {
            self.store_feed_position(row.id, request.query.kind, &feed.newest).await?;
            if let Some((from, to)) = feed.missed {
                tracing::warn!(
                    indexer = %row.name,
                    kind = request.query.kind.as_str(),
                    "new releases published between {from} and {to} were not read; a search for the missing titles may find them"
                );
            }
        }
        if let Some(error) = &fetched.error {
            self.forget_after(row.id, error);
        }
        match &fetched.error {
            None => self.record_success(row.id).await?,
            Some(IndexerError::TooManyRequests { retry_after }) => {
                let minimum =
                    chrono::Duration::from_std(*retry_after).unwrap_or_else(|_| chrono::Duration::hours(1));
                self.record_failure(
                    row.id,
                    &indexer_error(fetched.error.as_ref().unwrap_or(&IndexerError::Config(String::new()))),
                    minimum,
                    true,
                )
                .await?;
            }
            Some(e @ IndexerError::RequestLimit(_)) => {
                self.record_failure(row.id, &e.to_string(), chrono::Duration::hours(1), true).await?
            }
            Some(e @ IndexerError::Http(h)) if h.is_connection() => {
                self.record_failure(row.id, &e.to_string(), chrono::Duration::zero(), false).await?
            }
            Some(e) => self.record_failure(row.id, &e.to_string(), chrono::Duration::zero(), true).await?,
        }
        let q = &request.query;
        let event_type = if q.is_rss() { "rss" } else { "query" };
        let auth_failed = matches!(fetched.error, Some(IndexerError::Auth(_)));
        // A row for each request sent, which is what the query limit counts. A search that
        // failed before it could send one (capabilities, sign-in) still gets its row.
        let rows = fetched.queries.len().max(1);
        for n in 0..rows {
            let sent = fetched.queries.get(n);
            // What ended the search ended its last request.
            let error = fetched.error.as_ref().filter(|_| n + 1 == rows);
            let elapsed =
                sent.map_or(elapsed_ms, |s| i64::try_from(s.elapsed.as_millis()).unwrap_or(i64::MAX));
            self.add_history(indexer_history::ActiveModel {
                indexer_id: Set(row.id),
                date: Set(mediarr_db::now()),
                event_type: Set(if auth_failed && error.is_some() {
                    "auth".into()
                } else {
                    event_type.into()
                }),
                successful: Set(error.is_none() && sent.is_none_or(|s| s.status.is_some())),
                source: Set(source.to_string()),
                query: Set(Some(text::fitted(&describe_query(q), 2000))),
                query_type: Set(Some(q.kind.as_str().into())),
                categories: Set(Some(described_categories(q))),
                results: Set(Some(i32::try_from(sent.map_or(0, |s| s.releases)).unwrap_or(i32::MAX))),
                elapsed_ms: Set(Some(elapsed)),
                title: Set(None),
                message: Set(error.map(|e| text::fitted(&e.to_string(), 2000))),
                ..Default::default()
            })
            .await?;
        }
        Ok(())
    }

    async fn add_history(&self, row: indexer_history::ActiveModel) -> Result<()> {
        let saved = row.insert(self.db.conn()).await?;
        self.events.publish("indexerHistory", Action::Created, Some(saved.id), &HistoryRecord::from(saved));
        Ok(())
    }

    fn release_resource(
        &self,
        row: &indexer_row::Model,
        info: &IndexerInfo,
        release: Release,
    ) -> ReleaseResource {
        let now = Utc::now();
        let age_minutes = release.publish_date.map_or(0, |d| (now - d).num_minutes());
        let link = release.download_url.clone().or_else(|| release.magnet_url.clone());
        let proxied = link
            .as_deref()
            .map(|l| self.proxied_link(row.id, l, release.title.as_deref().unwrap_or("release")));
        let leechers = match (release.peers, release.seeders) {
            (Some(p), Some(s)) => Some((p - s).max(0)),
            _ => None,
        };
        let file_name = format!(
            "{}.{}",
            crate::cardigann::filters::valid_file_name(release.title.as_deref().unwrap_or("release")),
            if info.protocol == Protocol::Usenet { "nzb" } else { "torrent" }
        );
        ReleaseResource {
            indexer_id: row.id,
            indexer: row.name.clone(),
            protocol: info.protocol,
            privacy: info.privacy,
            indexer_priority: row.priority,
            age: age_minutes / (60 * 24),
            age_hours: age_minutes as f64 / 60.0,
            leechers,
            proxied_download_url: proxied,
            file_name,
            release,
        }
    }

    // ----- downloads -----------------------------------------------------------------------

    fn secret(&self) -> String {
        if let Ok(mut slot) = self.secret.lock() {
            if let Some(s) = slot.as_ref() {
                return s.clone();
            }
            let stored = self.settings.get_raw(SECRET_KEY).and_then(|v| v.as_str().map(str::to_string));
            let secret = stored.unwrap_or_else(random_secret);
            *slot = Some(secret.clone());
            return secret;
        }
        random_secret()
    }

    /// Keeps the link secret across restarts.
    pub async fn ensure_secret(&self) -> Result<()> {
        if self.settings.get_raw(SECRET_KEY).is_none() {
            let secret = self.secret();
            self.settings.set_raw(SECRET_KEY, Json::String(secret)).await?;
        }
        Ok(())
    }

    fn signature(&self, indexer_id: i64, link: &str) -> String {
        let mut h = sha1::Sha1::new();
        h.update(self.secret().as_bytes());
        h.update(b"\n");
        h.update(indexer_id.to_string().as_bytes());
        h.update(b"\n");
        h.update(link.as_bytes());
        h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
    }

    /// A key for one use, made from the kept secret.
    fn key_for(&self, purpose: &str) -> hmac::Tag {
        let secret = hmac::Key::new(hmac::HMAC_SHA256, self.secret().as_bytes());
        hmac::sign(&secret, purpose.as_bytes())
    }

    fn link_cipher(&self) -> Option<aead::LessSafeKey> {
        let key = self.key_for("link cipher");
        aead::UnboundKey::new(&aead::AES_256_GCM, key.as_ref()).ok().map(aead::LessSafeKey::new)
    }

    /// Enciphers a link: a download address can hold the indexer's API key or a passkey. The
    /// nonce is made from what is enciphered, so a release has the same link every time and
    /// two links do not share a nonce.
    fn seal(&self, indexer_id: i64, link: &str) -> Vec<u8> {
        let owner = indexer_id.to_string();
        let nonces = hmac::Key::new(hmac::HMAC_SHA256, self.key_for("link nonce").as_ref());
        let tag = hmac::sign(&nonces, format!("{owner}\n{link}").as_bytes());
        let mut nonce = [0; aead::NONCE_LEN];
        nonce.copy_from_slice(&tag.as_ref()[..aead::NONCE_LEN]);
        let mut data = link.as_bytes().to_vec();
        let sealed = self.link_cipher().is_some_and(|cipher| {
            let nonce = aead::Nonce::assume_unique_for_key(nonce);
            cipher.seal_in_place_append_tag(nonce, aead::Aad::from(owner.as_bytes()), &mut data).is_ok()
        });
        // A link that could not be enciphered is one that does not open, never a plain one.
        if !sealed {
            data.clear();
        }
        [nonce.as_slice(), data.as_slice()].concat()
    }

    fn unseal(&self, indexer_id: i64, sealed: &[u8]) -> Option<String> {
        let (nonce, data) = sealed.split_at_checked(aead::NONCE_LEN)?;
        let nonce = aead::Nonce::try_assume_unique_for_key(nonce).ok()?;
        let mut data = data.to_vec();
        let owner = indexer_id.to_string();
        let plain =
            self.link_cipher()?.open_in_place(nonce, aead::Aad::from(owner.as_bytes()), &mut data).ok()?;
        String::from_utf8(plain.to_vec()).ok()
    }

    /// The address below the API a release's file is fetched from through Mediarr.
    pub fn proxied_link(&self, indexer_id: i64, link: &str, title: &str) -> String {
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.seal(indexer_id, link));
        format!(
            "indexer/{indexer_id}/download?link={encoded}&sig={}&file={}",
            self.signature(indexer_id, link),
            crate::cardigann::template::url_encode(title)
        )
    }

    /// Reads a link made by [`Self::proxied_link`]; a link that was not made here is refused.
    pub fn open_link(&self, indexer_id: i64, encoded: &str, sig: &str) -> Result<String> {
        use base64::Engine as _;
        let link = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded.trim_end_matches('='))
            .ok()
            .and_then(|sealed| self.unseal(indexer_id, &sealed))
            .filter(|link| self.signature(indexer_id, link) == sig);
        link.ok_or_else(|| Error::invalid("the link was not made by this server"))
    }

    /// The address behind a link of [`Self::proxied_link`], as search answers give it.
    fn behind(&self, indexer_id: i64, link: &str) -> Result<String> {
        let query = link
            .strip_prefix(&format!("indexer/{indexer_id}/download?"))
            .ok_or_else(|| Error::invalid("the link is not one of this indexer"))?;
        let of = |name: &str| {
            url::form_urlencoded::parse(query.as_bytes())
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default()
        };
        self.open_link(indexer_id, &of("link"), &of("sig"))
    }

    /// Takes out of a release that is shown to others what its addresses may hold: the
    /// indexer's API key or a passkey. An address is replaced by the link the file is fetched
    /// through Mediarr with, which [`Self::download`] takes too, and a guid that is the address
    /// by a name that stands for it. A magnet link stays.
    pub fn conceal(&self, indexer_id: i64, release: &mut Release) {
        let title = release.title.clone().unwrap_or_else(|| "release".into());
        for address in [&mut release.download_url, &mut release.magnet_url].into_iter().flatten() {
            if address.trim().is_empty() || address.starts_with("magnet:") {
                continue;
            }
            if release.guid.as_deref() == Some(address.as_str()) {
                release.guid = Some(format!("urn:mediarr:{}", self.signature(indexer_id, address)));
            }
            *address = self.proxied_link(indexer_id, address, &title);
        }
    }

    /// The address a grab is sent on to in place of the file, for an indexer set to redirect:
    /// the asking program then fetches the file from the site itself, and so sees what the
    /// address holds, the indexer's key included. `None` when Mediarr is to fetch the file.
    pub async fn redirect(
        &self,
        indexer_id: i64,
        link: &str,
        source: &str,
        title: Option<&str>,
    ) -> Result<Option<String>> {
        let row = self.row(indexer_id).await?;
        if !row.redirect {
            return Ok(None);
        }
        let (address, title) = self.asked_for(indexer_id, link, title)?;
        let Ok(url) = Url::parse(&address) else { return Ok(None) };
        if !matches!(url.scheme(), "http" | "https") || !self.live(&row)?.info().supports_redirect {
            return Ok(None);
        }
        self.check_grab(&row, &address).await?;
        self.record_grab(row.id, source, title, None, None).await;
        Ok(Some(url.to_string()))
    }

    /// Fetches a release's file through its indexer.
    pub async fn download(&self, indexer_id: i64, link: &str, source: &str) -> Result<Download> {
        self.download_titled(indexer_id, link, source, None).await
    }

    /// [`Self::download`] of a release with this title, which the history names the grab by.
    /// Without one it takes the title a link of Mediarr or a magnet link carries.
    pub async fn download_titled(
        &self,
        indexer_id: i64,
        link: &str,
        source: &str,
        title: Option<&str>,
    ) -> Result<Download> {
        let row = self.row(indexer_id).await?;
        let (link, title) = self.asked_for(indexer_id, link, title)?;
        self.check_grab(&row, &link).await?;
        let link = link.as_str();
        let built = self.live(&row)?;
        let mut session = self.session(&row).await?;
        let started = std::time::Instant::now();
        let outcome = fetch_file(built.as_ref(), &mut session, link).await;
        let elapsed_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        let error = outcome.as_ref().err().map(ToString::to_string);
        self.record_grab(row.id, source, title, Some(elapsed_ms), error).await;
        match outcome {
            Ok(d) => {
                let kept = async {
                    self.record_success(row.id).await?;
                    self.keep_cookies(&row, session.cookies.clone()).await
                };
                if let Err(error) = kept.await {
                    tracing::warn!(indexer = %row.name, %error, "the indexer's status could not be saved after a grab");
                }
                Ok(d)
            }
            Err(e) => {
                let minimum = match &e {
                    IndexerError::TooManyRequests { retry_after } => chrono::Duration::from_std(*retry_after)
                        .unwrap_or_else(|_| chrono::Duration::hours(1)),
                    _ => chrono::Duration::zero(),
                };
                self.forget_after(row.id, &e);
                if !matches!(e, IndexerError::ReleaseUnavailable) {
                    // The caller is told what the fetch ran into, whether or not it is kept.
                    if let Err(error) = self.record_failure(row.id, &e.to_string(), minimum, true).await {
                        tracing::warn!(indexer = %row.name, %error, "the indexer's status could not be saved");
                    }
                }
                Err(match e {
                    IndexerError::ReleaseUnavailable => Error::not_found("the release on the indexer"),
                    other => Error::conflict(format!("the download from {} failed: {other}", row.name)),
                })
            }
        }
    }

    /// The address and title of what a grab asks for. A release from a search answer comes
    /// with a link of Mediarr in place of its address, and that link names the release.
    fn asked_for(
        &self,
        indexer_id: i64,
        link: &str,
        title: Option<&str>,
    ) -> Result<(String, Option<String>)> {
        let own = link.starts_with("indexer/");
        let address = if own { self.behind(indexer_id, link)? } else { link.to_string() };
        let title = title
            .map(str::to_string)
            .filter(|t| !t.trim().is_empty())
            .or_else(|| crate::parse_util::query_argument(link, "file").filter(|_| own))
            .or_else(|| crate::parse_util::query_argument(&address, "dn"));
        Ok((address, title))
    }

    /// Refuses a grab the indexer may not be asked for.
    async fn check_grab(&self, row: &indexer_row::Model, address: &str) -> Result<()> {
        if !row.enable {
            return Err(Error::conflict(format!("indexer {} is disabled", row.name)));
        }
        // To the site, fetching a file is a grab.
        if self.http.safe_mode() && !address.starts_with("magnet:") {
            return Err(Error::conflict(format!("safe mode is on: no release is fetched from {}", row.name)));
        }
        if self.limit_reached(row, true).await? {
            return Err(Error::conflict(format!("the grab limit of {} is reached", row.name)));
        }
        Ok(())
    }

    /// Writes a grab into the history. A grab that happened is not failed because it could not
    /// be written down.
    async fn record_grab(
        &self,
        indexer_id: i64,
        source: &str,
        title: Option<String>,
        elapsed_ms: Option<i64>,
        error: Option<String>,
    ) {
        let written = self
            .add_history(indexer_history::ActiveModel {
                indexer_id: Set(indexer_id),
                date: Set(mediarr_db::now()),
                event_type: Set("grab".into()),
                successful: Set(error.is_none()),
                source: Set(text::fitted(source, 100)),
                query: Set(None),
                query_type: Set(None),
                categories: Set(None),
                results: Set(None),
                elapsed_ms: Set(elapsed_ms),
                title: Set(title.map(|t| text::fitted(&t, 500))),
                message: Set(error.map(|e| text::fitted(&e, 2000))),
                ..Default::default()
            })
            .await;
        if let Err(error) = written {
            tracing::warn!(indexer = indexer_id, %error, "a grab could not be written into the history");
        }
    }

    // ----- history and statistics ----------------------------------------------------------

    pub async fn history(
        &self,
        paging: mediarr_core::paging::Paging,
        indexer_ids: &[i64],
        event_type: Option<&str>,
        successful: Option<bool>,
    ) -> Result<HistoryPage> {
        let mut q = indexer_history::Entity::find();
        if !indexer_ids.is_empty() {
            q = q.filter(indexer_history::Column::IndexerId.is_in(indexer_ids.iter().copied()));
        }
        if let Some(t) = event_type {
            q = q.filter(indexer_history::Column::EventType.eq(t));
        }
        if let Some(s) = successful {
            q = q.filter(indexer_history::Column::Successful.eq(s));
        }
        let total = q.clone().count(self.db.conn()).await?;
        let records = q
            .order_by_desc(indexer_history::Column::Date)
            .order_by_desc(indexer_history::Column::Id)
            .offset(paging.offset())
            .limit(paging.page_size())
            .all(self.db.conn())
            .await?
            .into_iter()
            .map(HistoryRecord::from)
            .collect();
        Ok(HistoryPage { page: paging.page(), page_size: paging.page_size(), total_records: total, records })
    }

    pub async fn history_since(
        &self,
        since: DateTime<Utc>,
        event_type: Option<&str>,
    ) -> Result<Vec<HistoryRecord>> {
        let mut q = indexer_history::Entity::find().filter(indexer_history::Column::Date.gte(since));
        if let Some(t) = event_type {
            q = q.filter(indexer_history::Column::EventType.eq(t));
        }
        Ok(q.order_by_desc(indexer_history::Column::Date)
            .limit(10_000)
            .all(self.db.conn())
            .await?
            .into_iter()
            .map(HistoryRecord::from)
            .collect())
    }

    pub async fn clear_history(&self) -> Result<u64> {
        self.events.allow_change()?;
        let cleared = indexer_history::Entity::delete_many().exec(self.db.conn()).await?.rows_affected;
        self.history_changed();
        Ok(cleared)
    }

    /// Removes history older than the retention period.
    pub async fn clean_history(&self) -> Result<u64> {
        let days = self.settings().history_retention_days;
        if days == 0 {
            return Ok(0);
        }
        let before = Utc::now() - chrono::Duration::days(i64::from(days));
        let removed = indexer_history::Entity::delete_many()
            .filter(indexer_history::Column::Date.lt(before))
            .exec(self.db.conn())
            .await?
            .rows_affected;
        if removed > 0 {
            self.history_changed();
        }
        Ok(removed)
    }

    /// Has the pages that show the history read it again.
    fn history_changed(&self) {
        self.events.publish("indexerHistory", Action::Sync, None, &Json::Null);
    }

    /// Removes the status and history of indexers that no longer exist.
    pub async fn clean_orphans(&self) -> Result<(u64, u64)> {
        let ids: Vec<i64> =
            indexer_row::Entity::find().all(self.db.conn()).await?.into_iter().map(|r| r.id).collect();
        let statuses = indexer_status::Entity::delete_many()
            .filter(indexer_status::Column::IndexerId.is_not_in(ids.clone()))
            .exec(self.db.conn())
            .await?
            .rows_affected;
        let history = indexer_history::Entity::delete_many()
            .filter(indexer_history::Column::IndexerId.is_not_in(ids))
            .exec(self.db.conn())
            .await?
            .rows_affected;
        Ok((statuses, history))
    }

    /// Indexers whose implementation upstream retired: obsolete native ones and those on a
    /// blocklisted definition.
    pub async fn outdated(&self) -> Result<Vec<String>> {
        let rows =
            indexer_row::Entity::find().order_by_asc(indexer_row::Column::Name).all(self.db.conn()).await?;
        Ok(rows
            .into_iter()
            .filter(|r| {
                native::is_obsolete(&r.implementation)
                    || (r.implementation == "Cardigann"
                        && r.definition.as_deref().is_some_and(|d| {
                            cardigann::BLOCKLIST.contains(&d)
                                && self.catalog().entries().any(|e| e.file == d && !e.custom)
                        }))
            })
            .map(|r| r.name)
            .collect())
    }

    pub async fn stats(
        &self,
        start: Option<DateTime<Utc>>,
        end: Option<DateTime<Utc>>,
        indexer_ids: &[i64],
    ) -> Result<Stats> {
        let mut q = indexer_history::Entity::find();
        if let Some(s) = start {
            q = q.filter(indexer_history::Column::Date.gte(s));
        }
        if let Some(e) = end {
            q = q.filter(indexer_history::Column::Date.lte(e));
        }
        if !indexer_ids.is_empty() {
            q = q.filter(indexer_history::Column::IndexerId.is_in(indexer_ids.iter().copied()));
        }
        // Without the texts, which are most of a row: a period can hold hundreds of thousands,
        // and nothing is counted by them.
        let none = || Expr::value(Option::<String>::None);
        let rows = q
            .select_only()
            .columns([
                indexer_history::Column::Id,
                indexer_history::Column::IndexerId,
                indexer_history::Column::Date,
                indexer_history::Column::EventType,
                indexer_history::Column::Successful,
                indexer_history::Column::Source,
                indexer_history::Column::ElapsedMs,
            ])
            .column_as(none(), "query")
            .column_as(none(), "query_type")
            .column_as(none(), "categories")
            .column_as(Expr::value(Option::<i32>::None), "results")
            .column_as(none(), "title")
            .column_as(none(), "message")
            .into_model::<indexer_history::Model>()
            .all(self.db.conn())
            .await?;
        let names: HashMap<i64, String> = indexer_row::Entity::find()
            .all(self.db.conn())
            .await?
            .into_iter()
            .map(|r| (r.id, r.name))
            .collect();
        Ok(aggregate(&rows, &names))
    }

    // ----- app profiles ----------------------------------------------------------------------

    pub async fn default_profile(&self) -> Result<app_profile::Model> {
        if let Some(p) =
            app_profile::Entity::find().order_by_asc(app_profile::Column::Id).one(self.db.conn()).await?
        {
            return Ok(p);
        }
        Ok(app_profile::ActiveModel {
            name: Set("Standard".into()),
            enable_rss: Set(true),
            enable_automatic_search: Set(true),
            enable_interactive_search: Set(true),
            minimum_seeders: Set(1),
            ..Default::default()
        }
        .insert(self.db.conn())
        .await?)
    }

    pub async fn profiles(&self) -> Result<Vec<AppProfile>> {
        self.default_profile().await?;
        Ok(app_profile::Entity::find()
            .order_by_asc(app_profile::Column::Name)
            .all(self.db.conn())
            .await?
            .into_iter()
            .map(AppProfile::from)
            .collect())
    }

    pub async fn profile(&self, id: i64) -> Result<AppProfile> {
        app_profile::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .map(AppProfile::from)
            .ok_or_else(|| Error::not_found(format!("app profile {id}")))
    }

    fn checked_profile(input: &AppProfileInput) -> Result<String> {
        let name = text::required("the name of an app profile", &input.name, 190)?;
        if !(0..=10_000).contains(&input.minimum_seeders) {
            return Err(Error::invalid("the minimum seeders are 0 to 10000"));
        }
        Ok(name)
    }

    pub async fn create_profile(&self, input: AppProfileInput) -> Result<AppProfile> {
        self.events.allow_change()?;
        let name = Self::checked_profile(&input)?;
        let row = app_profile::ActiveModel {
            name: Set(name.clone()),
            enable_rss: Set(input.enable_rss),
            enable_automatic_search: Set(input.enable_automatic_search),
            enable_interactive_search: Set(input.enable_interactive_search),
            minimum_seeders: Set(input.minimum_seeders),
            ..Default::default()
        }
        .insert(self.db.conn())
        .await
        .map_err(|e| conflict(e, &name))?;
        let p = AppProfile::from(row);
        self.events.publish("appProfile", Action::Created, Some(p.id), &p);
        Ok(p)
    }

    pub async fn update_profile(&self, id: i64, input: AppProfileInput) -> Result<AppProfile> {
        self.events.allow_change()?;
        let name = Self::checked_profile(&input)?;
        let row = app_profile::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("app profile {id}")))?;
        let mut active: app_profile::ActiveModel = row.into();
        active.name = Set(name.clone());
        active.enable_rss = Set(input.enable_rss);
        active.enable_automatic_search = Set(input.enable_automatic_search);
        active.enable_interactive_search = Set(input.enable_interactive_search);
        active.minimum_seeders = Set(input.minimum_seeders);
        let p = AppProfile::from(active.update(self.db.conn()).await.map_err(|e| conflict(e, &name))?);
        self.events.publish("appProfile", Action::Updated, Some(id), &p);
        Ok(p)
    }

    pub async fn delete_profile(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        self.profile(id).await?;
        let users = indexer_row::Entity::find()
            .filter(indexer_row::Column::AppProfileId.eq(id))
            .count(self.db.conn())
            .await?;
        if users > 0 {
            return Err(Error::conflict(format!("the app profile is used by {users} indexers")));
        }
        if app_profile::Entity::find().count(self.db.conn()).await? <= 1 {
            return Err(Error::conflict("the last app profile cannot be deleted"));
        }
        app_profile::Entity::delete_by_id(id).exec(self.db.conn()).await?;
        self.events.deleted("appProfile", id);
        Ok(())
    }

    // ----- proxies ---------------------------------------------------------------------------

    pub fn proxy_schema() -> Vec<ProxyResource> {
        PROXY_IMPLEMENTATIONS
            .iter()
            .map(|(implementation, name)| ProxyResource {
                id: 0,
                name: (*name).into(),
                implementation: (*implementation).into(),
                fields: proxy_fields(implementation),
                tags: Vec::new(),
            })
            .collect()
    }

    async fn proxy_resource(&self, row: indexer_proxy::Model) -> Result<ProxyResource> {
        let tags = self.tags.of(PROXY_RESOURCE, row.id).await?;
        let fields = fill(proxy_fields(&row.implementation), &fields_from_json(&row.settings));
        Ok(ProxyResource { id: row.id, name: row.name, implementation: row.implementation, fields, tags })
    }

    pub async fn proxies(&self) -> Result<Vec<ProxyResource>> {
        let mut out = Vec::new();
        for row in indexer_proxy::Entity::find()
            .order_by_asc(indexer_proxy::Column::Name)
            .all(self.db.conn())
            .await?
        {
            out.push(self.proxy_resource(row).await?);
        }
        Ok(out)
    }

    pub async fn proxy(&self, id: i64) -> Result<ProxyResource> {
        let row = indexer_proxy::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("indexer proxy {id}")))?;
        self.proxy_resource(row).await
    }

    /// Checks a proxy's input; a secret sent back masked keeps the stored one.
    fn checked_proxy(input: &ProxyInput, stored: Option<&Json>) -> Result<(String, Json)> {
        let name = text::required("the name of an indexer proxy", &input.name, 190)?;
        if !PROXY_IMPLEMENTATIONS.iter().any(|(i, _)| *i == input.implementation) {
            return Err(Error::invalid(format!(
                "{:?} is not an indexer proxy; use FlareSolverr, Http, Socks4 or Socks5",
                input.implementation
            )));
        }
        let mut map = stored.and_then(Json::as_object).cloned().unwrap_or_default();
        for f in &input.fields {
            text::check("a field name", &f.name, 100)?;
            let value = match &f.value {
                Json::String(s) if s == SECRET_MASK => {
                    if map.contains_key(&f.name) {
                        continue;
                    }
                    return Err(nothing_to_keep(&f.name));
                }
                Json::String(s) => Json::String(text::line(&format!("the field {}", f.name), s, 2000)?),
                Json::Number(_) | Json::Null | Json::Bool(_) => f.value.clone(),
                _ => return Err(Error::invalid(format!("the field {} must be text or a number", f.name))),
            };
            map.insert(f.name.clone(), value);
        }
        let settings = Json::Object(map);
        let fields = fields_from_json(&settings);
        if input.implementation == "FlareSolverr" {
            let host = field_text(&fields, "host").unwrap_or_default();
            match Url::parse(host.trim()) {
                Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {}
                _ => {
                    return Err(Error::invalid(
                        "host: must be the http address of FlareSolverr, for example http://localhost:8191/",
                    ));
                }
            }
            if field_text(&fields, "requestTimeout")
                .and_then(|t| t.parse::<u64>().ok())
                .is_none_or(|t| !(1..=180).contains(&t))
            {
                return Err(Error::invalid("requestTimeout: must be 1 to 180 seconds"));
            }
        } else {
            let host = field_text(&fields, "host").unwrap_or_default();
            let host = host.trim();
            if host.is_empty()
                || host.contains("://")
                || host.contains('/')
                || host.chars().any(char::is_whitespace)
            {
                return Err(Error::invalid(
                    "host: must be the proxy's host name or address, without a scheme or path",
                ));
            }
            if field_text(&fields, "port").and_then(|p| p.parse::<u16>().ok()).is_none_or(|p| p == 0) {
                return Err(Error::invalid("port: must be 1 to 65535"));
            }
        }
        Ok((name, settings))
    }

    pub async fn create_proxy(&self, input: ProxyInput) -> Result<ProxyResource> {
        self.events.allow_change()?;
        let (name, settings) = Self::checked_proxy(&input, None)?;
        // The proxy and its tags in one write: a tag that does not exist leaves neither.
        let id = self
            .db
            .write(|txn| {
                let (name, settings, input) = (name.clone(), settings.clone(), input.clone());
                async move {
                    let row = indexer_proxy::ActiveModel {
                        name: Set(name.clone()),
                        implementation: Set(input.implementation),
                        settings: Set(settings),
                        ..Default::default()
                    }
                    .insert(&*txn)
                    .await
                    .map_err(|e| conflict(e, &name))?;
                    replace_links(&txn, PROXY_RESOURCE, row.id, &input.tags).await?;
                    Ok::<_, Error>(row.id)
                }
            })
            .await?;
        self.tags_changed();
        let p = self.proxy(id).await?;
        self.events.publish(PROXY_RESOURCE, Action::Created, Some(p.id), &p);
        Ok(p)
    }

    pub async fn update_proxy(&self, id: i64, input: ProxyInput) -> Result<ProxyResource> {
        self.events.allow_change()?;
        let row = indexer_proxy::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("indexer proxy {id}")))?;
        if row.implementation != input.implementation {
            return Err(Error::invalid("the implementation of an indexer proxy cannot change"));
        }
        let (name, settings) = Self::checked_proxy(&input, Some(&row.settings))?;
        self.db
            .write(|txn| {
                let (row, name, settings, tags) =
                    (row.clone(), name.clone(), settings.clone(), input.tags.clone());
                async move {
                    let mut active: indexer_proxy::ActiveModel = row.into();
                    active.name = Set(name.clone());
                    active.settings = Set(settings);
                    active.update(&*txn).await.map_err(|e| conflict(e, &name))?;
                    replace_links(&txn, PROXY_RESOURCE, id, &tags).await?;
                    Ok::<_, Error>(())
                }
            })
            .await?;
        self.tags_changed();
        let p = self.proxy(id).await?;
        self.events.publish(PROXY_RESOURCE, Action::Updated, Some(id), &p);
        Ok(p)
    }

    pub async fn delete_proxy(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        self.proxy(id).await?;
        self.tags.clear_for(PROXY_RESOURCE, id).await?;
        indexer_proxy::Entity::delete_by_id(id).exec(self.db.conn()).await?;
        self.events.deleted(PROXY_RESOURCE, id);
        Ok(())
    }

    /// Tests a proxy: FlareSolverr must answer as itself; an HTTP or SOCKS proxy must carry a
    /// request to the site of an indexer (one that shares a tag with it, or any enabled one).
    /// `saved` is the id of the proxy being edited, whose stored password the form's mask
    /// stands for; without it the proxy of the form's name is taken.
    pub async fn test_proxy(&self, input: ProxyInput, saved: Option<i64>) -> Result<TestResult> {
        let found = match saved {
            Some(id) => indexer_proxy::Entity::find_by_id(id),
            None => indexer_proxy::Entity::find().filter(indexer_proxy::Column::Name.eq(input.name.trim())),
        };
        let found = found.one(self.db.conn()).await?.filter(|row| row.implementation == input.implementation);
        self.test_proxy_with(input, found.as_ref().map(|row| &row.settings)).await
    }

    /// Tests a saved proxy with its stored settings.
    pub async fn test_saved_proxy(&self, id: i64) -> Result<TestResult> {
        Ok(self.check_saved_proxy(id).await?.into())
    }

    /// [`Self::test_saved_proxy`], telling a proxy that fails from one that could not be tried.
    pub(crate) async fn check_saved_proxy(&self, id: i64) -> Result<ProxyTrial> {
        let row = indexer_proxy::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("indexer proxy {id}")))?;
        let tags = self.tags.of(PROXY_RESOURCE, id).await?;
        let input = ProxyInput {
            name: row.name.clone(),
            implementation: row.implementation.clone(),
            fields: Vec::new(),
            tags,
        };
        self.try_proxy(input, Some(&row.settings)).await
    }

    /// Tests a proxy given as input, over stored settings when it has them.
    pub async fn test_proxy_with(&self, input: ProxyInput, stored: Option<&Json>) -> Result<TestResult> {
        Ok(self.try_proxy(input, stored).await?.into())
    }

    async fn try_proxy(&self, input: ProxyInput, stored: Option<&Json>) -> Result<ProxyTrial> {
        let (_, settings) = match Self::checked_proxy(&input, stored) {
            Ok(v) => v,
            Err(Error::Invalid(m)) => return Ok(ProxyTrial::Fails(m)),
            Err(e) => return Err(e),
        };
        let fields = fields_from_json(&settings);
        match proxy_choice(&input.implementation, &fields) {
            Some(ProxyChoice::FlareSolverr(proxy)) => {
                let mut req = HttpRequest::get(proxy.host.trim());
                req.timeout = Some(Duration::from_secs(15));
                Ok(match self.http.send(&req).await {
                    Ok(r) if r.is_success() && String::from_utf8_lossy(&r.body).contains("FlareSolverr") => {
                        ProxyTrial::Works("FlareSolverr answered".into())
                    }
                    Ok(r) => ProxyTrial::Fails(format!(
                        "the address answered with status {}, not as FlareSolverr",
                        r.status
                    )),
                    Err(e) => ProxyTrial::Fails(e.to_string()),
                })
            }
            Some(ProxyChoice::Outbound(proxy)) => self.check_outbound(&proxy, &input.tags).await,
            None => Ok(ProxyTrial::Fails("the proxy's settings are incomplete".into())),
        }
    }

    /// Tries an HTTP or SOCKS proxy against the sites of enabled indexers, those sharing a tag
    /// with it first. The proxy works when one of them answers through it. When none does, it
    /// fails only if it takes no connection or refuses its user: a site that is down says
    /// nothing about it.
    pub(crate) async fn check_outbound(&self, proxy: &OutboundProxy, tags: &[i64]) -> Result<ProxyTrial> {
        let sites = self.proxy_test_sites(proxy, tags).await?;
        if sites.is_empty() {
            return Ok(ProxyTrial::Unknown(
                "there is no indexer to test the proxy against; add one first".into(),
            ));
        }
        let http = match self.http.client().via_proxy(proxy) {
            Ok(c) => self.http.with_client(c),
            Err(e) => return Ok(ProxyTrial::Fails(e.to_string())),
        };
        let refused = |e: &HttpError| matches!(e, HttpError::Connect(why) if why == PROXY_SIGN_IN);
        let mut tries = tokio::task::JoinSet::new();
        for (order, site) in sites.into_iter().enumerate() {
            let http = http.clone();
            tries.spawn(async move {
                let mut req = HttpRequest::get(site.clone());
                req.timeout = Some(Duration::from_secs(20));
                let answer = http.send(&req).await;
                (order, site, answer)
            });
        }
        let mut failures = Vec::new();
        while let Some(done) = tries.join_next().await {
            let Ok((order, site, answer)) = done else { continue };
            match answer {
                Ok(r) if r.status == 407 => return Ok(ProxyTrial::Fails(PROXY_SIGN_IN.into())),
                Ok(r) => {
                    return Ok(ProxyTrial::Works(format!(
                        "{site} answered through the proxy with status {}",
                        r.status
                    )));
                }
                Err(e) if refused(&e) => return Ok(ProxyTrial::Fails(PROXY_SIGN_IN.into())),
                Err(e) => failures.push((order, format!("{site}: {e}"))),
            }
        }
        if let Err(why) = self.http.client().reach_proxy(proxy).await {
            return Ok(ProxyTrial::Fails(format!(
                "{} takes no connection on port {}: {why}",
                proxy.host, proxy.port
            )));
        }
        failures.sort();
        let first = failures.into_iter().next().map(|(_, message)| message).unwrap_or_default();
        Ok(ProxyTrial::Unknown(format!("no indexer's site answered through the proxy; {first}")))
    }

    /// The sites to try a proxy against: of up to three enabled indexers whose requests go
    /// through it.
    async fn proxy_test_sites(&self, proxy: &OutboundProxy, proxy_tags: &[i64]) -> Result<Vec<String>> {
        let list = self.list().await?;
        let tagged = list.iter().filter(|i| i.enable && i.tags.iter().any(|t| proxy_tags.contains(t)));
        let any = list.iter().filter(|i| i.enable);
        let mut sites: Vec<String> = Vec::new();
        for indexer in tagged.chain(any) {
            let site = &indexer.site_link;
            let carried = Url::parse(site)
                .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && proxy.carries(&url));
            if carried && !sites.contains(site) {
                sites.push(site.clone());
                if sites.len() == 3 {
                    break;
                }
            }
        }
        Ok(sites)
    }

    // ----- media types -----------------------------------------------------------------------

    /// Takes what the media types declared about their use of the indexers.
    pub fn set_uses(&self, uses: Vec<(String, IndexerUse)>) {
        if let Ok(mut slot) = self.uses.write() {
            *slot = uses;
        }
    }

    /// What a media type declared about its use of the indexers.
    pub fn use_of(&self, media_type: &str) -> Option<IndexerUse> {
        self.uses.read().ok().and_then(|u| u.iter().find(|(id, _)| id == media_type).map(|(_, u)| u.clone()))
    }

    /// The enabled indexers a media type can use: those with a category it searches in. A
    /// media type that declared nothing uses none.
    pub async fn for_media_type(&self, media_type: &str) -> Result<Vec<IndexerResource>> {
        match self.use_of(media_type) {
            Some(usage) => self.for_use(&usage).await,
            None => Ok(Vec::new()),
        }
    }

    /// The enabled indexers a media type with these categories can use. An indexer that has not
    /// said yet which categories it has is one of them: it says so when it is first asked.
    pub async fn for_use(&self, usage: &IndexerUse) -> Result<Vec<IndexerResource>> {
        Ok(self
            .list()
            .await?
            .into_iter()
            .filter(|i| i.enable)
            .filter(|i| {
                capabilities_unknown(i) || categories::serve(&i.capabilities.categories, &usage.categories)
            })
            .collect())
    }

    /// Searches the indexers a media type can use, in its categories: each indexer in the
    /// categories it is set to search for the media type, when it is set to any. The query says
    /// all that is known about what is looked for; each indexer is asked by what it takes.
    pub async fn search_for(
        &self,
        usage: &IndexerUse,
        query: SearchQuery,
        mode: SearchMode,
        source: &str,
    ) -> Result<SearchResults> {
        let indexers = self.for_use(usage).await?;
        let mut groups: Vec<(Vec<u32>, Vec<i64>)> = Vec::new();
        for indexer in &indexers {
            let chosen = |name: &str| -> Vec<u32> {
                indexer
                    .fields
                    .iter()
                    .find(|f| f.name == name)
                    .and_then(|f| f.value.as_array())
                    .map(|list| {
                        list.iter()
                            .filter_map(|v| {
                                v.as_u64()
                                    .and_then(|n| u32::try_from(n).ok())
                                    .or_else(|| v.as_str().and_then(|t| t.trim().parse().ok()))
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let flag = |name: &str, default: bool| -> bool {
                indexer
                    .fields
                    .iter()
                    .find(|f| f.name == name)
                    .and_then(|f| f.value.as_bool())
                    .unwrap_or(default)
            };
            // An anime search by season and episode number goes only to indexers set to
            // take one (upstream's AnimeStandardFormatSearch).
            if query.anime && query.season.is_some() && !flag("animeStandardFormatSearch", true) {
                continue;
            }
            let mut categories = if query.anime { chosen("animeCategories") } else { Vec::new() };
            if categories.is_empty() {
                categories = chosen(usage.setting);
                // The check for new releases is one for all series, anime among them.
                if mode == SearchMode::Rss && usage.setting == "tvCategories" && !categories.is_empty() {
                    for category in chosen("animeCategories") {
                        if !categories.contains(&category) {
                            categories.push(category);
                        }
                    }
                }
            }
            if categories.is_empty() {
                categories = if query.categories.is_empty() {
                    usage.categories.clone()
                } else {
                    query.categories.clone()
                };
            }
            match groups.iter_mut().find(|(c, _)| *c == categories) {
                Some((_, ids)) => ids.push(indexer.id),
                None => groups.push((categories, vec![indexer.id])),
            }
        }
        let mut out = SearchResults { releases: Vec::new(), indexers: Vec::new() };
        let library = LibrarySearch { categories: usage.categories.clone(), ..LibrarySearch::default() };
        // The groups are asked at the same time: indexers that do not answer hold the search up
        // for one timeout, not for one in each group.
        let searches = groups.into_iter().map(|(categories, indexer_ids)| {
            let mut query = query.clone();
            query.categories = categories;
            let request = SearchRequest { query, indexer_ids, mode };
            self.run_search(request, source, Some(library.clone()))
        });
        for found in futures_util::future::join_all(searches).await {
            let found = found?;
            out.releases.extend(found.releases);
            out.indexers.extend(found.indexers);
        }
        Ok(out)
    }
}

/// What of an indexer's status says how it has been doing.
const FAILURE_COLUMNS: [indexer_status::Column; 5] = [
    indexer_status::Column::InitialFailure,
    indexer_status::Column::MostRecentFailure,
    indexer_status::Column::EscalationLevel,
    indexer_status::Column::DisabledTill,
    indexer_status::Column::LastFailureMessage,
];

/// What trying a proxy showed, in words for a person.
#[derive(Debug)]
pub(crate) enum ProxyTrial {
    Works(String),
    Fails(String),
    /// No site answered through it, or there was none to ask, and neither is its fault.
    Unknown(String),
}

impl From<ProxyTrial> for TestResult {
    fn from(trial: ProxyTrial) -> Self {
        let ok = matches!(trial, ProxyTrial::Works(_));
        let (ProxyTrial::Works(message) | ProxyTrial::Fails(message) | ProxyTrial::Unknown(message)) = trial;
        Self { ok, message, problems: Vec::new() }
    }
}

/// The kind of resource indexer proxies are, for tags and events.
pub const PROXY_RESOURCE: &str = "indexerProxy";

const SECRET_KEY: &str = "indexers.linkSecret";

fn random_secret() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..4u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// The kinds of indexer proxy, with their display names.
pub const PROXY_IMPLEMENTATIONS: &[(&str, &str)] =
    &[("FlareSolverr", "FlareSolverr"), ("Http", "HTTP"), ("Socks4", "SOCKS4"), ("Socks5", "SOCKS5")];

fn proxy_fields(implementation: &str) -> Vec<SchemaField> {
    if implementation == "FlareSolverr" {
        return vec![
            SchemaField::new("host", "Host", "textbox", json!("http://localhost:8191/"))
                .help("The address FlareSolverr listens on"),
            SchemaField::new("requestTimeout", "Request timeout", "number", json!(60))
                .help("Seconds FlareSolverr may take to solve a challenge"),
        ];
    }
    vec![
        SchemaField::new("host", "Host", "textbox", json!("")).help("The proxy's host name or address"),
        SchemaField::new("port", "Port", "number", json!(if implementation == "Http" { 8080 } else { 1080 })),
        SchemaField::new("username", "Username", "textbox", json!(""))
            .help("Only when the proxy asks for one"),
        SchemaField::new("password", "Password", "password", json!("")).secret(),
    ]
}

/// How an indexer's requests travel when a proxy applies to it.
#[derive(Debug, Clone)]
enum ProxyChoice {
    FlareSolverr(FlareSolverr),
    Outbound(OutboundProxy),
}

fn proxy_choice(implementation: &str, fields: &[FieldValue]) -> Option<ProxyChoice> {
    let host = field_text(fields, "host").unwrap_or_default();
    if host.trim().is_empty() {
        return None;
    }
    let kind = match implementation {
        "FlareSolverr" => {
            let timeout =
                field_text(fields, "requestTimeout").and_then(|t| t.parse::<u64>().ok()).unwrap_or(60);
            return Some(ProxyChoice::FlareSolverr(FlareSolverr {
                host,
                timeout: Duration::from_secs(timeout),
                proxy: None,
            }));
        }
        "Http" => ProxyKind::Http,
        "Socks4" => ProxyKind::Socks4,
        "Socks5" => ProxyKind::Socks5,
        _ => return None,
    };
    let port = field_text(fields, "port").and_then(|p| p.parse::<u16>().ok()).filter(|p| *p != 0)?;
    Some(ProxyChoice::Outbound(OutboundProxy {
        kind,
        host: host.trim().to_string(),
        port,
        username: field_text(fields, "username").filter(|u| !u.trim().is_empty()),
        password: field_text(fields, "password").filter(|p| !p.is_empty()),
        bypass: Vec::new(),
        bypass_local: false,
        use_ssl: false,
    }))
}

/// How tags change in a bulk change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum TagChange {
    #[default]
    Add,
    Remove,
    Replace,
}

/// A change to several indexers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BulkChange {
    pub ids: Vec<i64>,
    #[serde(default)]
    pub enable: Option<bool>,
    #[serde(default)]
    pub priority: Option<i32>,
    #[serde(default)]
    pub app_profile_id: Option<i64>,
    #[serde(default)]
    pub tags: Option<Vec<i64>>,
    #[serde(default)]
    pub apply_tags: TagChange,
}

/// The refusal of a mask where nothing is stored for it to stand for: it would be saved, and
/// sent to the site, as the value itself.
fn nothing_to_keep(field: &str) -> Error {
    Error::invalid(format!("{field}: enter the value; {SECRET_MASK} only stands for one that is saved"))
}

fn conflict(e: mediarr_db::sea_orm::DbErr, name: &str) -> Error {
    match e.sql_err() {
        Some(mediarr_db::sea_orm::SqlErr::UniqueConstraintViolation(_)) => {
            Error::conflict(format!("the name {name} is taken"))
        }
        _ => Error::Query(e),
    }
}

fn status_resource(s: indexer_status::Model) -> IndexerStatus {
    IndexerStatus {
        indexer_id: s.indexer_id,
        initial_failure: s.initial_failure,
        most_recent_failure: s.most_recent_failure,
        escalation_level: s.escalation_level,
        disabled_till: s.disabled_till,
        message: s.last_failure_message,
    }
}

fn backoff(s: &indexer_status::Model) -> BackOff {
    BackOff {
        initial_failure: s.initial_failure,
        most_recent_failure: s.most_recent_failure,
        escalation_level: s.escalation_level,
        disabled_till: s.disabled_till,
    }
}

fn apply_backoff(s: &mut indexer_status::Model, b: &BackOff) {
    s.initial_failure = b.initial_failure;
    s.most_recent_failure = b.most_recent_failure;
    s.escalation_level = b.escalation_level;
    s.disabled_till = b.disabled_till;
}

/// The settings of a Cardigann indexer from its fields.
pub fn cardigann_settings(fields: &[FieldValue]) -> CardigannSettings {
    let mut values = HashMap::new();
    for f in fields {
        if f.name == "baseUrl" {
            continue;
        }
        if let Some(v) = SettingValue::from_json(&f.value) {
            values.insert(f.name.clone(), v);
        }
    }
    CardigannSettings { base_url: field_text(fields, "baseUrl").filter(|u| !u.trim().is_empty()), values }
}

/// The settings of a Newznab or Torznab indexer from its fields.
pub fn newznab_settings(fields: &[FieldValue]) -> NewznabSettings {
    NewznabSettings {
        base_url: field_text(fields, "baseUrl").unwrap_or_default(),
        api_path: field_text(fields, "apiPath")
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "/api".into()),
        api_key: field_text(fields, "apiKey").filter(|k| !k.trim().is_empty()),
        additional_parameters: field_text(fields, "additionalParameters").filter(|k| !k.trim().is_empty()),
        remove_year: remove_year(fields),
    }
}

/// Whether an indexer is set to leave the year out of searches by name.
fn remove_year(fields: &[FieldValue]) -> bool {
    fields.iter().find(|f| f.name == "removeYear").and_then(|f| f.value.as_bool()).unwrap_or(false)
}

/// Whether two states of an indexer's settings reach the same service with the same account, so
/// that what the indexer said it can do holds for both.
fn same_service(a: &Json, b: &Json) -> bool {
    let of = |settings: &Json| NewznabSettings {
        remove_year: false,
        ..newznab_settings(&fields_from_json(settings))
    };
    of(a) == of(b)
}

/// Whether an indexer that reports what it can do has not been asked yet. Every report has
/// limits, if only the usual ones.
fn capabilities_unknown(indexer: &IndexerResource) -> bool {
    matches!(indexer.implementation.as_str(), "Newznab" | "Torznab")
        && indexer.capabilities.limits_max.is_none()
}

/// What an indexer's record holds of what it said it can do, and when it said so: at the
/// beginning of time where that was not written down.
fn stored_caps(row: &indexer_row::Model) -> Option<(&str, DateTime<Utc>)> {
    let kept = row.capabilities.as_ref()?;
    let read_at = kept.get("readAt").and_then(Json::as_str).and_then(|t| t.parse::<DateTime<Utc>>().ok());
    // A time still to come was written while the clock was wrong.
    let read_at = read_at.filter(|at| *at <= Utc::now()).unwrap_or(DateTime::UNIX_EPOCH);
    Some((kept.get("xml")?.as_str()?, read_at))
}

fn known_caps(indexer: &dyn Indexer) -> Option<(String, DateTime<Utc>)> {
    let any: &dyn std::any::Any = indexer.as_any();
    any.downcast_ref::<Newznab>().and_then(Newznab::caps_document)
}

/// Why an indexer is not asked that failed a short time ago.
const PAUSED: &str = "disabled for a while after failing";

/// The outcome of an indexer that could not be asked at all.
fn not_searched(row: &indexer_row::Model, why: String) -> IndexerOutcome {
    IndexerOutcome {
        indexer_id: row.id,
        indexer: row.name.clone(),
        releases: 0,
        elapsed_ms: 0,
        error: Some(why),
        skipped: None,
    }
}

/// The categories of a search as the history keeps them.
fn described_categories(q: &SearchQuery) -> String {
    text::fitted(&q.categories.iter().map(u32::to_string).collect::<Vec<_>>().join(","), 500)
}

fn describe_query(q: &SearchQuery) -> String {
    let mut parts = Vec::new();
    if let Some(t) = q.term.as_deref().filter(|t| !t.trim().is_empty()) {
        parts.push(t.to_string());
    }
    let mut ids = |name: &str, v: Option<String>| {
        if let Some(v) = v {
            parts.push(format!("{name}:{v}"));
        }
    };
    ids("imdb", q.imdb_id.clone());
    ids("tvdb", q.tvdb_id.map(|v| v.to_string()));
    ids("tmdb", q.tmdb_id.map(|v| v.to_string()));
    ids("tvmaze", q.tvmaze_id.map(|v| v.to_string()));
    ids("trakt", q.trakt_id.map(|v| v.to_string()));
    ids("artist", q.artist.clone());
    ids("album", q.album.clone());
    ids("author", q.author.clone());
    ids("title", q.title.clone());
    let episode = q.episode_search_string();
    if !episode.is_empty() {
        parts.push(episode);
    }
    parts.join(" ")
}

/// Tests an indexer as Prowlarr does: a search that must bring back releases, and for Newznab
/// and Torznab capabilities that allow a useful search.
pub async fn test_indexer(built: &dyn Indexer, session: &mut Session) -> TestResult {
    test_result(try_indexer(built, session).await.map_err(|e| e.to_string()))
}

fn test_result(outcome: std::result::Result<String, String>) -> TestResult {
    let (ok, message) = match outcome {
        Ok(message) => (true, message),
        Err(message) => (false, message),
    };
    TestResult { ok, message, problems: Vec::new() }
}

/// Tests an indexer: what it brought back, or why it does not work.
async fn try_indexer(
    built: &dyn Indexer,
    session: &mut Session,
) -> std::result::Result<String, IndexerError> {
    built.prepare(session).await?;
    let any: &dyn std::any::Any = built.as_any();
    if let Some(nz) = any.downcast_ref::<Newznab>() {
        let caps = nz.fetch_caps(session).await.map_err(|e| match e {
            IndexerError::Http(HttpError::Refused(_)) => e,
            e => IndexerError::Config(format!("the capabilities could not be read: {e}")),
        })?;
        Newznab::check_caps(&caps.capabilities)?;
    }
    let query = SearchQuery {
        kind: SearchType::Search,
        term: if built.info().supports_rss { None } else { Some("test".into()) },
        interactive: true,
        ..SearchQuery::default()
    };
    let fetched = indexer::fetch(built, session, &query).await;
    if let Some(cookies) = fetched.session.cookies {
        session.cookies = cookies;
    }
    if let Some(e) = fetched.error {
        return Err(e);
    }
    if fetched.releases.is_empty() {
        return Err(IndexerError::Config(
            "the query brought back no results; check the settings and that the site works in a browser"
                .into(),
        ));
    }
    Ok(format!("{} releases found", fetched.releases.len()))
}

/// Fetches a release's file: a magnet link as it is, a link through the indexer's download
/// steps, following redirects to a magnet link.
pub async fn fetch_file(
    built: &dyn Indexer,
    session: &mut Session,
    link: &str,
) -> std::result::Result<Download, IndexerError> {
    if link.starts_with("magnet:") {
        return Ok(Download::Magnet(link.to_string()));
    }
    // The address is not repeated: it can hold a key, and the message is kept in the history.
    let url = mediarr_http::Url::parse(link)
        .map_err(|_| IndexerError::Download("the release's address is not an address".into()))?;
    built.prepare(session).await?;
    let mut request = built.download_request(session, &url).await?;
    if request.url.starts_with("magnet:") {
        return Ok(Download::Magnet(request.url));
    }
    request.rate_limit = request.rate_limit.max(built.rate_limit());
    if request.timeout.is_none() {
        request.timeout = Some(session.timeout);
    }
    let mut response = built.send_download(session, &request).await?;
    let torrent = built.info().protocol == Protocol::Torrent;
    // A torrent is the file asked for, whatever its label says: no login is missing.
    let is_file = |r: &HttpResponse| torrent && r.is_success() && r.body.first() == Some(&b'd');
    if built.login_needed(&response) && !is_file(&response) {
        let login = built.login(session).await?;
        if let Some(c) = login.cookies {
            session.cookies = c;
        }
        let mut again = built.download_request(session, &url).await?;
        again.rate_limit = again.rate_limit.max(built.rate_limit());
        again.timeout = again.timeout.or(Some(session.timeout));
        response = built.send_download(session, &again).await?;
    }
    if let Some(cookies) = built.renewed_session(&response) {
        session.cookies = Some(cookies);
    }
    if (300..400).contains(&response.status)
        && let Some(location) = response.header("location").filter(|l| l.starts_with("magnet:"))
    {
        return Ok(Download::Magnet(location.to_string()));
    }
    match response.status {
        404 | 410 => return Err(IndexerError::ReleaseUnavailable),
        429 => {
            let retry =
                response.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(3600);
            return Err(IndexerError::TooManyRequests { retry_after: Duration::from_secs(retry) });
        }
        s if !(200..300).contains(&s) => {
            return Err(IndexerError::Download(format!("the indexer answered with status {s}")));
        }
        _ => {}
    }
    if response.is_cloudflare_challenge() {
        return Err(IndexerError::Cloudflare);
    }
    let data = response.body.to_vec();
    if data.is_empty() {
        return Err(IndexerError::Download("the file is empty".into()));
    }
    // What the file is shows in its content: sites that set no type of their own label it as
    // a web page.
    let labelled_page = response.content_type().is_some_and(|c| c.contains("text/html"));
    let is_wanted = match built.info().protocol {
        Protocol::Torrent => data.first() == Some(&b'd'),
        Protocol::Usenet => !labelled_page || newznab::validate_nzb(&data).is_ok(),
    };
    if !is_wanted {
        return Err(IndexerError::Download(if labelled_page || data.first() == Some(&b'<') {
            "the indexer answered with a web page instead of a file; check its settings".into()
        } else {
            "the file is not a torrent".into()
        }));
    }
    built.validate_download(&data)?;
    let content_type = if built.info().protocol == Protocol::Usenet {
        "application/x-nzb"
    } else {
        "application/x-bittorrent"
    };
    let file_name = response
        .header("content-disposition")
        .and_then(|d| d.split("filename=").nth(1))
        .map(|n| n.trim_matches(['"', ' ', ';']).to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            if built.info().protocol == Protocol::Usenet {
                "release.nzb".into()
            } else {
                "release.torrent".into()
            }
        });
    Ok(Download::File { data, content_type: content_type.into(), file_name })
}

/// Sums the history into statistics.
pub fn aggregate(rows: &[indexer_history::Model], names: &HashMap<i64, String>) -> Stats {
    let mut by_indexer: BTreeMap<i64, IndexerStats> = BTreeMap::new();
    let mut times: HashMap<i64, (i64, i64, i64, i64)> = HashMap::new();
    let mut by_source: BTreeMap<String, SourceStats> = BTreeMap::new();
    for r in rows {
        let s = by_indexer.entry(r.indexer_id).or_insert_with(|| IndexerStats {
            indexer_id: r.indexer_id,
            indexer_name: names.get(&r.indexer_id).cloned().unwrap_or_default(),
            average_response_time: 0,
            average_grab_response_time: 0,
            number_of_queries: 0,
            number_of_grabs: 0,
            number_of_rss_queries: 0,
            number_of_auth_queries: 0,
            number_of_failed_queries: 0,
            number_of_failed_grabs: 0,
            number_of_failed_rss_queries: 0,
            number_of_failed_auth_queries: 0,
        });
        let t = times.entry(r.indexer_id).or_default();
        let src = by_source.entry(r.source.clone()).or_insert_with(|| SourceStats {
            source: r.source.clone(),
            number_of_queries: 0,
            number_of_grabs: 0,
        });
        match r.event_type.as_str() {
            "query" => {
                s.number_of_queries += 1;
                src.number_of_queries += 1;
                if !r.successful {
                    s.number_of_failed_queries += 1;
                }
                if let Some(ms) = r.elapsed_ms {
                    t.0 += ms;
                    t.1 += 1;
                }
            }
            "rss" => {
                s.number_of_rss_queries += 1;
                src.number_of_queries += 1;
                if !r.successful {
                    s.number_of_failed_rss_queries += 1;
                }
                if let Some(ms) = r.elapsed_ms {
                    t.0 += ms;
                    t.1 += 1;
                }
            }
            "auth" => {
                s.number_of_auth_queries += 1;
                if !r.successful {
                    s.number_of_failed_auth_queries += 1;
                }
            }
            "grab" => {
                s.number_of_grabs += 1;
                src.number_of_grabs += 1;
                if !r.successful {
                    s.number_of_failed_grabs += 1;
                }
                if let Some(ms) = r.elapsed_ms {
                    t.2 += ms;
                    t.3 += 1;
                }
            }
            _ => {}
        }
    }
    for (id, s) in by_indexer.iter_mut() {
        if let Some(t) = times.get(id) {
            s.average_response_time = if t.1 > 0 { t.0 / t.1 } else { 0 };
            s.average_grab_response_time = if t.3 > 0 { t.2 / t.3 } else { 0 };
        }
    }
    let mut indexers: Vec<IndexerStats> = by_indexer.into_values().collect();
    indexers.sort_by_key(|a| text::order_key(&a.indexer_name));
    Stats { indexers, sources: by_source.into_values().collect() }
}

/// Caps from a Newznab indexer, kept with its record.
impl Newznab {
    pub fn caps_document(&self) -> Option<(String, DateTime<Utc>)> {
        self.caps_xml()
    }
}
