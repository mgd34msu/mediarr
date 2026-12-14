//! FileList.io: a Romanian general tracker searched through its JSON API (`api.php`), with the
//! username and passkey sent as HTTP basic credentials.

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine;
use chrono::{DateTime, Utc};
use serde_json::Value;

use super::common::{
    ACCEPT_JSON, Modes, Params, category_map, checkbox, daily_episode, expect_json, flag, has_imdb, has_term,
    int, int32, password, text, textbox, torrent_info, validate_torrent,
};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, cleanup, filter_by_query,
};
use crate::model::{IndexerFlag, Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "FileList", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let categories = category_map(&[
        ("24", 5070, Some("Anime")),
        ("11", 3000, Some("Music")),
        ("29", 7000, Some("Books")),
        ("30", 8000, Some("Courses")),
        ("15", 5000, Some("Cartoons")),
        ("18", 8000, Some("Various")),
        ("16", 7000, Some("Docs")),
        ("25", 2060, Some("Movies 3D")),
        ("6", 2045, Some("Movies 4K")),
        ("26", 2050, Some("Movies 4K Blu-Ray")),
        ("20", 2050, Some("Movies Blu-Ray")),
        ("2", 2070, Some("Movies DVD")),
        ("3", 2010, Some("Movies DVD-RO")),
        ("4", 2040, Some("Movies HD")),
        ("19", 2010, Some("Movies HD-RO")),
        ("1", 2030, Some("Movies SD")),
        ("5", 3040, Some("FLAC")),
        ("10", 1000, Some("Games Console")),
        ("9", 4050, Some("Games PC")),
        ("31", 5020, Some("K-Drama")),
        ("17", 4000, Some("Linux")),
        ("22", 4040, Some("Mobile")),
        ("8", 4000, Some("Apps")),
        ("28", 2010, Some("RO Dubbed")),
        ("28", 5020, Some("RO Dubbed")),
        ("27", 5045, Some("TV-Series 4K")),
        ("21", 5040, Some("TV-Series HD")),
        ("23", 5030, Some("TV-Series SD")),
        ("13", 5060, Some("Sport")),
        ("12", 3020, Some("Videoclips")),
        ("7", 6000, Some("XXX")),
    ]);
    let mut info = torrent_info(
        "FileList.io",
        "FileList (FL) is a ROMANIAN Private Torrent Tracker for 0DAY / GENERAL",
        Privacy::Private,
        &["https://filelist.io/", "https://thefl.org/"],
        &[
            "https://filelist.io",
            "https://filelist.ro/",
            "http://filelist.ro/",
            "http://flro.org/",
            "https://flro.org/",
        ],
        Modes {
            tv: &[P::Q, P::ImdbId, P::Season, P::Ep],
            movie: &[P::Q, P::ImdbId],
            music: &[P::Q],
            book: &[P::Q],
        },
        categories,
    );
    info.supports_redirect = true;
    info
}

fn fields() -> Vec<SchemaField> {
    vec![
        textbox("username", "Username", "Site Username"),
        password(
            "passkey",
            "Passkey",
            "Site Passkey (This is the alphanumeric string in the tracker url shown in your download client)",
        ),
        checkbox("freeleechOnly", "Freeleech Only", false, "Search freeleech releases only"),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("username", "Username"), ("passkey", "Passkey")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(FileList {
        info: info(),
        username: settings.text("username"),
        passkey: settings.text("passkey"),
        freeleech_only: settings.bool("freeleechOnly"),
        base_url: settings.base_url,
    }))
}

/// The FileList.io indexer.
pub struct FileList {
    info: IndexerInfo,
    base_url: String,
    username: String,
    passkey: String,
    freeleech_only: bool,
}

impl std::fmt::Debug for FileList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileList")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

impl FileList {
    fn request(&self, query: &SearchQuery, mut params: Params) -> RequestTiers {
        if !params.has("action") {
            params.set("action", "latest-torrents");
        }
        if !query.categories.is_empty() {
            params.set("category", self.info.categories.to_tracker(&query.categories, false).join(","));
        }
        if self.freeleech_only {
            params.set("freeleech", "1");
        }
        let url = format!("{}/api.php?{}", self.base_url.trim_end_matches('/'), params.query());
        let credentials = base64::engine::general_purpose::STANDARD.encode(format!(
            "{}:{}",
            self.username.trim(),
            self.passkey.trim()
        ));
        let req = HttpRequest::get(url)
            .header("Accept", ACCEPT_JSON)
            .header("Authorization", &format!("Basic {credentials}"));
        vec![vec![vec![IndexerRequest::new(req)]]]
    }

