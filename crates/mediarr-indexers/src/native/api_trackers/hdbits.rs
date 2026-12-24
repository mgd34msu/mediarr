//! HDBits: an HD tracker searched through its JSON API (`/api/torrents`).

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

use super::common::{
    ACCEPT_JSON, Modes, category_map, checkbox, daily_episode, field, int, int_list, int32, json_body,
    json_datetime, options, secret_textbox, text, textbox, torrent_info, tv_search_string, validate_torrent,
};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{IndexerFlag, Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "HDBits", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let categories = category_map(&[
        ("1", 2000, Some("Movie")),
        ("2", 5000, Some("TV")),
        ("3", 5080, Some("Documentary")),
        ("4", 3000, Some("Music")),
        ("5", 5060, Some("Sport")),
        ("6", 3000, Some("Audio Track")),
        ("7", 6000, Some("XXX")),
        ("8", 8000, Some("Misc/Demo")),
    ]);
    let mut info = torrent_info(
        "HDBits",
        "Best HD Tracker",
        Privacy::Private,
        &["https://hdbits.org/"],
        &["https://hdbits.org"],
        Modes { tv: &[P::Q, P::Season, P::Ep, P::TvdbId], movie: &[P::Q, P::ImdbId], ..Modes::default() },
        categories,
    );
    info.supports_redirect = true;
    info.supports_pagination = true;
    info
}

const CODECS: &[(i64, &str)] = &[(1, "H.264"), (2, "MPEG-2"), (3, "VC-1"), (4, "XviD"), (5, "HEVC")];
const MEDIUMS: &[(i64, &str)] =
    &[(1, "Blu-ray/HD DVD"), (3, "Encode"), (4, "Capture"), (5, "Remux"), (6, "WEB-DL")];
const ORIGINS: &[(i64, &str)] = &[(0, "Undefined"), (1, "Internal")];

/// Mediums whose releases count half: full discs, remuxes and captures.
const HALF_LEECH_MEDIUMS: &[i64] = &[1, 5, 4];

fn fields() -> Vec<SchemaField> {
    vec![
        textbox("username", "Username", "Site Username"),
        secret_textbox("apiKey", "Passkey", "Site API Key"),
        SchemaField::new("codecs", "Codecs", "multiselect", json!([]))
            .options(options(CODECS))
            .help("If unspecified, all options are used.")
            .advanced(),
        SchemaField::new("mediums", "Mediums", "multiselect", json!([]))
            .options(options(MEDIUMS))
            .help("If unspecified, all options are used.")
            .advanced(),
        SchemaField::new("origins", "Origins", "multiselect", json!([]))
            .options(options(ORIGINS))
            .help("If unspecified, all options are used.")
            .advanced(),
        checkbox("freeleechOnly", "Freeleech Only", false, "Show freeleech releases only").advanced(),
        checkbox(
            "useFilenames",
            "Use Filenames",
            true,
            "Check this option if you want to use torrent filenames as release titles",
        ),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("username", "Username"), ("apiKey", "Passkey")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(HDBits {
        info: info(),
        username: settings.text("username"),
        api_key: settings.text("apiKey"),
        codecs: int_list(&settings.list("codecs")),
        mediums: int_list(&settings.list("mediums")),
        origins: int_list(&settings.list("origins")),
        freeleech_only: settings.bool("freeleechOnly"),
        use_filenames: settings.bool_or("useFilenames", true),
        base_url: settings.base_url,
    }))
}

/// The HDBits indexer.
pub struct HDBits {
    info: IndexerInfo,
    base_url: String,
    username: String,
    api_key: String,
    codecs: Vec<i64>,
    mediums: Vec<i64>,
    origins: Vec<i64>,
    freeleech_only: bool,
    use_filenames: bool,
}

impl std::fmt::Debug for HDBits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HDBits")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default, Serialize)]
struct ImdbInfo {
    id: u32,
}

#[derive(Debug, Default, Serialize)]
struct TvdbInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    season: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    episode: Option<String>,
}

/// The body of a search, as the API takes it.
#[derive(Debug, Default, Serialize)]
struct TorrentQuery {
    username: String,
    passkey: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<Vec<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codec: Option<Vec<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    medium: Option<Vec<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<Vec<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    imdb: Option<ImdbInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tvdb: Option<TvdbInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<u32>,
}

