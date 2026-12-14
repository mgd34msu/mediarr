//! BeyondHD: a JSON search API reached with the account's API key and RSS key, as Prowlarr's
//! `BeyondHD`.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Map, Value as Json, json};

use super::common::{self, cat};
use crate::categories::CategoryMap;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{self, Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Capabilities, IndexerFlag, Privacy, Protocol, Release, SearchParam};
use crate::native::NativeDefinition;
use crate::native::NativeSettings;
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::{FieldOption, SchemaField};

const PAGE_SIZE: usize = 100;

/// The release types searches can be narrowed to, by their option value.
const SEARCH_TYPES: [&str; 18] = [
    "UHD 100",
    "UHD 66",
    "UHD 50",
    "UHD Remux",
    "BD 50",
    "BD 25",
    "BD Remux",
    "2160p",
    "1080p",
    "1080i",
    "720p",
    "576p",
    "540p",
    "DVD 9",
    "DVD 5",
    "DVD Remux",
    "480p",
    "Other",
];

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "BeyondHD", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    use SearchParam as P;
    let mut categories = CategoryMap::new();
    categories.add("1", cat(2000), Some("Movies"));
    categories.add("2", cat(5000), Some("TV"));
    let capabilities = Capabilities {
        search: vec![P::Q],
        tv_search: vec![P::Q, P::Season, P::Ep, P::ImdbId],
        movie_search: vec![P::Q, P::ImdbId, P::TmdbId],
        categories: categories.tree(false),
        ..Capabilities::default()
    };
    IndexerInfo {
        name: "BeyondHD".into(),
        description: "BeyondHD (BHD) is a Private Torrent Tracker for HD MOVIES / TV".into(),
        language: "en-US".into(),
        protocol: Protocol::Torrent,
        privacy: Privacy::Private,
        links: vec!["https://beyond-hd.me/".into()],
        legacy_links: Vec::new(),
        capabilities,
        categories,
        supports_rss: true,
        supports_search: true,
        supports_pagination: true,
        supports_redirect: false,
    }
}

fn fields() -> Vec<SchemaField> {
    let options = SEARCH_TYPES
        .iter()
        .enumerate()
        .map(|(i, name)| FieldOption { value: i.to_string(), name: (*name).to_string() })
        .collect();
    vec![
        SchemaField::new("apiKey", "API Key", "textbox", json!("")).help("API Key from the Site (Found in My Security => API Key)").secret(),
        SchemaField::new("rssKey", "RSS Key", "textbox", json!("")).help("RSS Key from the Site (Found in My Security => RSS Key)").secret(),
        SchemaField::new("freeleechOnly", "Freeleech Only", "checkbox", json!(false)).help("Search freeleech releases only"),
        SchemaField::new("limitedOnly", "Limited Only", "checkbox", json!(false)).help("Search freeleech only (Limited UL)"),
        SchemaField::new("refundOnly", "Refund Only", "checkbox", json!(false)).help("Search refund only"),
        SchemaField::new("rewindOnly", "Rewind Only", "checkbox", json!(false)).help("Search rewind only"),
        SchemaField::new("searchTypes", "Search Types", "multiselect", json!([]))
            .help("Select the types of releases that you are interested in. If none selected, all options are used.")
            .options(options)
            .advanced(),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, label) in [("apiKey", "API Key"), ("rssKey", "RSS Key")] {
        match settings.opt_text(name) {
            None => out.push((name.to_string(), format!("{label} is required"))),
            Some(key) if key.chars().count() != 32 => {
                out.push((name.to_string(), format!("{label} must be 32 characters long")))
            }
            Some(_) => {}
        }
    }
    out
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    let search_types = settings
        .list("searchTypes")
        .iter()
        .filter_map(|v| v.parse::<usize>().ok())
        .filter_map(|i| SEARCH_TYPES.get(i).copied())
        .fold(Vec::new(), |mut acc: Vec<&'static str>, t| {
            if !acc.contains(&t) {
                acc.push(t);
            }
            acc
        });
    Ok(Arc::new(BeyondHD {
        info: info(),
        api_key: settings.text("apiKey"),
        rss_key: settings.text("rssKey"),
        freeleech_only: settings.bool("freeleechOnly"),
        limited_only: settings.bool("limitedOnly"),
        refund_only: settings.bool("refundOnly"),
        rewind_only: settings.bool("rewindOnly"),
        search_types,
        base_url: settings.base_url,
    }))
}

