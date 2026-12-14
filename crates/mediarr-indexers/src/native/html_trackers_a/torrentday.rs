//! TorrentDay: a private TV, movie and general tracker, searched through the JSON its browse
//! page loads, with a browser cookie.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{Value as Json, json};

use super::common::{
    ACCEPT_RSS, Describe, Modes, Q, Q_IMDB, Secret, TV_Q_SEASON_EP_IMDB, absolute, category_map,
    cookie_field, imdb_of, page_request, peers, torrent_info, tv_search_string, url_encode,
};
use crate::categories::CategoryMap;
use crate::dates::from_unix;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::Release;
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util::imdb_id;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const LINKS: &[&str] = &[
    "https://tday.love/",
    "https://torrentday.cool/",
    "https://secure.torrentday.com/",
    "https://classic.torrentday.com/",
    "https://www.torrentday.com/",
    "https://www.torrentday.me/",
    "https://torrentday.it/",
    "https://td.findnemo.net/",
    "https://td.getcrazy.me/",
    "https://td.venom.global/",
    "https://td.workisboring.net/",
    "https://tday.findnemo.net/",
    "https://tday.getcrazy.me/",
    "https://tday.venom.global/",
    "https://tday.workisboring.net/",
];

fn categories() -> CategoryMap {
    category_map(&[
        ("25", 2030, Some("Movies/480p")),
        ("96", 2045, Some("Movie/4K")),
        ("11", 2050, Some("Movies/Bluray")),
        ("5", 2050, Some("Movies/Bluray-Full")),
        ("103", 2030, Some("Movies/Cam")),
        ("3", 2070, Some("Movies/DVD-R")),
        ("21", 2030, Some("Movies/MP4")),
        ("22", 2010, Some("Movies/Non-English")),
        ("13", 2000, Some("Movies/Packs")),
        ("44", 2030, Some("Movies/SD/x264")),
        ("48", 2000, Some("Movies/x265")),
        ("1", 2030, Some("Movies/XviD")),
        ("24", 5030, Some("TV/480p")),
        ("104", 5045, Some("TV/4K")),
        ("32", 5040, Some("TV/Bluray")),
        ("31", 5030, Some("TV/DVD-R")),
        ("33", 5030, Some("TV/DVD-Rip")),
        ("46", 5030, Some("TV/Mobile")),
        ("82", 5020, Some("TV/Non-English")),
        ("14", 5000, Some("TV/Packs")),
        ("26", 5030, Some("TV/SD/x264")),
        ("7", 5040, Some("TV/x264")),
        ("34", 5090, Some("TV/x265")),
        ("2", 5030, Some("TV/XviD")),
        ("10", 1010, Some("Nintendo")),
        ("4", 4050, Some("PC/Games")),
        ("18", 1080, Some("PS")),
        ("8", 1020, Some("PSP")),
        ("9", 1040, Some("Xbox")),
        ("17", 3010, Some("Music/Audio")),
        ("27", 3000, Some("Music/Flac")),
        ("23", 3060, Some("Music/Non-English")),
        ("41", 3000, Some("Music/Packs")),
        ("16", 3020, Some("Music/Video")),
        ("29", 5070, Some("Anime")),
        ("42", 3030, Some("Audio Books")),
        ("20", 7000, Some("Books")),
        ("102", 7060, Some("Books/Non-English")),
        ("30", 5080, Some("Documentary")),
        ("95", 5080, Some("Educational")),
        ("47", 8000, Some("Fonts")),
        ("43", 4030, Some("Mac")),
        ("45", 3050, Some("Podcast")),
        ("28", 4000, Some("Softwa/Packs")),
        ("12", 4000, Some("Software")),
        ("19", 6000, Some("\u{58}XX/0Day")),
        ("6", 6000, Some("\u{58}XX/Movies")),
        ("15", 6050, Some("\u{58}XX/Packs")),
    ])
}

fn info() -> IndexerInfo {
    torrent_info(Describe {
        name: "TorrentDay",
        description: "TorrentDay (TD) is a Private site for TV / MOVIES / GENERAL",
        language: "en-US",
        links: LINKS,
        modes: Modes { tv: TV_Q_SEASON_EP_IMDB, movie: Q_IMDB, music: Q, book: Q },
        categories: categories(),
        pagination: false,
    })
}

