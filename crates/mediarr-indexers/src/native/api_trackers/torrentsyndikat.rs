//! TorrentSyndikat: a German general tracker searched through its JSON API (`browse.php`).

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::{Value, json};

use super::common::{
    Modes, Params, category_map, checkbox, field, int, int_list, int32, options, secret_textbox, text,
    torrent_info, tv_search_string, validate_torrent,
};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "TorrentSyndikat", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let categories = category_map(&[
        ("2", 4000, Some("Apps / Windows")),
        ("13", 4000, Some("Apps / Linux")),
        ("4", 4030, Some("Apps / MacOS")),
        ("6", 4000, Some("Apps / Misc")),
        ("50", 4050, Some("Spiele / Windows")),
        ("51", 4050, Some("Spiele / MacOS")),
        ("52", 4050, Some("Spiele / Linux")),
        ("8", 1090, Some("Spiele / Playstation")),
        ("7", 1090, Some("Spiele / Nintendo")),
        ("32", 1090, Some("Spiele / XBOX")),
        ("42", 2045, Some("Filme / 2160p")),
        ("9", 2040, Some("Filme / 1080p")),
        ("20", 2040, Some("Filme / 720p")),
        ("10", 2030, Some("Filme / SD")),
        ("43", 5045, Some("Serien / 2160p")),
        ("53", 5040, Some("Serien / 1080p")),
        ("54", 5040, Some("Serien / 720p")),
        ("15", 5030, Some("Serien / SD")),
        ("30", 5060, Some("Serien / Sport")),
        ("44", 5045, Some("Serienpacks / 2160p")),
        ("55", 5040, Some("Serienpacks / 1080p")),
        ("56", 5040, Some("Serienpacks / 720p")),
        ("27", 5030, Some("Serienpacks / SD")),
        ("24", 3040, Some("Audio / Musik / FLAC")),
        ("25", 3010, Some("Audio / Musik / MP3")),
        ("35", 3050, Some("Audio / Other")),
        ("18", 3030, Some("Audio / aBooks")),
        ("33", 3020, Some("Audio / Videos")),
        ("17", 7000, Some("Misc / eBooks")),
        ("5", 4040, Some("Misc / Mobile")),
        ("39", 8000, Some("Misc / Bildung")),
        ("36", 5020, Some("Englisch / Serien")),
        ("57", 5020, Some("Englisch / Serienpacks")),
        ("37", 2010, Some("Englisch / Filme")),
        ("47", 7000, Some("Englisch / eBooks")),
        ("48", 8000, Some("Englisch / Bildung")),
        ("49", 5060, Some("Englisch / Sport")),
    ]);
    let mut info = torrent_info(
        "TorrentSyndikat",
        "A German general tracker",
        Privacy::Private,
        &["https://torrent-syndikat.org/"],
        &[],
        Modes { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q, P::ImdbId], music: &[P::Q], book: &[P::Q] },
        categories,
    );
    info.language = "de-DE".into();
    info
}

/// The release types, as the API names them.
const RELEASE_TYPES: &[(i64, &str)] = &[(1, "P2P"), (2, "Scene"), (3, "O-Scene")];

fn fields() -> Vec<SchemaField> {
    vec![
        secret_textbox("apiKey", "ApiKey", "Site API Key"),
        checkbox("productsOnly", "Products Only", false, "Limit search to torrents linked to a product"),
        SchemaField::new("releaseTypes", "Release Types", "multiselect", json!([]))
            .options(options(RELEASE_TYPES)),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("apiKey", "ApiKey")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(TorrentSyndikat {
        info: info(),
        api_key: settings.text("apiKey"),
        products_only: settings.bool("productsOnly"),
        release_types: int_list(&settings.list("releaseTypes")),
        base_url: settings.base_url,
    }))
}

/// The TorrentSyndikat indexer.
pub struct TorrentSyndikat {
    info: IndexerInfo,
    base_url: String,
    api_key: String,
    products_only: bool,
    release_types: Vec<i64>,
}

impl std::fmt::Debug for TorrentSyndikat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TorrentSyndikat").field("base_url", &self.base_url).finish_non_exhaustive()
    }
}

