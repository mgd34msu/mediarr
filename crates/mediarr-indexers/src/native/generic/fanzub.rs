//! Fanzub: an anime Usenet RSS feed, as Sonarr reads it (search terms joined with `|`, the
//! enclosure giving the NZB link and its size).

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::json;

use super::common::{self, category};
use super::rss_parser::{child, enclosures, items, load, parse_document, value};
use crate::categories::CategoryMap;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Protocol, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::newznab::{parse_feed_date, validate_nzb};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const DEFAULT_FEED: &str = "http://fanzub.com/rss/";
const PAGE_SIZE: u32 = 100;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "Fanzub", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let mut map = CategoryMap::new();
    map.add("anime", category(5070), Some("Anime"));
    IndexerInfo {
        capabilities: common::capabilities(&[P::Q, P::Season, P::Ep], &[], &[], &[], &map),
        categories: map,
        ..common::info(
            "Fanzub",
            "An anime Usenet index read through its RSS feed",
            Protocol::Usenet,
            Privacy::Public,
            &[],
        )
    }
}

fn fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("rssUrl", "RSS URL", "textbox", json!(DEFAULT_FEED))
            .help("The address of Fanzub's RSS feed"),
        SchemaField::new(
            "animeStandardFormatSearch",
            "Search anime in standard format",
            "checkbox",
            json!(false),
        )
        .help("Also search by season and episode numbers (S01E01), not only by absolute episode number"),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    let url = settings.opt_text("rssUrl").unwrap_or_else(|| DEFAULT_FEED.into());
    match url::Url::parse(&url) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => Vec::new(),
        _ => vec![("rssUrl".into(), "must be an http or https address".into())],
    }
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Fanzub {
        info: info(),
        feed: settings.opt_text("rssUrl").unwrap_or_else(|| DEFAULT_FEED.into()),
        standard_format: settings.bool("animeStandardFormatSearch"),
    }))
}

/// The Fanzub indexer.
#[derive(Debug)]
pub struct Fanzub {
    info: IndexerInfo,
    feed: String,
    standard_format: bool,
}

/// Characters Fanzub's search does not take.
fn clean_title(title: &str) -> String {
    static REMOVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[!?`]").unwrap_or_else(|e| panic!("{e}")));
    REMOVE.replace_all(title, "").trim().to_string()
}

impl Fanzub {
    fn request(&self, query: Option<String>) -> IndexerRequest {
        let mut url = format!("{}?cat=anime&max={PAGE_SIZE}", self.feed);
        if let Some(q) = query.filter(|q| !q.is_empty()) {
            url.push_str("&q=");
            url.push_str(&q);
        }
        common::get(url, "application/rss+xml, text/rss+xml, application/xml, text/xml")
    }

    /// The quoted alternatives of a search, as Sonarr writes them (spaces already escaped).
    fn search_strings(&self, query: &SearchQuery) -> Vec<String> {
        let title = clean_title(query.term()).replace(' ', "%20");
        if title.is_empty() {
            return Vec::new();
        }
        let quoted =
            |formats: [String; 2]| formats.into_iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>();
        let season = query.season.filter(|s| *s > 0);
        let episode = query.episode.as_deref().and_then(|e| e.trim().parse::<i32>().ok()).filter(|e| *e > 0);
        match (season, episode) {
            (Some(s), Some(e)) => {
                let mut out = Vec::new();
                // An anime episode is asked for by its absolute number as well, as Sonarr does.
                out.extend(quoted([format!("{title}%20{e:02}"), format!("{title}%20-%20{e:02}")]));
                if self.standard_format {
                    out.extend(quoted([
                        format!("{title}%20S{s:02}E{e:02}"),
                        format!("{title}%20-%20S{s:02}E{e:02}"),
                    ]));
                }
                out
            }
            (Some(s), None) if self.standard_format => {
                quoted([format!("{title}%20S{s:02}"), format!("{title}%20-%20S{s:02}")])
            }
            (Some(_), None) => Vec::new(),
            (None, Some(e)) => quoted([format!("{title}%20{e:02}"), format!("{title}%20-%20{e:02}")]),
            (None, None) => match title.rsplit_once("%20") {
                // An absolute number at the end of the words: releases put a dash before it
                // more often than not.
                Some((name, number)) if number.chars().all(|c| c.is_ascii_digit()) => {
                    quoted([title.clone(), format!("{name}%20-%20{number}")])
                }
                _ => vec![format!("\"{title}\"")],
            },
        }
    }
}

#[async_trait]
impl Indexer for Fanzub {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        if query.is_rss() {
            return Ok(vec![vec![vec![self.request(None)]]]);
        }
        if !matches!(query.kind, SearchType::Tv | SearchType::Search) {
            return Ok(Vec::new());
        }
        let strings = self.search_strings(query);
        if strings.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![vec![vec![self.request(Some(strings.join("|")))]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status != 200 {
            return Err(common::unexpected_status(response.status));
        }
        let text = load(response)?;
        let doc = parse_document(&text)?;
        let mut out = Vec::new();
        for item in items(&doc) {
            let Some(title) =
                child(item, "title").map(value).map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
            else {
                continue;
            };
            let enclosure = enclosures(item).into_iter().find(|e| e.url.is_some());
            let link = child(item, "link").map(value).map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
            let download = enclosure.as_ref().and_then(|e| e.url.clone()).or_else(|| link.clone());
            let Some(download) = download else { continue };
            let mut release = Release {
                guid: child(item, "guid")
                    .map(value)
                    .map(|g| g.trim().to_string())
                    .filter(|g| !g.is_empty())
                    .or_else(|| Some(download.clone())),
                title: Some(title),
                description: child(item, "description").map(value).filter(|d| !d.trim().is_empty()),
                size: enclosure.as_ref().map(|e| e.length).filter(|l| *l > 0),
                download_url: Some(download),
                info_url: link,
                comment_url: child(item, "comments").map(value).filter(|c| !c.trim().is_empty()),
                publish_date: child(item, "pubDate").map(value).and_then(|d| parse_feed_date(d.trim())),
                ..Release::default()
            };
            release.add_category(category(5070));
            out.push(release);
        }
        Ok(out)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_nzb(data)
    }
}
