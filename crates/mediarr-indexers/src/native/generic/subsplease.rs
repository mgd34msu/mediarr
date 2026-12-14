//! SubsPlease: the anime releases of the SubsPlease group, read from the site's JSON API.

use std::fmt;
use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, Visitor};

use super::common::{self, category};
use crate::categories::CategoryMap;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Protocol, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "SubsPlease", info, fields, validate: no_validation, build }
}

fn category_map() -> CategoryMap {
    let mut map = CategoryMap::new();
    map.add("1", category(5070), None);
    map.add("2", category(2020), None);
    map
}

fn info() -> IndexerInfo {
    let map = category_map();
    IndexerInfo {
        legacy_links: common::strings(&["https://subsplease.nocensor.space/"]),
        capabilities: common::capabilities(&[P::Q, P::Season, P::Ep], &[P::Q], &[], &[], &map),
        categories: map,
        ..common::info(
            "SubsPlease",
            "SubsPlease - A better HorribleSubs/Erai replacement",
            Protocol::Torrent,
            Privacy::Public,
            &[
                "https://subsplease.org/",
                "https://subsplease.mrunblock.bond/",
                "https://subsplease.nocensor.click/",
            ],
        )
    }
}

fn fields() -> Vec<SchemaField> {
    Vec::new()
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(SubsPlease { info: info(), base_url: settings.base_url.clone() }))
}

/// The SubsPlease indexer.
#[derive(Debug)]
pub struct SubsPlease {
    info: IndexerInfo,
    base_url: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SubsPleaseRelease {
    release_date: Option<String>,
    show: Option<String>,
    episode: Option<String>,
    downloads: Option<Vec<SubsPleaseDownload>>,
    image_url: Option<String>,
    page: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SubsPleaseDownload {
    res: Option<String>,
    magnet: Option<String>,
}

/// The releases of an answer, in the order the API lists them.
#[derive(Debug, Default)]
struct Releases(Vec<SubsPleaseRelease>);

impl<'de> Deserialize<'de> for Releases {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct InOrder;
        impl<'de> Visitor<'de> for InOrder {
            type Value = Releases;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object of releases")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Releases, A::Error> {
                let mut out = Vec::new();
                while let Some((_, release)) = map.next_entry::<String, SubsPleaseRelease>()? {
                    out.push(release);
                }
                Ok(Releases(out))
            }
        }
        deserializer.deserialize_map(InOrder)
    }
}

/// The size a magnet link gives (`xl`), or an estimate from the resolution.
fn release_size(download: &SubsPleaseDownload) -> i64 {
    static SIZE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)&xl=(?P<size>\d+)").unwrap_or_else(|e| panic!("{e}")));
    if let Some(size) = download
        .magnet
        .as_deref()
        .and_then(|m| SIZE.captures(m))
        .and_then(|c| c["size"].parse::<i64>().ok())
        .filter(|s| *s > 0)
    {
        return size;
    }
    const MB: i64 = 1024 * 1024;
    const GB: i64 = 1024 * MB;
    match download.res.as_deref() {
        Some("1080") => (1.3 * GB as f64) as i64,
        Some("720") => 700 * MB,
        Some("480") => 350 * MB,
        _ => GB,
    }
}

fn release_date(text: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let text = text.trim();
    DateTime::parse_from_rfc3339(text)
        .or_else(|_| DateTime::parse_from_rfc2822(text))
        .map(|d| d.with_timezone(&Utc))
        .ok()
        .or_else(|| crate::dates::from_unknown(text, now).ok())
}

impl SubsPlease {
    fn request(&self, term: &str, query: &SearchQuery) -> RequestTiers {
        static GROUP: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\[?SubsPlease\]?\s*").unwrap_or_else(|e| panic!("{e}")));
        static RESOLUTION: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\d{3,4}p").unwrap_or_else(|e| panic!("{e}")));
        let mut params = vec![("tz", "UTC".to_string())];
        if query.is_rss() {
            params.push(("f", "latest".into()));
        } else {
            let mut search = GROUP.replace_all(term, "").trim().to_string();
            if let Some(resolution) = RESOLUTION.find(&search).map(|m| m.as_str().to_string()) {
                search = search.replace(&resolution, "").trim().to_string();
            }
            params.push(("f", "search".into()));
            params.push(("s", search));
        }
        let url = format!("{}/api/?{}", self.base_url.trim_end_matches('/'), common::query_string(&params));
        vec![vec![vec![common::get(url, common::ACCEPT_JSON)]]]
    }
}

#[async_trait]
impl Indexer for SubsPlease {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        Ok(match query.kind {
            SearchType::Music | SearchType::Book => Vec::new(),
            SearchType::Tv => {
                let mut term = query.sanitized_term().trim().to_string();
                // Seasons after the first are written S2, not S02.
                if let Some(season) = query.season.filter(|s| *s > 1) {
                    term.push_str(&format!(" S{season}"));
                }
                if let Some(episode) =
                    query.episode.as_deref().and_then(|e| e.trim().parse::<i32>().ok()).filter(|e| *e > 0)
                {
                    term.push_str(&format!(" {episode:02}"));
                }
                self.request(&term, query)
            }
            SearchType::Search | SearchType::Movie => self.request(&query.sanitized_term(), query),
        })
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
        let content = response.text(encoding_rs::UTF_8);
        // Without results the API answers with an empty array or nothing at all.
        if content.trim().is_empty() || content == "[]" {
            return Ok(Vec::new());
        }
        let releases: Releases = serde_json::from_str(&content).map_err(IndexerError::parse)?;
        let mut out = Vec::new();
        for value in releases.0 {
            let episode = value.episode.clone().unwrap_or_default();
            let show = value.show.clone().unwrap_or_default();
            for d in value.downloads.as_deref().unwrap_or_default() {
                let mut release = Release {
                    info_url: Some(format!(
                        "{}shows/{}/",
                        self.base_url,
                        value.page.as_deref().unwrap_or("")
                    )),
                    publish_date: value.release_date.as_deref().and_then(|t| release_date(t, now)),
                    files: Some(1),
                    categories: vec![category(5070)],
                    seeders: Some(1),
                    peers: Some(2),
                    minimum_ratio: Some(1.0),
                    // 48 hours.
                    minimum_seed_time: Some(172_800),
                    download_volume_factor: Some(0.0),
                    upload_volume_factor: Some(1.0),
                    ..Release::default()
                };
                if let Some(image) = value.image_url.as_deref().filter(|i| !i.trim().is_empty()) {
                    release.poster_url = Some(format!("{}{}", self.base_url, image.trim_start_matches('/')));
                }
                if episode.to_lowercase() == "movie" {
                    release.categories.push(category(2020));
                }
                release.title =
                    Some(format!("[SubsPlease] {show} - {episode} ({}p)", d.res.as_deref().unwrap_or("")));
                release.magnet_url = d.magnet.clone();
                release.download_url = None;
                release.guid = d.magnet.clone();
                release.size = Some(release_size(d));
                out.push(release);
            }
        }
        Ok(out)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        common::validate_torrent(data)
    }
}