fn status_name(code: i64) -> String {
    match code {
        0 => "Success".into(),
        1 => "Failure".into(),
        2 => "SslRequired".into(),
        3 => "JsonMalformed".into(),
        4 => "AuthDataMissing".into(),
        5 => "AuthFailed".into(),
        6 => "MissingRequiredParameters".into(),
        7 => "InvalidParameter".into(),
        8 => "ImdbImportFail".into(),
        9 => "ImdbTvNotAllowed".into(),
        other => other.to_string(),
    }
}

impl HDBits {
    fn request(&self, mut query: TorrentQuery, search: &SearchQuery) -> RequestTiers {
        query.username = self.username.clone();
        query.passkey = self.api_key.clone();
        if !self.codecs.is_empty() {
            query.codec = Some(self.codecs.clone());
        }
        if !self.mediums.is_empty() {
            query.medium = Some(self.mediums.clone());
        }
        if !self.origins.is_empty() {
            query.origin = Some(self.origins.clone());
        }
        if !search.categories.is_empty() {
            query.category = Some(
                self.info
                    .categories
                    .to_tracker(&search.categories, false)
                    .iter()
                    .filter_map(|c| c.parse().ok())
                    .collect(),
            );
        }
        query.limit = Some(100);
        if let (Some(limit), Some(offset)) =
            (search.limit.filter(|l| *l > 0), search.offset.filter(|o| *o > 0))
        {
            query.page = Some(offset / limit);
        }
        let body = serde_json::to_vec(&query).unwrap_or_default();
        let req = HttpRequest::post(format!("{}api/torrents", self.base_url))
            .header("Accept", ACCEPT_JSON)
            .body(ACCEPT_JSON, body);
        vec![vec![vec![IndexerRequest::new(req)]]]
    }

    fn title(&self, item: &Value) -> String {
        let category = int(item, "type_category").unwrap_or(0);
        let medium = int(item, "type_medium").unwrap_or(0);
        // Adult content and full discs keep their release name.
        match text(item, "filename")
            .filter(|f| category != 7 && medium != 1 && self.use_filenames && !f.trim().is_empty())
        {
            Some(filename) => {
                static TORRENT: LazyLock<Regex> =
                    LazyLock::new(|| Regex::new(r"(?i)\.torrent").unwrap_or_else(|e| panic!("{e}")));
                TORRENT.replace_all(&filename, "").into_owned()
            }
            None => text(item, "name").unwrap_or_default(),
        }
    }

    fn download_volume_factor(item: &Value) -> f64 {
        let category = int(item, "type_category").unwrap_or(0);
        if text(item, "freeleech").as_deref() == Some("yes") || category == 7 {
            return 0.0;
        }
        // Full discs, remuxes, captures, internal encodes and all TV and documentaries count half.
        let medium = int(item, "type_medium").unwrap_or(0);
        if HALF_LEECH_MEDIUMS.contains(&medium)
            || int(item, "type_origin") == Some(1)
            || matches!(category, 2 | 3)
        {
            return 0.5;
        }
        1.0
    }
}

#[async_trait]
impl Indexer for HDBits {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn page_size(&self) -> usize {
        100
    }

