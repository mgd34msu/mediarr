//! PassThePopcorn: a movie tracker searched through its JSON interface, authenticated by the
//! `ApiUser` and `ApiKey` headers on every request, downloads included.
//!
//! The site marks Golden Popcorn and staff-approved releases. Mediarr's flags have no such
//! marks: a Golden Popcorn release is flagged `internal`, the closest of them (a release of
//! the site's own standard); approval has no counterpart and is not flagged.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mediarr_http::Url;
use serde_json::Value;

use super::common::{
    ACCEPT_JSON, Modes, Params, category_map, checkbox, field, flag, has_imdb, int, int32, json_body,
    secret_textbox, text, textbox, torrent_info, tv_search_string, validate_torrent,
};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session};
use crate::model::{IndexerFlag, Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const PAGE_SIZE: u32 = 50;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "PassThePopcorn", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let categories = category_map(&[
        ("1", 2000, Some("Feature Film")),
        ("2", 2000, Some("Short Film")),
        ("3", 2000, Some("Miniseries")),
        ("4", 2000, Some("Stand-up Comedy")),
        ("5", 2000, Some("Live Performance")),
        ("6", 2000, Some("Movie Collection")),
    ]);
    let mut info = torrent_info(
        "PassThePopcorn",
        "PassThePopcorn (PTP) is a Private site for MOVIES / TV",
        Privacy::Private,
        &["https://passthepopcorn.me"],
        &[],
        Modes { movie: &[P::Q, P::ImdbId], ..Modes::default() },
        categories,
    );
    info.capabilities.limits_default = Some(PAGE_SIZE);
    info.capabilities.limits_max = Some(PAGE_SIZE);
    info.supports_pagination = true;
    info
}

fn fields() -> Vec<SchemaField> {
    vec![
        textbox(
            "aPIUser",
            "API User",
            "These settings are found in your PassThePopcorn security settings (Edit Profile > Security).",
        ),
        secret_textbox("aPIKey", "API Key", "Site API Key"),
        checkbox("freeleechOnly", "Freeleech Only", false, "Return only freeleech torrents"),
        checkbox("goldenPopcornOnly", "Golden Popcorn only", false, "Search Golden Popcorn releases only")
            .advanced(),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("aPIUser", "API User"), ("aPIKey", "API Key")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(PassThePopcorn {
        info: info(),
        api_user: settings.text("aPIUser"),
        api_key: settings.text("aPIKey"),
        freeleech_only: settings.bool("freeleechOnly"),
        golden_popcorn_only: settings.bool("goldenPopcornOnly"),
        base_url: settings.base_url,
    }))
}

/// The PassThePopcorn indexer.
pub struct PassThePopcorn {
    info: IndexerInfo,
    base_url: String,
    api_user: String,
    api_key: String,
    freeleech_only: bool,
    golden_popcorn_only: bool,
}

impl std::fmt::Debug for PassThePopcorn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PassThePopcorn")
            .field("base_url", &self.base_url)
            .field("api_user", &self.api_user)
            .finish_non_exhaustive()
    }
}

impl PassThePopcorn {
    fn with_credentials(&self, req: HttpRequest) -> HttpRequest {
        req.header("ApiUser", &self.api_user).header("ApiKey", &self.api_key)
    }

    fn request(&self, term: &str, query: &SearchQuery) -> RequestTiers {
        let mut params = Params::new();
        params.set("action", "advanced");
        params.set("json", "noredirect");
        params.set("grouping", "0");
        params.set("order_by", "time");
        params.set("order_way", "desc");
        params.set("searchstr", term);
        if self.freeleech_only {
            params.set("freetorrent", "1");
        }
        if self.golden_popcorn_only {
            params.set("scene", "2");
        }
        let mut categories: Vec<i64> = Vec::new();
        for c in self
            .info
            .categories
            .to_tracker(&query.categories, false)
            .iter()
            .filter_map(|c| c.parse::<i64>().ok())
        {
            if !categories.contains(&c) {
                categories.push(c);
            }
        }
        if query.is_rss() {
            for c in &categories {
                params.set(&format!("filter_cat[{c}]"), "1");
            }
        }
        if let (Some(limit), Some(offset)) = (query.limit.filter(|l| *l > 0), query.offset.filter(|o| *o > 0))
        {
            params.set("page", (offset / limit + 1).to_string());
        }
        let url = format!("{}/torrents.php?{}", self.base_url.trim().trim_end_matches('/'), params.query());
        let req = self.with_credentials(HttpRequest::get(url).header("Accept", ACCEPT_JSON));
        vec![vec![vec![IndexerRequest::new(req)]]]
    }

    fn poster_url(cover: Option<String>) -> Option<String> {
        let cover = cover.filter(|c| !c.trim().is_empty())?;
        let url = Url::parse(cover.trim()).ok()?;
        matches!(url.scheme(), "http" | "https").then(|| url.to_string())
    }
}

/// A number the site writes as text, zero when it is missing.
fn number(value: &Value, name: &str) -> i64 {
    int(value, name).unwrap_or(0)
}

#[async_trait]
impl Indexer for PassThePopcorn {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> std::time::Duration {
        std::time::Duration::from_secs(4)
    }