/// BeyondHD.
#[derive(Debug)]
pub struct BeyondHD {
    info: IndexerInfo,
    base_url: String,
    api_key: String,
    rss_key: String,
    freeleech_only: bool,
    limited_only: bool,
    refund_only: bool,
    rewind_only: bool,
    search_types: Vec<&'static str>,
}

impl BeyondHD {
    fn request(
        &self,
        query: &SearchQuery,
        term: &str,
        imdb_id: Option<String>,
        tmdb_id: i64,
    ) -> IndexerRequest {
        let mut body = Map::new();
        body.insert("action".into(), json!("search"));
        body.insert("rsskey".into(), json!(self.rss_key));
        if self.freeleech_only {
            body.insert("freeleech".into(), json!(1));
        }
        if self.limited_only {
            body.insert("limited".into(), json!(1));
        }
        if self.refund_only {
            body.insert("refund".into(), json!(1));
        }
        if self.rewind_only {
            body.insert("rewind".into(), json!(1));
        }
        if let Some(imdb) = imdb_id.filter(|i| !i.trim().is_empty()) {
            body.insert("imdb_id".into(), json!(imdb));
        } else if tmdb_id > 0 {
            body.insert("tmdb_id".into(), json!(format!("movie/{tmdb_id}")));
        }
        if !term.trim().is_empty() {
            body.insert("search".into(), json!(term.trim()));
        }
        let cats: Vec<i64> = self
            .info
            .categories
            .to_tracker(&query.categories, false)
            .iter()
            .filter_map(|c| c.parse().ok())
            .collect();
        if !cats.is_empty() {
            body.insert("categories".into(), json!(cats));
        }
        if !self.search_types.is_empty() {
            body.insert("types".into(), json!(self.search_types));
        }
        if let Some(page) = common::page_of(query) {
            body.insert("page".into(), json!(page));
        }
        let url = format!("{}api/torrents/{}", self.base_url, self.api_key);
        let http = HttpRequest::post(url)
            .header("Accept", "application/json")
            .body("application/json", Json::Object(body).to_string().into_bytes());
        IndexerRequest::new(http)
    }

    fn release(&self, row: &Json, now: DateTime<Utc>) -> Result<Option<Release>, IndexerError> {
        let freeleech = common::flag(row, "freeleech");
        let limited = common::flag(row, "limited");
        if (self.freeleech_only && !freeleech) || (self.limited_only && !limited) {
            return Ok(None);
        }
        let details = common::text(row, "url");
        let created = common::text(row, "created_at").unwrap_or_default();
        let publish_date = common::parse_date(&created, now)
            .ok_or_else(|| IndexerError::Parse(format!("the release date {created:?} could not be read")))?;
        let seeders = common::int32(row, "seeders").unwrap_or(0);
        let download_factor = if freeleech || limited {
            0.0
        } else if common::flag(row, "promo75") {
            0.25
        } else if common::flag(row, "promo50") {
            0.5
        } else if common::flag(row, "promo25") {
            0.75
        } else {
            1.0
        };
        let list = |name: &str| -> Vec<String> {
            common::text(row, name)
                .map(|s| s.split(',').map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect())
                .unwrap_or_default()
        };
        let mut release = Release {
            title: common::text(row, "name"),
            download_url: common::text(row, "download_url"),
            info_hash: common::text(row, "info_hash"),
            info_url: details.clone(),
            guid: details,
            categories: self
                .info
                .categories
                .from_tracker_desc(&common::text(row, "category").unwrap_or_default()),
            publish_date: Some(publish_date),
            size: Some(common::int(row, "size").unwrap_or(0)),
            grabs: Some(common::int32(row, "times_completed").unwrap_or(0)),
            seeders: Some(seeders),
            imdb_id: parse_util::imdb_id(common::text(row, "imdb_id").as_deref()).map_or(0, i64::from),
            peers: Some(common::int32(row, "leechers").unwrap_or(0) + seeders),
            download_volume_factor: Some(download_factor),
            upload_volume_factor: Some(1.0),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(172_800),
            languages: list("audios"),
            subs: list("subtitles"),
            ..Release::default()
        };
        if common::flag(row, "internal") {
            release.add_flag(IndexerFlag::Internal);
        }
        if common::flag(row, "exclusive") {
            release.add_flag(IndexerFlag::Exclusive);
        }
        // The site can return odd values for TMDb ids; only `kind/number` is read.
        if let Some(tmdb) = common::text(row, "tmdb_id").filter(|t| !t.trim().is_empty()) {
            release.tmdb_id = tmdb.split('/').nth(1).and_then(parse_util::coerce_int).map_or(0, i64::from);
        }
        Ok(Some(release))
    }
}

