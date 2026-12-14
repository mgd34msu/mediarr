//! Torrent RSS Feed: any RSS feed of torrents. How the feed is read (EZRSS, the enclosure, a
//! size element, the description) is detected from the feed itself, as Prowlarr's
//! `TorrentRssSettingsDetector` does, and kept for a week.

use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::{Value as Json, json};

use super::common::{self, category};
use super::rss_parser::{self, EZRSS_NS, TorrentRssParser};
use crate::categories::CategoryMap;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Protocol, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::search::SearchQuery;
use crate::service::SchemaField;

/// Releases smaller than this are taken for a feed that does not give the content's size.
const VALID_SIZE_THRESHOLD: i64 = 2 * 1024 * 1024;

/// How long a detected format is kept.
const DETECTION_TTL: Duration = Duration::from_secs(7 * 24 * 3600);

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "TorrentRssIndexer", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let mut map = CategoryMap::new();
    map.add("1", category(8000), None);
    IndexerInfo {
        capabilities: common::capabilities(&[P::Q], &[P::Q], &[P::Q], &[P::Q], &map),
        categories: map,
        supports_search: false,
        ..common::info(
            "Torrent RSS Feed",
            "Generic RSS Feed containing torrents",
            Protocol::Torrent,
            Privacy::Public,
            &[],
        )
    }
}

fn fields() -> Vec<SchemaField> {
    vec![
        // The feed's address is the indexer's own setting: it has no site addresses to choose from.
        SchemaField::new("baseUrl", "Full RSS Feed URL", "textbox", json!(""))
            .help("To sync to your apps you will need to include the 8000(Other) in the Sync Categories"),
        SchemaField::new("cookie", "Cookie", "textbox", json!(""))
            .help("If your site requires a login cookie to access the RSS, you'll have to retrieve it via a browser.")
            .secret(),
        SchemaField::new("allowZeroSize", "Allow Zero Size", "checkbox", json!(false)).help(
            "Enabling this will allow you to use feeds that don't specify release size, but be careful, size related checks will not be performed.",
        ),
        SchemaField::new("defaultReleaseSize", "Default Release Size", "number", Json::Null)
            .help("Add a default size for feeds with missing sizes, in MB.")
            .advanced(),
    ]
}

fn feed_url(settings: &NativeSettings) -> String {
    settings.text("baseUrl").trim().trim_end_matches('/').to_string()
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    let url = feed_url(settings);
    if url.is_empty() {
        return vec![("baseUrl".into(), "Full RSS Feed URL is required".into())];
    }
    match url::Url::parse(&url) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => Vec::new(),
        _ => vec![("baseUrl".into(), "must be an http or https address".into())],
    }
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    let feed_url = feed_url(&settings);
    if feed_url.is_empty() {
        return Err(IndexerError::Config("Full RSS Feed URL is required".into()));
    }
    let mut info = info();
    info.links = vec![feed_url.clone()];
    Ok(Arc::new(TorrentRssIndexer {
        info,
        feed_url,
        cookie: settings.opt_text("cookie"),
        allow_zero_size: settings.bool("allowZeroSize"),
        default_release_size: settings.float("defaultReleaseSize"),
        detected: Mutex::new(None),
    }))
}

/// The Torrent RSS Feed indexer.
#[derive(Debug)]
pub struct TorrentRssIndexer {
    info: IndexerInfo,
    feed_url: String,
    cookie: Option<String>,
    allow_zero_size: bool,
    default_release_size: Option<f64>,
    /// The format detected for the feed, and when.
    detected: Mutex<Option<(Instant, TorrentRssParser)>>,
}

fn unsupported(why: &str) -> IndexerError {
    IndexerError::Parse(why.to_string())
}

fn parse_with(parser: &TorrentRssParser, response: &HttpResponse) -> Result<Vec<Release>, IndexerError> {
    parser.parse(response).map_err(|e| IndexerError::Parse(format!("Unable to parse indexer: {e}")))
}

fn is_valid_download_url(url: Option<&str>) -> bool {
    url.is_some_and(|u| {
        !u.trim().is_empty()
            && (u.starts_with("magnet:") || u.starts_with("http:") || u.starts_with("https:"))
    })
}

fn size(r: &Release) -> i64 {
    r.size.unwrap_or(0)
}

fn validate_releases(releases: &[Release]) -> Result<(), IndexerError> {
    if releases.is_empty() {
        return Err(unsupported("Empty feed, cannot check if feed is parsable."));
    }
    if releases.iter().any(|r| r.title.as_deref().is_none_or(|t| t.trim().is_empty())) {
        return Err(unsupported("Feed contains releases without title."));
    }
    if releases.iter().any(|r| !is_valid_download_url(r.download_url.as_deref())) {
        return Err(unsupported("Failed to find a valid download url in the feed."));
    }
    let guids: Vec<&str> = releases.iter().filter_map(|r| r.guid.as_deref()).collect();
    let mut distinct: Vec<&str> = guids.clone();
    distinct.sort_unstable();
    distinct.dedup();
    if distinct.len() != guids.len() {
        return Err(unsupported("Feed contains releases with same guid, rejecting malformed rss feed."));
    }
    Ok(())
}

fn validate_release_size(releases: &[Release], allow_zero_size: bool) -> Result<(), IndexerError> {
    if !allow_zero_size && releases.iter().any(|r| size(r) == 0) {
        return Err(unsupported("Feed doesn't contain the release content size."));
    }
    if releases.iter().any(|r| size(r) != 0 && size(r) < VALID_SIZE_THRESHOLD) {
        return Err(unsupported(
            "Size of one or more releases lower than 2.0 MB, feed must contain release content size.",
        ));
    }
    Ok(())
}

