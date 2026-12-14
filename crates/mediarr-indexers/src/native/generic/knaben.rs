//! Knaben: a public torrent meta-search engine, searched through its JSON API.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::Deserialize;

use super::common::{self, category};
use crate::categories::CategoryMap;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Protocol, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

/// Where searches are sent, whichever site address is chosen.
const API_SEARCH_ENDPOINT: &str = "https://api.knaben.org/v1";

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "Knaben", info, fields, validate: no_validation, build }
}

fn category_map() -> CategoryMap {
    let mut map = CategoryMap::new();
    for (id, cat, desc) in [
        ("1000000", 3000, "Audio"),
        ("1001000", 3010, "MP3"),
        ("1002000", 3040, "Lossless"),
        ("1003000", 3030, "Audiobook"),
        ("1004000", 3020, "Audio Video"),
        ("1005000", 3050, "Radio"),
        ("1006000", 3050, "Audio Other"),
        ("2000000", 5000, "TV"),
        ("2001000", 5040, "TV HD"),
        ("2002000", 5030, "TV SD"),
        ("2003000", 5045, "TV UHD"),
        ("2004000", 5080, "Documentary"),
        ("2005000", 5020, "TV Foreign"),
        ("2006000", 5060, "Sport"),
        ("2007000", 5050, "Cartoon"),
        ("2008000", 5050, "TV Other"),
        ("3000000", 2000, "Movies"),
        ("3001000", 2040, "Movies HD"),
        ("3002000", 2030, "Movies SD"),
        ("3003000", 2045, "Movies UHD"),
        ("3004000", 2070, "Movies DVD"),
        ("3005000", 2010, "Movies Foreign"),
        ("3006000", 2010, "Movies Bollywood"),
        ("3007000", 2060, "Movies 3D"),
        ("3008000", 2020, "Movies Other"),
        ("4000000", 4000, "PC"),
        ("4001000", 4050, "Games"),
        ("4002000", 4010, "Software"),
        ("4003000", 4030, "Mac"),
        ("4004000", 4020, "Unix"),
        ("5000000", 6000, "\u{58}XX"),
        ("5001000", 6040, "\u{58}XX Video"),
        ("5002000", 6060, "\u{58}XX ImageSet"),
        ("5003000", 6070, "\u{58}XX Games"),
        ("5004000", 6070, "\u{58}XX Hentai"),
        ("5005000", 6070, "\u{58}XX Other"),
        ("6000000", 5070, "Anime"),
        ("6001000", 5070, "Anime Subbed"),
        ("6002000", 5070, "Anime Dubbed"),
        ("6003000", 5070, "Anime Dual audio"),
        ("6004000", 5070, "Anime Raw"),
        ("6005000", 3020, "Music Video"),
        ("6006000", 7050, "Literature"),
        ("6007000", 3050, "Music"),
        ("6008000", 5070, "Anime non-english translated"),
        ("7000000", 1000, "Console"),
        ("7001000", 1180, "PS4"),
        ("7002000", 1080, "PS3"),
        ("7003000", 1080, "PS2"),
        ("7004000", 1080, "PS1"),
        ("7005000", 1120, "PS Vita"),
        ("7006000", 1020, "PSP"),
        ("7007000", 1050, "Xbox 360"),
        ("7008000", 1040, "Xbox"),
        ("7009000", 1010, "Switch"),
        ("7010000", 1010, "NDS"),
        ("7011000", 1030, "Wii"),
        ("7012000", 1130, "WiiU"),
        ("7013000", 1110, "3DS"),
        ("7014000", 1030, "GameCube"),
        ("7015000", 1090, "Other"),
        ("8000000", 4040, "Mobile"),
        ("8001000", 4070, "Android"),
        ("8002000", 4060, "IOS"),
        ("8003000", 4040, "PC Other"),
        ("9000000", 7000, "Books"),
        ("9001000", 7020, "EBooks"),
        ("9002000", 7030, "Comics"),
        ("9003000", 7010, "Magazines"),
        ("9004000", 7040, "Technical"),
        ("9005000", 7050, "Books Other"),
        ("10000000", 8000, "Other"),
        ("10001000", 8010, "Other Misc"),
    ] {
        map.add(id, category(cat), Some(desc));
    }
    map
}