/// The search term of a TV search: a daily episode is searched for by its air date.
fn tv_term(query: &SearchQuery) -> String {
    let sanitized = query.sanitized_term();
    if let (Some(season), Some(episode)) =
        (query.season.filter(|s| *s > 0), query.episode.as_deref().filter(|e| !e.trim().is_empty()))
        && let Ok(date) = NaiveDate::parse_from_str(&format!("{season} {episode}"), "%Y %m/%d")
        && episode.len() == 5
        && (1000..=9999).contains(&season)
    {
        return format!("{sanitized} {}", date.format("%Y-%m-%d"));
    }
    format!("{sanitized} {}", query.episode_search_string()).trim().to_string()
}

#[async_trait]
impl Indexer for BeyondHD {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn page_size(&self) -> usize {
        PAGE_SIZE
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        if !common::kind_supported(&self.info.capabilities, query.kind) {
            return Ok(Vec::new());
        }
        let request = match query.kind {
            SearchType::Movie => {
                self.request(query, &query.sanitized_term(), query.full_imdb_id(), query.tmdb_id.unwrap_or(0))
            }
            SearchType::Tv => self.request(query, &tv_term(query), query.full_imdb_id(), 0),
            SearchType::Search | SearchType::Music | SearchType::Book => {
                self.request(query, &query.sanitized_term(), None, 0)
            }
        };
        Ok(vec![vec![vec![request]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status != 200 {
            return Err(common::unexpected_status(response));
        }
        let content_type = response.content_type().unwrap_or("");
        let text = response.text(encoding_rs::UTF_8);
        if content_type.contains("text/html") {
            let why = if text.to_lowercase().contains("site maintenance") {
                "Site is under maintenance."
            } else {
                "Site is likely blocked or unavailable."
            };
            return Err(IndexerError::Parse(format!("Indexer responded with HTML content. {why}")));
        }
        common::require_json(response)?;
        if text.to_lowercase().contains("invalid api key") {
            return Err(IndexerError::Auth("API Key invalid or not authorized".into()));
        }
        let body: Json = serde_json::from_str(&text)
            .map_err(|e| IndexerError::Parse(format!("the answer is not valid JSON: {e}")))?;
        if common::int(&body, "status_code").unwrap_or(0) == 0 {
            let message = common::text(&body, "status_message").unwrap_or_default();
            return Err(IndexerError::Parse(format!("Indexer Error: {message}")));
        }
        let rows = common::field(&body, "results").and_then(Json::as_array).cloned().unwrap_or_default();
        let mut releases = Vec::new();
        for row in &rows {
            if let Some(release) = self.release(row, now)? {
                releases.push(release);
            }
        }
        common::newest_first(&mut releases);
        Ok(releases)
    }

    fn cleanup(&self, releases: Vec<Release>, query: &SearchQuery) -> Vec<Release> {
        indexer::filter_by_query(indexer::cleanup(self.info.protocol, releases), query)
    }
}
