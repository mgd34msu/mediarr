//! Rarbg: the public tracker's `torrentapi.org` JSON API (the site closed in May 2023). Every
//! request carries a token the API hands out; it is kept in the indexer for fourteen minutes and
//! renewed when the API reports it invalid or expired.

use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::Value;

use super::common::{
    ACCEPT_JSON, Modes, Params, category_map, checkbox, field, int, int32, json_datetime, text, torrent_info,
    tv_search_string, validate_torrent,
};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const TOKEN_TTL: Duration = Duration::from_secs(14 * 60);
const RATE_LIMIT: Duration = Duration::from_secs(7);

fn app_id() -> String {
    format!("rralworP_{}", env!("CARGO_PKG_VERSION"))
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "Rarbg", info, fields, validate: no_validation, build }
}

fn info() -> IndexerInfo {
    // The adult category (4) is left out: the API does not support it.
    let categories = category_map(&[
        ("14", 2030, Some("Movies/XVID")),
        ("17", 2030, Some("Movies/x264")),
        ("18", 5030, Some("TV Episodes")),
        ("23", 3010, Some("Music/MP3")),
        ("25", 3040, Some("Music/FLAC")),
        ("27", 4050, Some("Games/PC ISO")),
        ("28", 4050, Some("Games/PC RIP")),
        ("32", 1050, Some("Games/XBOX-360")),
        ("33", 4020, Some("Software/PC ISO")),
        ("40", 1080, Some("Games/PS3")),
        ("41", 5040, Some("TV HD Episodes")),
        ("42", 2050, Some("Movies/Full BD")),
        ("44", 2040, Some("Movies/x264/1080")),
        ("45", 2040, Some("Movies/x264/720")),
        ("46", 2050, Some("Movies/BD Remux")),
        ("47", 2060, Some("Movies/x264/3D")),
        ("48", 2040, Some("Movies/XVID/720")),
        ("49", 5045, Some("TV UHD Episodes")),
        // The API names this category after its top-100 page.
        ("49", 5045, Some("Movies/TV-UHD-episodes")),
        ("50", 2045, Some("Movies/x264/4k")),
        ("51", 2045, Some("Movies/x265/4k")),
        ("52", 2045, Some("Movs/x265/4k/HDR")),
        ("53", 1180, Some("Games/PS4")),
        ("54", 2040, Some("Movies/x265/1080")),
    ]);
    torrent_info(
        "Rarbg",
        "RARBG is a Public torrent site for MOVIES / TV / GENERAL",
        Privacy::Public,
        &["https://torrentapi.org/"],
        &["https://torrentapi.org"],
        Modes {
            tv: &[P::Q, P::Season, P::Ep, P::ImdbId, P::TvdbId],
            movie: &[P::Q, P::ImdbId, P::TmdbId],
            music: &[P::Q],
            ..Modes::default()
        },
        categories,
    )
}

fn fields() -> Vec<SchemaField> {
    vec![checkbox("rankedOnly", "Ranked Only", false, "Only include ranked results.")]
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Rarbg {
        info: info(),
        ranked_only: settings.bool("rankedOnly"),
        base_url: settings.base_url,
        token: Mutex::new(None),
        renew_token: Mutex::new(false),
    }))
}

/// The Rarbg indexer.
pub struct Rarbg {
    info: IndexerInfo,
    base_url: String,
    ranked_only: bool,
    /// The API token and when it was handed out.
    token: Mutex<Option<(Instant, String)>>,
    /// Whether the last answer reported the token invalid or expired.
    renew_token: Mutex<bool>,
}

impl std::fmt::Debug for Rarbg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rarbg")
            .field("base_url", &self.base_url)
            .field("ranked_only", &self.ranked_only)
            .finish_non_exhaustive()
    }
}

impl Rarbg {
    fn api_url(&self) -> String {
        format!("{}/pubapi_v2.php", self.base_url.trim_end_matches('/'))
    }

    fn current_token(&self) -> Option<String> {
        self.token.lock().ok().and_then(|t| {
            t.as_ref().filter(|(at, _)| at.elapsed() < TOKEN_TTL).map(|(_, token)| token.clone())
        })
    }

