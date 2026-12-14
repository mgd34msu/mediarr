//! ShizaProject: the public tracker of a Russian anime release group, searched through its
//! GraphQL API. Upstream marks it obsolete.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;

use super::common::{self, ACCEPT_JSON, Meta, Params, cat::*, regex};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const META: Meta = Meta {
    name: "ShizaProject",
    description: "ShizaProject Tracker is a Public RUSSIAN tracker and release group for ANIME",
    language: "ru-RU",
    privacy: Privacy::Public,
    links: &["https://shiza-project.com/"],
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q], music: &[], book: &[], raw_search: false };

/// Release type id, standard category, release type.
const CATEGORIES: &[(u32, u32, &str)] = &[
    (1, TV_ANIME, "TV"),
    (2, TV_ANIME, "TV_SPECIAL"),
    (3, TV_ANIME, "ONA"),
    (4, TV_ANIME, "OVA"),
    (5, MOVIES, "MOVIE"),
    (6, MOVIES, "SHORT_MOVIE"),
];

/// Releases fetched per search; the API has no paging the search uses.
const RELEASES_PER_SEARCH: u32 = 50;

/// The GraphQL query, laid out as upstream sends it once its line breaks become spaces.
const GRAPHQL_QUERY: &str = concat!(
    "\n",
    "            query fetchReleases($first: Int, $query: String) {\n",
    "                releases(first: $first, query: $query) {\n",
    "                    edges {\n",
    "                        node {\n",
    "                            name\n",
    "                            type\n",
    "                            originalName\n",
    "                            alternativeNames\n",
    "                            publishedAt\n",
    "                            slug\n",
    "                            torrents {\n",
    "                                synopsis\n",
    "                                downloaded\n",
    "                                seeders\n",
    "                                leechers\n",
    "                                size\n",
    "                                magnetUri\n",
    "                                updatedAt\n",
    "                                file {\n",
    "                                    url\n",
    "                                }\n",
    "                                videoQualities\n",
    "                            }\n",
    "                        }\n",
    "                    }\n",
    "                }\n",
    "            }",
);

static INFO: LazyLock<IndexerInfo> =
    LazyLock::new(|| common::torrent_info(META, PARAMS, common::category_map(CATEGORIES)));

/// A season and episode at the end of the term (`S01E02`, `05`) breaks the site's search.
static EPISODE_SUFFIX: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:[SsEe]?\d{1,4}){1,2}$"));

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "Shizaproject",
        info: || INFO.clone(),
        fields,
        validate: no_validation,
        build,
    }
}

fn fields() -> Vec<SchemaField> {
    Vec::new()
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Shizaproject { base_url: settings.base_url.clone() }))
}

#[derive(Debug)]
struct Shizaproject {
    base_url: String,
}

#[derive(Debug, Deserialize)]
struct ReleasesResponse {
    data: Option<Data>,
    errors: Option<Vec<ApiError>>,
}