    fn page_size(&self) -> usize {
        PAGE_SIZE as usize
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = match query.kind {
            SearchType::Movie if has_imdb(query) => query.full_imdb_id().unwrap_or_default(),
            SearchType::Movie | SearchType::Search => query.sanitized_term(),
            SearchType::Tv if has_imdb(query) => query.full_imdb_id().unwrap_or_default(),
            SearchType::Tv => tv_search_string(query),
            SearchType::Music | SearchType::Book => return Ok(Vec::new()),
        };
        Ok(self.request(&term, query))
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status != 200 {
            if response.status == 403 {
                return Err(IndexerError::RequestLimit(
                    "PTP Query Limit Reached. Please try again later.".into(),
                ));
            }
            if response.status == 429 {
                if response.text(encoding_rs::UTF_8).contains("We are not a TV indexer") {
                    return Err(IndexerError::Status {
                        status: 400,
                        message: "Invalid indexer request: We are not a TV indexer".into(),
                    });
                }
                return Err(IndexerError::RequestLimit(
                    "PTP Request Limit Reached. Please try again later.".into(),
                ));
            }
            return Err(IndexerError::Status {
                status: response.status,
                message: format!("Unexpected response status {} code from indexer request", response.status),
            });
        }
        let content_type = response.content_type().unwrap_or("");
        if content_type.split(';').next().map(str::trim) != Some(ACCEPT_JSON) {
            return Err(IndexerError::Parse(format!(
                "Unexpected response header {content_type} from indexer request, expected {ACCEPT_JSON}"
            )));
        }
        let json = json_body(response)?;
        let total = text(&json, "TotalResults").unwrap_or_default();
        let mut releases = Vec::new();
        let Some(movies) = field(&json, "Movies").and_then(Value::as_array) else { return Ok(releases) };
        if total.trim().is_empty() || total == "0" {
            return Ok(releases);
        }
        for movie in movies {
            let group_id = text(movie, "GroupId").unwrap_or_default();
            let year = int32(movie, "Year").unwrap_or(0);
            let imdb_id = text(movie, "ImdbId")
                .filter(|i| !i.trim().is_empty())
                .and_then(|i| i.trim().parse::<i64>().ok())
                .unwrap_or(0);
            let categories =
                self.info.categories.from_tracker(&text(movie, "CategoryId").unwrap_or_default());
            let genres: Vec<String> = field(movie, "Tags")
                .and_then(Value::as_array)
                .map(|tags| tags.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let poster_url = Self::poster_url(text(movie, "Cover"));
            let torrents = field(movie, "Torrents").and_then(Value::as_array).cloned().unwrap_or_default();
            for torrent in &torrents {
                let freeleech_type = text(torrent, "FreeleechType").map(|t| t.to_uppercase());
                let down = match freeleech_type.as_deref() {
                    Some("FREELEECH" | "NEUTRAL LEECH") => 0.0,
                    Some("HALF LEECH") => 0.5,
                    _ => 1.0,
                };
                if self.freeleech_only && down != 0.0 {
                    continue;
                }
                let up = if freeleech_type.as_deref() == Some("NEUTRAL LEECH") { 0.0 } else { 1.0 };
                let id = number(torrent, "Id");
                let seeders = number(torrent, "Seeders");
                let leechers = number(torrent, "Leechers");
                let upload_time = text(torrent, "UploadTime").unwrap_or_default();
                let publish_date = DateTime::parse_from_str(
                    &format!("{} +0000", upload_time.trim()),
                    "%Y-%m-%d %H:%M:%S %z",
                )
                .map(|d| d.with_timezone(&Utc))
                .ok()
                .or_else(|| super::common::json_datetime(&upload_time, Utc::now()));
                let mut release = Release {
                    guid: Some(format!("PassThePopcorn-{id}")),
                    title: text(torrent, "ReleaseName"),
                    year,
                    info_url: Some(format!(
                        "{}torrents.php?id={}&torrentid={id}",
                        self.base_url,
                        crate::cardigann::template::url_encode(&group_id)
                    )),
                    download_url: Some(format!("{}torrents.php?action=download&id={id}", self.base_url)),
                    categories: categories.clone(),
                    size: Some(number(torrent, "Size")),
                    grabs: i32::try_from(number(torrent, "Snatched")).ok(),
                    seeders: i32::try_from(seeders).ok(),
                    peers: i32::try_from(leechers + seeders).ok(),
                    publish_date,
                    imdb_id,
                    scene: Some(flag(torrent, "Scene")),
                    download_volume_factor: Some(down),
                    upload_volume_factor: Some(up),
                    minimum_ratio: Some(1.0),
                    minimum_seed_time: Some(345_600),
                    genres: genres.clone(),
                    poster_url: poster_url.clone(),
                    ..Release::default()
                };
                if flag(torrent, "GoldenPopcorn") {
                    release.add_flag(IndexerFlag::Internal);
                }
                releases.push(release);
            }
        }
        Ok(releases)
    }

    async fn download_request(&self, _session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        Ok(self.with_credentials(HttpRequest::get(link.as_str())))
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }
}