    fn expire_token(&self) {
        if let Ok(mut slot) = self.token.lock() {
            *slot = None;
        }
    }

    async fn fetch_token(&self, session: &Session) -> Result<String, IndexerError> {
        let mut req = HttpRequest::get(format!("{}?get_token=get_token&app_id={}", self.api_url(), app_id()))
            .header("Accept", ACCEPT_JSON);
        req.rate_limit = RATE_LIMIT;
        req.timeout = Some(session.timeout);
        let response = session.http.send(&req).await?;
        let json: Value = serde_json::from_slice(&response.body)
            .map_err(|e| IndexerError::Parse(format!("the token answer is not JSON: {e}")))?;
        let token = text(&json, "token")
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| IndexerError::Auth("Rarbg did not hand out an API token".into()))?;
        if let Ok(mut slot) = self.token.lock() {
            *slot = Some((Instant::now(), token.clone()));
        }
        Ok(token)
    }

    fn request(
        &self,
        query: &SearchQuery,
        term: &str,
        imdb: Option<String>,
        tmdb: Option<i64>,
        tvdb: Option<i64>,
    ) -> RequestTiers {
        let mut params = Params::new();
        params.set("limit", "100");
        params.set("token", self.current_token().unwrap_or_default());
        params.set("format", "json_extended");
        params.set("app_id", app_id());
        let rss = query.is_rss();
        if rss {
            params.set("mode", "list");
        } else {
            params.set("mode", "search");
            if let Some(imdb) = imdb {
                params.set("search_imdb", imdb);
            } else if let Some(tmdb) = tmdb.filter(|i| *i > 0) {
                params.set("search_themoviedb", tmdb.to_string());
            } else if let Some(tvdb) = tvdb.filter(|i| *i > 0) {
                params.set("search_tvdb", tvdb.to_string());
            }
            if !term.trim().is_empty() {
                params.set("search_string", term);
            }
        }
        if !self.ranked_only {
            params.set("ranked", "0");
        }
        let mut categories = self.info.categories.to_tracker(&query.categories, false);
        if categories.is_empty() {
            // Without categories some (games) are left out; all are asked for.
            categories = self.info.categories.tracker_categories();
        }
        params.set("category", categories.join(";"));
        let mut req =
            HttpRequest::get(format!("{}?{}", self.api_url(), params.query())).header("Accept", ACCEPT_JSON);
        if rss {
            req.rate_limit = Duration::from_secs(31);
        }
        vec![vec![vec![IndexerRequest::new(req)]]]
    }
}

fn error_code(response: &HttpResponse) -> Option<i64> {
    let json: Value = serde_json::from_slice(&response.body).ok()?;
    int(&json, "error_code")
}

fn too_many_requests() -> IndexerError {
    IndexerError::TooManyRequests { retry_after: Duration::from_secs(5 * 60) }
}