fn info() -> IndexerInfo {
    let map = category_map();
    IndexerInfo {
        legacy_links: common::strings(&["https://knaben.eu/"]),
        capabilities: common::capabilities(&[P::Q, P::Season, P::Ep], &[P::Q], &[P::Q], &[P::Q], &map),
        categories: map,
        ..common::info(
            "Knaben",
            "Knaben is a Public torrent meta-search engine",
            Protocol::Torrent,
            Privacy::Public,
            &["https://knaben.org/"],
        )
    }
}

fn fields() -> Vec<SchemaField> {
    Vec::new()
}

fn build(_settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Knaben { info: info() }))
}

/// The Knaben indexer.
#[derive(Debug)]
pub struct Knaben {
    info: IndexerInfo,
}

#[derive(Debug, Default, Deserialize)]
struct KnabenResponse {
    #[serde(default)]
    hits: Option<Vec<KnabenRelease>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct KnabenRelease {
    title: Option<String>,
    #[serde(rename = "categoryId")]
    category_ids: Option<Vec<i64>>,
    hash: Option<String>,
    details: Option<String>,
    link: Option<String>,
    #[serde(rename = "magnetUrl")]
    magnet_url: Option<String>,
    bytes: Option<i64>,
    seeders: Option<i32>,
    peers: Option<i32>,
    date: Option<String>,
}

/// A date of the API; one without a zone is in Central European Time.
fn publish_date(date: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    static ZONE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[+-]\d{2}:\d{2}$").unwrap_or_else(|e| panic!("{e}")));
    let date = date.trim();
    if date.is_empty() {
        return None;
    }
    let zoned = if ZONE.is_match(date) { date.to_string() } else { format!("{date}+01:00") };
    DateTime::parse_from_rfc3339(&zoned)
        .or_else(|_| DateTime::parse_from_str(&zoned, "%Y-%m-%d %H:%M:%S%.f%:z"))
        .or_else(|_| DateTime::parse_from_str(&zoned, "%Y-%m-%dT%H:%M:%S%.f%:z"))
        .map(|d| d.with_timezone(&Utc))
        .ok()
        .or_else(|| crate::dates::from_unknown(date, now).ok())
}

fn present(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.trim().is_empty())
}

#[async_trait]
impl Indexer for Knaben {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = match query.kind {
            SearchType::Tv => common::tv_search_string(query),
            SearchType::Search | SearchType::Movie | SearchType::Music | SearchType::Book => {
                query.sanitized_term()
            }
        };
        let mut body = serde_json::json!({
            "order_by": "date",
            "order_direction": "desc",
            "from": 0,
            "size": 100,
            "hide_unsafe": true,
        });
        let term = term.trim();
        if !term.is_empty() {
            body["search_type"] = "100%".into();
            body["search_field"] = "title".into();
            body["query"] = term.into();
        }
        let mut categories: Vec<i64> = Vec::new();
        for c in self.info.categories.to_tracker(&query.categories, false) {
            if let Ok(n) = c.parse::<i64>()
                && !categories.contains(&n)
            {
                categories.push(n);
            }
        }
        if !categories.is_empty() {
            body["categories"] = categories.into();
        }
        let req = HttpRequest::post(API_SEARCH_ENDPOINT)
            .header("Accept", common::ACCEPT_JSON)
            .body("application/json", body.to_string().into_bytes());
        Ok(vec![vec![vec![IndexerRequest::new(req)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status != 200 {
            return Err(common::unexpected_status(response.status));
        }
        common::expect_json(response.content_type())?;
        let parsed: KnabenResponse = serde_json::from_slice(&response.body).map_err(IndexerError::parse)?;
        let mut out = Vec::new();
        for row in parsed.hits.unwrap_or_default().into_iter().filter(|r| r.seeders.unwrap_or(0) > 0) {
            let mut categories = Vec::new();
            for id in row.category_ids.unwrap_or_default() {
                for c in self.info.categories.from_tracker(&id.to_string()) {
                    if !categories.contains(&c) {
                        categories.push(c);
                    }
                }
            }
            let seeders = row.seeders.unwrap_or(0);
            out.push(Release {
                guid: row.details.clone(),
                title: row.title,
                info_url: row.details,
                download_url: present(row.link),
                magnet_url: present(row.magnet_url),
                categories,
                info_hash: row.hash,
                size: Some(row.bytes.unwrap_or(0)),
                seeders: Some(seeders),
                peers: Some(row.peers.unwrap_or(0) + seeders),
                publish_date: row.date.as_deref().and_then(|d| publish_date(d, now)),
                download_volume_factor: Some(0.0),
                upload_volume_factor: Some(1.0),
                ..Release::default()
            });
        }
        Ok(out)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        common::validate_torrent(data)
    }
}