impl TorrentSyndikat {
    fn request(&self, term: &str, query: &SearchQuery, imdb: Option<&str>) -> RequestTiers {
        // A season like `s01` also finds the season's single episodes.
        static SEASON: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)(^|\s)(s\d{2})(\s|$)").unwrap_or_else(|e| panic!("{e}")));
        let mut params = Params::new();
        params.add("apikey", &self.api_key);
        params.add("limit", "50");
        params.add("ponly", if self.products_only { "true" } else { "false" });
        for kind in &self.release_types {
            if let Some((_, name)) = RELEASE_TYPES.iter().find(|(id, _)| id == kind) {
                params.add("release_type", *name);
            }
        }
        if let Some(imdb) = imdb {
            params.add("imdbId", imdb);
        } else if !term.trim().is_empty() {
            params.add("searchstring", SEASON.replace_all(term.trim(), "${1}${2}*${3}"));
        }
        let categories = self.info.categories.to_tracker(&query.categories, false).join(",");
        if !categories.is_empty() {
            params.add("cats", categories);
        }
        let url = format!(
            "{}/api_9djWe8Tb2NE3p6opyqnh/v1/browse.php?{}",
            self.base_url.trim_end_matches('/'),
            params.query()
        );
        vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", "text/html"))]]]
    }
}

/// The text of the strings of a JSON array, joined.
fn joined(value: Option<&Value>) -> Option<String> {
    let items = value?.as_array().filter(|a| !a.is_empty())?;
    Some(
        items
            .iter()
            .map(|i| match i {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", "),
    )
}

#[async_trait]
impl Indexer for TorrentSyndikat {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        // The API takes the digits of the id, without the `tt`.
        let imdb = query.full_imdb_id().map(|id| id.trim_start_matches("tt").to_string());
        let imdb = imdb.as_deref();
        Ok(match query.kind {
            SearchType::Movie => self.request(&query.sanitized_term(), query, imdb),
            SearchType::Tv => self.request(&tv_search_string(query), query, imdb),
            SearchType::Music | SearchType::Book | SearchType::Search => {
                self.request(&query.sanitized_term(), query, None)
            }
        })
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let json: Value = serde_json::from_slice(&response.body)
            .map_err(|e| IndexerError::Parse(format!("the answer is not JSON: {e}")))?;
        let rows = field(&json, "rows")
            .and_then(Value::as_array)
            .ok_or_else(|| IndexerError::Parse("the answer has no rows".into()))?;
        let mut releases = Vec::new();
        for row in rows {
            let id = text(row, "id").unwrap_or_default();
            let details = format!("{}details.php?id={id}", self.base_url);
            let seeders = int32(row, "seeders").unwrap_or(0);
            let mut release = Release {
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(96 * 60 * 60),
                download_volume_factor: Some(1.0),
                upload_volume_factor: Some(1.0),
                guid: Some(details.clone()),
                info_url: Some(details),
                download_url: Some(format!("{}download.php?id={id}&apikey={}", self.base_url, self.api_key)),
                title: text(row, "name"),
                categories: self.info.categories.from_tracker(&int(row, "category").unwrap_or(0).to_string()),
                publish_date: crate::dates::from_unix(int(row, "added").unwrap_or(0)),
                size: Some(int(row, "size").unwrap_or(0)),
                files: Some(int32(row, "numfiles").unwrap_or(0)),
                seeders: Some(seeders),
                peers: Some(seeders + int32(row, "leechers").unwrap_or(0)),
                grabs: Some(int32(row, "snatched").unwrap_or(0)),
                imdb_id: int(row, "imdbId").unwrap_or(0),
                tvdb_id: int(row, "tvdbId").unwrap_or(0),
                tmdb_id: int(row, "tmdbId").unwrap_or(0),
                ..Release::default()
            };
            if let Some(poster) = text(row, "poster").filter(|p| !p.trim().is_empty()) {
                let rest: String = poster.chars().skip(1).collect();
                release.poster_url = Some(format!("{}{rest}", self.base_url));
            }

            let mut description: Vec<String> = Vec::new();
            if let Some(title) = text(row, "title").filter(|t| !t.trim().is_empty()) {
                description.push(format!("Title: {title}"));
            }
            if let Some(origin) = text(row, "title_origin").filter(|t| !t.trim().is_empty()) {
                description.push(format!("Original Title: {origin}"));
            }
            if let Some(year) = int(row, "year").filter(|y| *y > 0) {
                description.push(format!("Year: {year}"));
            }
            if let Some(pid) = int(row, "pid").filter(|p| *p > 0) {
                description.push(format!("Product-Link: {}product.php?pid={pid}", self.base_url));
            }
            if let Some(genres) = joined(field(row, "genres")) {
                description.push(format!("Genres: {genres}"));
            }
            if let Some(tags) = joined(field(row, "tags")) {
                description.push(format!("Tags: {tags}"));
            }
            if let Some(kind) = text(row, "release_type").filter(|t| !t.trim().is_empty()) {
                description.push(format!("Release Type: {kind}"));
            }
            if !description.is_empty() {
                release.description = Some(description.join("\n"));
            }
            releases.push(release);
        }
        Ok(releases)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }
}