#[async_trait]
impl Indexer for Rarbg {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        RATE_LIMIT
    }

    async fn prepare(&self, session: &Session) -> Result<(), IndexerError> {
        if self.current_token().is_none() {
            self.fetch_token(session).await?;
        }
        Ok(())
    }

    fn authorize(&self, request: &mut HttpRequest) {
        let Some(token) = self.current_token() else { return };
        let Ok(mut url) = url::Url::parse(&request.url) else { return };
        if !url.query_pairs().any(|(k, _)| k == "token") {
            return;
        }
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| {
                if k == "token" { (k.into_owned(), token.clone()) } else { (k.into_owned(), v.into_owned()) }
            })
            .collect();
        url.query_pairs_mut().clear().extend_pairs(pairs);
        request.url = url.to_string();
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        if response.status != 200 {
            return false;
        }
        match error_code(response) {
            // An invalid or expired token: a new one is fetched and the request sent again.
            Some(4 | 2) => {
                if let Ok(mut renew) = self.renew_token.lock() {
                    *renew = true;
                }
                true
            }
            // A short rate limit: the request is sent again.
            Some(5) => true,
            _ => false,
        }
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let renew = self.renew_token.lock().map(|mut r| std::mem::replace(&mut *r, false)).unwrap_or(false);
        if renew {
            tracing::debug!("invalid or expired token; fetching a new one from Rarbg");
            self.expire_token();
            self.fetch_token(session).await?;
        } else {
            tracing::debug!("Rarbg temporary rate limit hit; retrying the request");
        }
        Ok(SessionUpdate::default())
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        Ok(match query.kind {
            SearchType::Movie => {
                self.request(query, &query.sanitized_term(), query.full_imdb_id(), query.tmdb_id, None)
            }
            SearchType::Tv => {
                self.request(query, &tv_search_string(query), query.full_imdb_id(), None, query.tvdb_id)
            }
            SearchType::Music | SearchType::Book | SearchType::Search => {
                self.request(query, &query.sanitized_term(), None, None, None)
            }
        })
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        static GUID: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^magnet:\?xt=urn:btih:([a-f0-9]+)").unwrap_or_else(|e| panic!("{e}"))
        });
        match response.status {
            200 => {}
            429 => {
                tracing::warn!("Rarbg API limit reached");
                return Err(IndexerError::TooManyRequests { retry_after: Duration::from_secs(2 * 60) });
            }
            520 => {
                tracing::warn!("Rarbg API error, likely rate limited by origin server");
                return Err(IndexerError::TooManyRequests { retry_after: Duration::from_secs(3 * 60) });
            }
            other => {
                return Err(IndexerError::Status {
                    status: other,
                    message: format!("Indexer API call returned an unexpected status code [{other}]"),
                });
            }
        }
        let json: Value = serde_json::from_slice(&response.body)
            .map_err(|e| IndexerError::Parse(format!("the answer is not JSON: {e}")))?;
        let results = field(&json, "torrent_results").and_then(Value::as_array);
        let rate_limited = int(&json, "rate_limit") == Some(1);
        if let Some(code) = int(&json, "error_code") {
            let reason = format!("{} ({code})", text(&json, "error").unwrap_or_default());
            if matches!(code, 20 | 8 | 9 | 10 | 5 | 13 | 14) {
                if code == 5 || (rate_limited && results.is_none()) {
                    return Err(too_many_requests());
                }
                tracing::debug!(%reason, "no results, or the IMDb or TVDB id is not known to Rarbg");
                return Ok(Vec::new());
            }
            if matches!(code, 4 | 2) {
                self.expire_token();
            }
            return Err(IndexerError::Parse(format!(
                "Indexer API call returned error {code}: {}",
                text(&json, "error").unwrap_or_default()
            )));
        }
        let Some(results) = results else {
            if rate_limited {
                return Err(too_many_requests());
            }
            return Ok(Vec::new());
        };
        let mut releases = Vec::new();
        for torrent in results {
            let download = text(torrent, "download").unwrap_or_default();
            let guid = match GUID.captures(&download) {
                Some(c) => format!("rarbg-{}", &c[1]),
                None => format!("rarbg-{download}"),
            };
            let seeders = int32(torrent, "seeders").unwrap_or(0);
            let mut release = Release {
                guid: Some(guid),
                categories: self
                    .info
                    .categories
                    .from_tracker_desc(&text(torrent, "category").unwrap_or_default()),
                title: text(torrent, "title"),
                size: Some(int(torrent, "size").unwrap_or(0)),
                info_url: text(torrent, "info_page").map(|p| format!("{p}&app_id={}", app_id())),
                publish_date: text(torrent, "pubdate").and_then(|d| json_datetime(&d, now)),
                seeders: Some(seeders),
                peers: Some(int32(torrent, "leechers").unwrap_or(0) + seeders),
                download_volume_factor: Some(0.0),
                upload_volume_factor: Some(1.0),
                ..Release::default()
            };
            if download.starts_with("magnet:") {
                release.magnet_url = Some(download.clone());
                release.info_hash = crate::magnet::info_hash(&download);
            }
            release.download_url = Some(download);
            if let Some(info) = field(torrent, "movie_info") {
                if let Some(tvdb) = int(info, "tvdb") {
                    release.tvdb_id = tvdb;
                }
                if let Some(tvrage) = int(info, "tvrage") {
                    release.tv_rage_id = tvrage;
                }
            }
            releases.push(release);
        }
        Ok(releases)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }
}