    fn name_search(params: &mut Params, query: &SearchQuery) {
        if has_term(query) {
            params.set("action", "search-torrents");
            params.set("type", "name");
            params.set("query", query.sanitized_term().trim());
        }
    }
}

#[async_trait]
impl Indexer for FileList {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let mut params = Params::new();
        match query.kind {
            SearchType::Tv => {
                if has_imdb(query) || has_term(query) {
                    params.set("action", "search-torrents");
                    let mut search = query.sanitized_term().trim().to_string();
                    if let Some(date) = daily_episode(query) {
                        // Daily episodes are not searched for by id.
                        if has_imdb(query) {
                            return Ok(Vec::new());
                        }
                        search = format!("{search} {}", date.format("%Y.%m.%d")).trim().to_string();
                    } else {
                        if let Some(season) = query.season {
                            params.set("season", season.to_string());
                        }
                        if let Some(episode) = query.episode.as_deref().filter(|e| !e.trim().is_empty()) {
                            params.set("episode", episode);
                        }
                    }
                    if has_imdb(query) {
                        params.set("type", "imdb");
                        params.set("query", query.full_imdb_id().unwrap_or_default());
                    } else if has_term(query) {
                        params.set("type", "name");
                        params.set("query", search);
                    }
                }
            }
            SearchType::Movie => {
                if has_imdb(query) {
                    params.set("action", "search-torrents");
                    params.set("type", "imdb");
                    params.set("query", query.full_imdb_id().unwrap_or_default());
                } else {
                    Self::name_search(&mut params, query);
                }
            }
            SearchType::Music | SearchType::Book | SearchType::Search => {
                Self::name_search(&mut params, query)
            }
        }
        Ok(self.request(query, params))
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        super::common::expect_ok(response)?;
        let content = response.text(encoding_rs::UTF_8);
        if content.starts_with("{\"error\"")
            && let Ok(error) = serde_json::from_str::<Value>(&content)
        {
            let message = text(&error, "error").unwrap_or_default();
            return Err(IndexerError::Parse(format!("Unexpected response from indexer request: {message}")));
        }
        expect_json(response)?;
        let rows: Vec<Value> = serde_json::from_str(&content)
            .map_err(|e| IndexerError::Parse(format!("the answer is not a list of torrents: {e}")))?;
        let mut releases = Vec::new();
        for row in &rows {
            let freeleech = flag(row, "freeleech");
            if self.freeleech_only && !freeleech {
                continue;
            }
            let id = int(row, "id").unwrap_or(0);
            let seeders = int32(row, "seeders").unwrap_or(0);
            let leechers = int32(row, "leechers").unwrap_or(0);
            let imdb_id = text(row, "imdb")
                .filter(|i| i.len() > 2)
                .and_then(|i| i.trim_start_matches('t').parse::<i32>().ok())
                .unwrap_or(0);
            let upload_date = text(row, "upload_date").unwrap_or_default();
            let publish_date =
                DateTime::parse_from_str(&format!("{} +0200", upload_date.trim()), "%Y-%m-%d %H:%M:%S %z")
                    .map(|d| d.with_timezone(&Utc))
                    .ok();
            let description = text(row, "small_description");
            let genres = description
                .as_deref()
                .map(|d| d.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect())
                .unwrap_or_default();
            let mut release = Release {
                guid: Some(format!("FileList-{id}")),
                title: text(row, "name"),
                size: Some(int(row, "size").unwrap_or(0)),
                categories: self
                    .info
                    .categories
                    .from_tracker_desc(&text(row, "category").unwrap_or_default()),
                download_url: Some(format!(
                    "{}download.php?id={id}&passkey={}",
                    self.base_url,
                    crate::cardigann::template::url_encode(self.passkey.trim())
                )),
                info_url: Some(format!("{}details.php?id={id}", self.base_url)),
                seeders: Some(seeders),
                peers: Some(leechers + seeders),
                publish_date,
                description,
                genres,
                imdb_id: i64::from(imdb_id),
                files: int32(row, "files"),
                grabs: int32(row, "times_completed"),
                download_volume_factor: Some(if freeleech { 0.0 } else { 1.0 }),
                upload_volume_factor: Some(if flag(row, "doubleup") { 2.0 } else { 1.0 }),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(172_800),
                ..Release::default()
            };
            if flag(row, "internal") {
                release.add_flag(IndexerFlag::Internal);
            }
            releases.push(release);
        }
        Ok(releases)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }

    fn cleanup(&self, releases: Vec<Release>, query: &SearchQuery) -> Vec<Release> {
        filter_by_query(cleanup(self.info.protocol, releases), query)
    }
}