    fn requests(&self, search: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        static NON_WORD: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"[\W]+").unwrap_or_else(|e| panic!("{e}")));
        let has_term = super::common::has_term(search);
        let imdb = crate::parse_util::imdb_id(search.imdb_id.as_deref()).unwrap_or(0);
        let mut query = TorrentQuery::default();
        match search.kind {
            SearchType::Movie => {
                if imdb == 0 && has_term {
                    query.search =
                        Some(NON_WORD.replace_all(&search.sanitized_term(), " ").trim().to_string());
                }
                if imdb != 0 {
                    query.imdb = Some(ImdbInfo { id: imdb });
                }
            }
            SearchType::Tv => {
                let tvdb = search.tvdb_id.unwrap_or(0);
                if tvdb == 0 && imdb == 0 && has_term {
                    query.search = Some(tv_search_string(search));
                }
                if tvdb != 0 {
                    let mut info = TvdbInfo { id: Some(tvdb), ..TvdbInfo::default() };
                    if let Some(date) = daily_episode(search) {
                        query.search = Some(date.format("%Y-%m-%d").to_string());
                    } else {
                        info.season = search.season;
                        info.episode = search.episode.clone();
                    }
                    query.tvdb = Some(info);
                }
                if imdb != 0 {
                    query.imdb = Some(ImdbInfo { id: imdb });
                }
                if let Some(year) = search.season.filter(|_| tvdb != 0 && search.season_is_year()) {
                    // The episodes of a daily show are named by their date.
                    let days = TorrentQuery {
                        search: Some(format!("{year}-")),
                        imdb: (imdb != 0).then_some(ImdbInfo { id: imdb }),
                        tvdb: Some(TvdbInfo { id: Some(tvdb), ..TvdbInfo::default() }),
                        ..TorrentQuery::default()
                    };
                    let mut tiers = self.request(days, search);
                    tiers.extend(self.request(query, search));
                    return Ok(tiers);
                }
            }
            SearchType::Search => {
                if has_term {
                    query.search = Some(search.sanitized_term());
                }
            }
            SearchType::Music | SearchType::Book => return Ok(Vec::new()),
        }
        Ok(self.request(query, search))
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status == 403 {
            return Err(IndexerError::RequestLimit(
                "HDBits Query Limit Reached. Please try again later.".into(),
            ));
        }
        super::common::expect_ok(response)?;
        let json = json_body(response)?;
        let status =
            int(&json, "status").ok_or_else(|| IndexerError::Parse("the answer has no status".into()))?;
        if status != 0 {
            let message = text(&json, "message").unwrap_or_default();
            let error = format!("HDBits API request returned status code {}: {message}", status_name(status));
            return Err(IndexerError::Parse(error));
        }
        let Some(items) = field(&json, "data").and_then(Value::as_array) else {
            return Err(IndexerError::Parse("Indexer API call response missing result data".into()));
        };
        let mut releases = Vec::new();
        for item in items {
            if self.freeleech_only && text(item, "freeleech").as_deref() != Some("yes") {
                continue;
            }
            let id = text(item, "id").unwrap_or_default();
            let seeders = int32(item, "seeders").unwrap_or(0);
            let leechers = int32(item, "leechers").unwrap_or(0);
            let category = int(item, "type_category").unwrap_or(0);
            let publish_date = text(item, "added")
                .and_then(|a| json_datetime(&a, now))
                .or_else(|| int(item, "utadded").and_then(crate::dates::from_unix));
            let imdb = field(item, "imdb");
            let tvdb = field(item, "tvdb");
            let mut release = Release {
                guid: Some(format!("HDBits-{id}")),
                title: Some(self.title(item)),
                size: Some(int(item, "size").unwrap_or(0)),
                categories: self.info.categories.from_tracker(&category.to_string()),
                info_hash: text(item, "hash"),
                download_url: Some(format!(
                    "{}download.php?id={id}&passkey={}",
                    self.base_url,
                    crate::cardigann::template::url_encode(&self.api_key)
                )),
                info_url: Some(format!("{}details.php?id={id}", self.base_url)),
                seeders: Some(seeders),
                grabs: int32(item, "times_completed"),
                files: int32(item, "numfiles"),
                peers: Some(leechers + seeders),
                publish_date,
                year: imdb.and_then(|i| int32(i, "year")).unwrap_or(0),
                imdb_id: imdb.and_then(|i| int(i, "id")).unwrap_or(0),
                tvdb_id: tvdb.and_then(|t| int(t, "id")).unwrap_or(0),
                download_volume_factor: Some(Self::download_volume_factor(item)),
                // Adult content is neutral leech.
                upload_volume_factor: Some(if category == 7 { 0.0 } else { 1.0 }),
                ..Release::default()
            };
            if int(item, "type_origin") == Some(1) {
                release.add_flag(IndexerFlag::Internal);
            }
            if int(item, "type_exclusive") == Some(1) {
                release.add_flag(IndexerFlag::Exclusive);
            }
            releases.push(release);
        }
        Ok(releases)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }
}