fn fields() -> Vec<SchemaField> {
    vec![
        cookie_field(),
        SchemaField::new("freeLeechOnly", "FreeLeech Only", "checkbox", json!(false))
            .help("Search Freeleech torrents only"),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("cookie", "Cookie")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(TorrentDay {
        info: info(),
        cookie: Secret(settings.text("cookie")),
        free_leech_only: settings.bool("freeLeechOnly"),
        base_url: settings.base_url,
    }))
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "TorrentDay", info, fields, validate, build }
}

#[derive(Debug)]
struct TorrentDay {
    info: IndexerInfo,
    base_url: String,
    cookie: Secret,
    free_leech_only: bool,
}

/// A number the answer gives as a number or as text.
fn number(value: &Json) -> Option<i64> {
    match value {
        Json::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Json::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn float(value: &Json) -> Option<f64> {
    match value {
        Json::Number(n) => n.as_f64(),
        Json::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn int(value: &Json) -> Option<i32> {
    number(value).and_then(|n| i32::try_from(n).ok())
}

impl TorrentDay {
    fn search_request(&self, term: &str, categories: &[u32], imdb: Option<&str>) -> IndexerRequest {
        let mut cats = self.info.categories.to_tracker(categories, false);
        if cats.is_empty() {
            cats = self.info.categories.tracker_categories();
        }
        let mut url = format!("{}t.json?{}", self.base_url, cats.join(";"));
        if self.free_leech_only {
            url.push_str(";free");
        }
        url.push_str(";q=");
        if let Some(imdb) = imdb.filter(|i| !i.trim().is_empty()) {
            url.push_str(imdb);
            url.push_str(&url_encode(" "));
        }
        url.push_str(&url_encode(term));
        IndexerRequest::new(page_request(&url, ACCEPT_RSS))
    }
}

#[async_trait]
impl Indexer for TorrentDay {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let request = match query.kind {
            SearchType::Movie => {
                self.search_request(query.term(), &query.categories, imdb_of(query).as_deref())
            }
            SearchType::Tv => {
                self.search_request(&tv_search_string(query), &query.categories, imdb_of(query).as_deref())
            }
            SearchType::Search | SearchType::Music | SearchType::Book => {
                self.search_request(query.term(), &query.categories, None)
            }
        };
        Ok(vec![vec![vec![request]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.redirected() {
            let to = response.url.as_str();
            tracing::warn!(url = %to, "redirected from indexer request");
            if to.to_lowercase().contains("/login.php") {
                return Err(IndexerError::Auth(
                    "We are being redirected to the login page. Most likely your session expired or was killed. Recheck your cookie and try testing the indexer."
                        .into(),
                ));
            }
            return Err(IndexerError::Parse(format!("Redirected to {to} from indexer request")));
        }
        let rows: Json = serde_json::from_slice(&response.body).map_err(IndexerError::parse)?;
        let rows = rows
            .as_array()
            .ok_or_else(|| IndexerError::Parse("the answer is not a list of torrents".into()))?;
        let mut releases = Vec::with_capacity(rows.len());
        for row in rows {
            let id = number(&row["t"]).ok_or_else(|| IndexerError::Parse("a torrent has no id".into()))?;
            let details = absolute(&format!("{}details.php?id={id}", self.base_url));
            let link = absolute(&format!("{}download.php/{id}/{id}.torrent", self.base_url));
            let category = match &row["c"] {
                Json::String(s) => s.clone(),
                Json::Null => String::new(),
                other => other.to_string(),
            };
            let seeders = int(&row["seeders"]);
            releases.push(Release {
                title: row["name"].as_str().map(str::to_string),
                guid: Some(details.clone()),
                download_url: Some(link),
                info_url: Some(details),
                publish_date: number(&row["ctime"]).and_then(from_unix),
                categories: self.info.categories.from_tracker(&category),
                size: number(&row["size"]),
                files: int(&row["files"]),
                grabs: int(&row["completed"]),
                seeders,
                peers: peers(seeders, int(&row["leechers"])),
                imdb_id: imdb_id(row["imdb-id"].as_str()).map_or(0, i64::from),
                download_volume_factor: Some(float(&row["download-multiplier"]).unwrap_or(1.0)),
                upload_volume_factor: Some(1.0),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(259_200),
                ..Release::default()
            });
        }
        Ok(releases)
    }

    fn cookies(&self) -> Option<String> {
        Some(self.cookie.0.clone()).filter(|c| !c.trim().is_empty())
    }
}