#[derive(Debug, Deserialize)]
struct ApiError {
    extensions: Option<ErrorExtensions>,
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ErrorExtensions {
    code: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Data {
    releases: Option<Releases>,
}

#[derive(Debug, Deserialize)]
struct Releases {
    #[serde(default)]
    edges: Vec<Edge>,
}

#[derive(Debug, Deserialize)]
struct Edge {
    node: Node,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    name: Option<String>,
    original_name: Option<String>,
    #[serde(default)]
    alternative_names: Vec<String>,
    published_at: Option<String>,
    slug: Option<String>,
    #[serde(default)]
    torrents: Vec<Torrent>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Torrent {
    synopsis: Option<String>,
    downloaded: Option<i32>,
    seeders: Option<i32>,
    leechers: Option<i32>,
    size: Option<i64>,
    magnet_uri: Option<String>,
    updated_at: Option<String>,
    #[serde(default)]
    video_qualities: Vec<String>,
    file: Option<File>,
}

#[derive(Debug, Deserialize)]
struct File {
    url: Option<String>,
}

/// The names of a release, each once whatever its case, then the torrent's synopsis and its
/// video qualities.
fn compose_title(node: &Node, torrent: &Torrent) -> String {
    let mut names: Vec<&str> = Vec::new();
    let candidates = [node.name.as_deref().unwrap_or(""), node.original_name.as_deref().unwrap_or("")]
        .into_iter()
        .chain(node.alternative_names.iter().map(String::as_str));
    for name in candidates {
        if !names.iter().any(|n| n.to_uppercase() == name.to_uppercase()) {
            names.push(name);
        }
    }
    let mut title = format!("{} {}", names.join(" / "), torrent.synopsis.as_deref().unwrap_or(""));
    if !torrent.video_qualities.is_empty() {
        title.push_str(&format!(" [{}]", torrent.video_qualities.join(" ")));
    }
    title
}

fn parse_date(text: Option<&str>, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let text = text?.trim();
    DateTime::parse_from_rfc3339(text)
        .map(|d| d.with_timezone(&Utc))
        .ok()
        .or_else(|| crate::dates::from_unknown(text, now).ok())
}

#[async_trait]
impl Indexer for Shizaproject {
    fn info(&self) -> &IndexerInfo {
        &INFO
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        if matches!(query.kind, SearchType::Music | SearchType::Book) {
            return Ok(Vec::new());
        }
        let term = common::search_string(query);
        let variables = json!({
            "first": RELEASES_PER_SEARCH,
            "query": EPISODE_SUFFIX.replace(&term, "").trim_end(),
        });
        let params = [
            ("query", GRAPHQL_QUERY.replace('\n', " ").trim().to_string()),
            ("variables", variables.to_string()),
        ];
        let url = format!("{}graphql?{}", self.base_url, common::query_string(&params));
        Ok(vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_JSON))]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let answer: ReleasesResponse = serde_json::from_slice(&response.body).map_err(IndexerError::parse)?;
        if let Some(errors) = answer.errors.filter(|e| !e.is_empty()) {
            let mut message = "Errors:\n".to_string();
            for e in errors {
                let code = e.extensions.and_then(|x| x.code).unwrap_or_default();
                message.push_str(&format!("{code} - {}\n", e.message.unwrap_or_default()));
            }
            return Err(IndexerError::Parse(message));
        }
        let edges = answer.data.and_then(|d| d.releases).map(|r| r.edges).unwrap_or_default();
        let mut releases = Vec::new();
        for edge in &edges {
            let node = &edge.node;
            let published = parse_date(node.published_at.as_deref(), now);
            for torrent in &node.torrents {
                let updated = parse_date(torrent.updated_at.as_deref(), now);
                let publish_date = match (published, updated) {
                    (Some(p), Some(u)) => Some(p.max(u)),
                    (None, u) => u,
                    (p, None) => p,
                };
                let file_url = torrent.file.as_ref().and_then(|f| f.url.clone());
                let seeders = torrent.seeders.unwrap_or(0);
                releases.push(Release {
                    title: Some(compose_title(node, torrent)),
                    info_url: Some(format!(
                        "{}releases/{}/",
                        self.base_url,
                        node.slug.as_deref().unwrap_or("")
                    )),
                    download_volume_factor: Some(0.0),
                    upload_volume_factor: Some(1.0),
                    seeders: Some(seeders),
                    peers: Some(torrent.leechers.unwrap_or(0) + seeders),
                    grabs: torrent.downloaded,
                    categories: INFO.categories.from_tracker_desc(node.kind.as_deref().unwrap_or("")),
                    publish_date,
                    guid: file_url.clone(),
                    download_url: file_url,
                    magnet_url: torrent.magnet_uri.clone(),
                    size: torrent.size,
                    ..Release::default()
                });
            }
        }
        Ok(releases)
    }
}