/// Whether the feed is an EZRSS feed: by the `torrent` prefix, its DTD, or its namespace.
fn is_eztv_feed(response: &HttpResponse) -> Result<bool, IndexerError> {
    static DTD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<!DOCTYPE[^>\[]*["']http://xmlns\.ezrss\.it/0\.1/dtd/["']"#)
            .unwrap_or_else(|e| panic!("{e}"))
    });
    let text = rss_parser::load(response)?;
    let doc = rss_parser::parse_document(&text)?;
    if doc.root_element().lookup_namespace_uri(Some("torrent")) == Some(EZRSS_NS) {
        return Ok(true);
    }
    if DTD.is_match(&text) {
        return Ok(true);
    }
    Ok(doc.descendants().any(|n| n.is_element() && n.lookup_namespace_uri(None) == Some(EZRSS_NS)))
}

fn ezrss_settings(
    response: &HttpResponse,
    allow_zero_size: bool,
) -> Result<Option<TorrentRssParser>, IndexerError> {
    if !is_eztv_feed(response)? {
        return Ok(None);
    }
    let parser = TorrentRssParser::ezrss();
    let releases = parse_with(&parser, response)?;
    match validate_releases(&releases).and_then(|()| validate_release_size(&releases, allow_zero_size)) {
        Ok(()) => Ok(Some(parser)),
        Err(e) => {
            tracing::debug!(error = %e, "the feed is not readable as EZRSS");
            Ok(None)
        }
    }
}

fn generic_settings(
    response: &HttpResponse,
    allow_zero_size: bool,
) -> Result<TorrentRssParser, IndexerError> {
    let mut parser = TorrentRssParser {
        use_enclosure_url: true,
        use_enclosure_length: true,
        parse_seeders_in_description: true,
        ..TorrentRssParser::default()
    };
    let has_enclosure = TorrentRssParser::first_item_has_enclosure(response)?
        .ok_or_else(|| unsupported("Empty feed, cannot check if feed is parsable."))?;
    if !has_enclosure {
        parser.use_enclosure_url = false;
    }
    let mut releases = parse_with(&parser, response)?;
    validate_releases(&releases)?;
    if !releases.iter().any(|r| r.seeders.is_some()) {
        parser.parse_seeders_in_description = false;
    }
    if !releases.iter().any(|r| size(r) < VALID_SIZE_THRESHOLD) {
        return Ok(parser);
    }
    parser.use_enclosure_length = false;
    for name in ["size", "Size"] {
        parser.size_element_name = Some(name.to_string());
        releases = parse_with(&parser, response)?;
        validate_releases(&releases)?;
        if !releases.iter().any(|r| size(r) < VALID_SIZE_THRESHOLD) {
            return Ok(parser);
        }
    }
    parser.size_element_name = None;
    parser.parse_size_in_description = true;
    releases = parse_with(&parser, response)?;
    validate_releases(&releases)?;
    if releases.iter().filter(|r| size(r) >= VALID_SIZE_THRESHOLD).count() > releases.len() / 2 {
        if releases.iter().any(|r| size(r) < VALID_SIZE_THRESHOLD) {
            tracing::debug!(url = %response.request_url, "the feed contains very small releases");
        }
        return Ok(parser);
    }
    parser.parse_size_in_description = false;
    releases = parse_with(&parser, response)?;
    validate_releases(&releases)?;
    validate_release_size(&releases, allow_zero_size)?;
    Ok(parser)
}

/// How the feed is to be read, detected from one of its answers.
fn detect(response: &HttpResponse, allow_zero_size: bool) -> Result<TorrentRssParser, IndexerError> {
    if let Some(parser) = ezrss_settings(response, allow_zero_size)? {
        return Ok(parser);
    }
    generic_settings(response, allow_zero_size)
}

impl TorrentRssIndexer {
    /// The parser for the detected format, with the feed's defaults.
    fn parser(&self, detected: &TorrentRssParser) -> TorrentRssParser {
        if detected.ezrss {
            return TorrentRssParser::ezrss();
        }
        TorrentRssParser {
            use_guid_info_url: false,
            default_release_size: self.default_release_size,
            default_release_seeders: Some(1),
            ..detected.clone()
        }
    }

    fn detected(&self, response: &HttpResponse) -> Result<TorrentRssParser, IndexerError> {
        if let Ok(slot) = self.detected.lock()
            && let Some((at, parser)) = slot.as_ref()
            && at.elapsed() < DETECTION_TTL
        {
            return Ok(parser.clone());
        }
        let parser = detect(response, self.allow_zero_size)?;
        if let Ok(mut slot) = self.detected.lock() {
            *slot = Some((Instant::now(), parser.clone()));
        }
        Ok(parser)
    }
}

#[async_trait]
impl Indexer for TorrentRssIndexer {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        if !query.is_rss() {
            return Ok(Vec::new());
        }
        Ok(vec![vec![vec![common::get(self.feed_url.clone(), common::ACCEPT_RSS)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status != 200 {
            return Err(IndexerError::Status {
                status: response.status,
                message: format!(
                    "Indexer API call resulted in an unexpected StatusCode [{}]",
                    response.status
                ),
            });
        }
        let detected = self.detected(response)?;
        self.parser(&detected).parse(response)
    }

    fn cookies(&self) -> Option<String> {
        self.cookie.clone()
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        common::validate_torrent(data)
    }
}
