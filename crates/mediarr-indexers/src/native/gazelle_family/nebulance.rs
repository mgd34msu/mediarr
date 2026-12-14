//! Nebulance (NBL): a ratioless TV tracker on a Gazelle code base, searched through its JSON
//! API with an API key; its releases' categories come from the quality in their names.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use mediarr_http::Url;
use regex::Regex;
use serde_json::Value as Json;

use crate::categories::Category;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session};
use crate::model::{Release, SearchParam as P};
use crate::native::NativeSettings;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

use super::util::{
    Params, api_key_field, cat, category_map, int, long, member, parse_time, present, private_info,
    set_categories, text,
};

/// How Nebulance presents itself.
pub(super) fn info() -> IndexerInfo {
    let mut info = private_info(
        "Nebulance",
        "Nebulance (NBL) is a ratioless Private Torrent Tracker for TV",
        &["https://nebulance.io/"],
    );
    info.supports_redirect = true;
    info.supports_pagination = true;
    info.capabilities.tv_search = vec![P::Q, P::Season, P::Ep, P::ImdbId, P::TvMazeId];
    info.capabilities.supports_raw_search = true;
    set_categories(
        &mut info,
        category_map(&[("1", 5000, None), ("2", 5030, None), ("3", 5040, None), ("4", 5045, None)]),
    );
    info
}

/// The settings of Nebulance.
pub(super) fn fields() -> Vec<SchemaField> {
    vec![api_key_field(
        "apiKey",
        "API Key from User Settings > Api Keys. Key must have List and Download permissions",
    )]
}

/// Builds the Nebulance indexer.
pub(super) fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Nebulance { info: info(), settings }))
}

/// Nebulance.
pub(super) struct Nebulance {
    info: IndexerInfo,
    settings: NativeSettings,
}

impl std::fmt::Debug for Nebulance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Nebulance").field("url", &self.settings.base_url).finish_non_exhaustive()
    }
}

/// Whether a parameter is set to something.
fn has(params: &Params, key: &str) -> bool {
    params.get(key).is_some_and(|v| !v.trim().is_empty())
}

/// Whether a parameter is set to one or two characters, which the API refuses.
fn too_short(params: &Params, key: &str) -> bool {
    params.get(key).is_some_and(|v| (1..3).contains(&v.chars().count()))
}

/// The air date of a daily show's episode: season `2024`, episode `01/31`.
fn air_date(season: i32, episode: &str) -> Option<NaiveDate> {
    let (month, day) = episode.split_once('/')?;
    if !(1000..=9999).contains(&season) || month.len() != 2 || day.len() != 2 {
        return None;
    }
    NaiveDate::from_ymd_opt(season, month.parse().ok()?, day.parse().ok()?)
}

impl Nebulance {
    fn tv_parameters(query: &SearchQuery) -> Option<Params> {
        let mut params = Params::new(&[("action", "search"), ("age", ">0")]);
        if let Some(id) = query.tvmaze_id.filter(|i| *i > 0) {
            params.set("tvmaze", id.to_string());
        } else if query.imdb_id.as_deref().is_some_and(|i| !i.trim().is_empty())
            && let Some(imdb) = query.full_imdb_id()
        {
            params.set("imdb", imdb);
        }
        let term = query.sanitized_term().trim().to_string();
        if !term.is_empty() {
            params.set("release", term.clone());
        }
        let episode = query.episode.as_deref().filter(|e| !e.trim().is_empty());
        match (query.season, episode) {
            (Some(season), Some(episode)) if air_date(season, episode).is_some() => {
                if !term.is_empty() {
                    params.set("name", term);
                }
                if let Some(date) = air_date(season, episode) {
                    params.set("release", date.format("%Y.%m.%d").to_string());
                }
            }
            _ => {
                if let Some(season) = query.season {
                    params.set("season", season.to_string());
                }
                if let Some(number) = episode.and_then(|e| e.trim().parse::<i32>().ok()) {
                    params.set("episode", number.to_string());
                }
            }
        }
        if (has(&params, "season") || has(&params, "episode"))
            && !has(&params, "name")
            && !has(&params, "release")
            && !has(&params, "tvmaze")
            && !has(&params, "imdb")
        {
            tracing::warn!(
                "NBL API does not support season calls without name, series, id, imdb, tvmaze, or time keys."
            );
            return None;
        }
        if too_short(&params, "name") || too_short(&params, "release") {
            tracing::warn!("NBL API does not support release calls that are 2 characters or fewer.");
            return None;
        }
        Some(params)
    }

    fn basic_parameters(query: &SearchQuery) -> Option<Params> {
        let mut params = Params::new(&[("action", "search"), ("age", ">0")]);
        let term = query.sanitized_term().trim().to_string();
        if !term.is_empty() {
            params.set("release", term);
        }
        if too_short(&params, "release") {
            tracing::debug!("NBL API does not support release calls that are 2 characters or fewer.");
            return None;
        }
        Some(params)
    }

    fn paged_request(&self, mut params: Params, query: &SearchQuery) -> IndexerRequest {
        params.set("api_key", self.settings.text("apiKey"));
        params.set("per_page", query.limit.unwrap_or(100).to_string());
        if let (Some(limit), Some(offset)) = (query.limit.filter(|l| *l > 0), query.offset.filter(|o| *o > 0))
        {
            params.set("page", (offset / limit).to_string());
        }
        let url = format!("{}api.php?{}", self.settings.base_url, params.query());
        IndexerRequest::new(HttpRequest::get(url).header("Accept", "application/json"))
    }

    fn parse_item(&self, row: &Json, now: DateTime<Utc>) -> Release {
        let details = format!(
            "{}torrents.php?id={}",
            self.settings.base_url,
            text(row, "group_id").unwrap_or_default()
        );
        let release_name = present(row, "rls_name");
        let title = release_name.clone().or_else(|| text(row, "group_name")).unwrap_or_default();
        let seeders = int(row, "seed").unwrap_or(0);
        let season_pack = text(row, "cat").is_some_and(|c| c.eq_ignore_ascii_case("season"));
        let scene = member(row, "tags")
            .and_then(Json::as_array)
            .map(|tags| tags.iter().filter_map(Json::as_str).any(|t| t.eq_ignore_ascii_case("scene")));
        let published = text(row, "rls_utc")
            .and_then(|d| parse_time(&d, 0).or_else(|| crate::dates::from_unknown(&d, now).ok()));
        Release {
            guid: Some(details.clone()),
            info_url: Some(details),
            download_url: text(row, "download"),
            title: Some(title.trim().to_string()),
            categories: vec![tv_category_from_quality(release_name.as_deref().unwrap_or(&title))],
            size: long(row, "size"),
            files: Some(
                member(row, "file_list")
                    .and_then(Json::as_array)
                    .map_or(0, |l| i32::try_from(l.len()).unwrap_or(i32::MAX)),
            ),
            publish_date: published,
            grabs: int(row, "snatch"),
            seeders: Some(seeders),
            peers: Some(seeders + int(row, "leech").unwrap_or(0)),
            scene,
            // Ratioless: nothing counts against the account, seeding time does.
            minimum_ratio: Some(0.0),
            minimum_seed_time: Some(if season_pack { 432_000 } else { 86_400 }),
            download_volume_factor: Some(0.0),
            upload_volume_factor: Some(1.0),
            imdb_id: text(row, "imdb_id")
                .and_then(|i| crate::parse_util::imdb_id(Some(i.trim())))
                .map_or(0, i64::from),
            tv_maze_id: long(row, "tvmaze_id").filter(|i| *i > 0).unwrap_or(0),
            ..Release::default()
        }
    }
}

#[async_trait]
impl Indexer for Nebulance {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let params = match query.kind {
            SearchType::Tv => Self::tv_parameters(query),
            SearchType::Search => Self::basic_parameters(query),
            SearchType::Movie | SearchType::Music | SearchType::Book => None,
        };
        Ok(params.map(|p| vec![vec![vec![self.paged_request(p, query)]]]).unwrap_or_default())
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status != 200 {
            return Err(IndexerError::Status {
                status: response.status,
                message: format!(
                    "Unexpected response status '{}' code from indexer request. Check the logs for more information.",
                    response.status
                ),
            });
        }
        let document: Json = match serde_json::from_slice(&response.body) {
            Ok(d) => d,
            Err(e) => {
                return Err(IndexerError::Parse(format!("Unexpected response from indexer request: {e}")));
            }
        };
        if !document.is_object() {
            return Err(IndexerError::Parse(
                "Unexpected response from indexer request: the answer is not a JSON object".into(),
            ));
        }
        if let Some(error) = member(&document, "error") {
            let message = text(error, "message").unwrap_or_default();
            return Err(IndexerError::Status {
                status: response.status,
                message: format!("Indexer API call returned an error [{message}]"),
            });
        }
        let total = long(&document, "total_results").unwrap_or(0);
        let Some(items) =
            member(&document, "items").and_then(Json::as_array).filter(|i| total != 0 && !i.is_empty())
        else {
            return Ok(Vec::new());
        };
        Ok(items.iter().map(|row| self.parse_item(row, now)).collect())
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }

    /// Downloads go without cookies, which would lead to the login page.
    async fn download_request(&self, _session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        Ok(HttpRequest::get(link.as_str()))
    }
}

fn source_regex() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix)\b(?:
                (?P<bluray>BluRay|Blu-Ray|HDDVD|BD)|
                (?P<webdl>WEB[-_.\ ]DL|WEBDL|WebRip|iTunesHD|WebHD)|
                (?P<hdtv>HDTV)|
                (?P<bdrip>BDRip)|
                (?P<brrip>BRRip)|
                (?P<dvd>DVD|DVDRip|NTSC|PAL|xvidvd)|
                (?P<dsr>WS[-_.\ ]DSR|DSR)|
                (?P<pdtv>PDTV)|
                (?P<sdtv>SDTV)|
                (?P<tvrip>TVRip)
            )\b",
        )
        .unwrap_or_else(|e| panic!("{e}"))
    });
    &RE
}

fn raw_hd_regex() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?P<rawhd>TrollHD|RawHD|1080i[-_. ]HDTV|Raw[-_. ]HD|MPEG[-_. ]?2)\b")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    &RE
}

fn resolution_regex() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:(?P<q480p>480p|640x480|848x480)|(?P<q576p>576p)|(?P<q720p>720p|1280x720)|(?P<q1080p>1080p|1920x1080)|(?P<q2160p>2160p))\b")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    &RE
}

fn codec_regex() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:(?P<x264>x264)|(?P<h264>h264)|(?P<xvidhd>XvidHD)|(?P<xvid>Xvid)|(?P<divx>divx))\b",
        )
        .unwrap_or_else(|e| panic!("{e}"))
    });
    &RE
}

fn high_def_pdtv_regex() -> &'static Regex {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)hr[-_. ]ws").unwrap_or_else(|e| panic!("{e}")));
    &RE
}

/// The TV category of a release by the source and resolution in its name, as Prowlarr's
/// `TvCategoryFromQualityParser` reads them.
fn tv_category_from_quality(name: &str) -> Category {
    let normalized = name.trim().replace('_', " ").trim().to_lowercase();
    let source = source_regex().captures(&normalized);
    let resolution = resolution_regex().captures(&normalized);
    let codec = codec_regex().captures(&normalized);
    let src = |g: &str| source.as_ref().is_some_and(|c| c.name(g).is_some());
    let res = |g: &str| resolution.as_ref().is_some_and(|c| c.name(g).is_some());
    let codec_is = |g: &str| codec.as_ref().is_some_and(|c| c.name(g).is_some());

    if src("webdl") {
        if res("q2160p") {
            return cat(5045);
        }
        if res("q1080p") || res("q720p") {
            return cat(5040);
        }
        if res("q480p") {
            return cat(5030);
        }
    }
    if src("hdtv") {
        if res("q2160p") {
            return cat(5045);
        }
        return if res("q1080p") || res("q720p") { cat(5040) } else { cat(5030) };
    }
    if src("bluray") || src("bdrip") || src("brrip") {
        if codec_is("xvid") || codec_is("divx") {
            return cat(5030);
        }
        if res("q2160p") {
            return cat(5045);
        }
        if res("q1080p") || res("q720p") {
            return cat(5040);
        }
        if res("q480p") || res("q576p") {
            return cat(5030);
        }
    }
    if src("dvd") {
        return cat(5030);
    }
    if src("pdtv") || src("sdtv") || src("dsr") || src("tvrip") {
        return if high_def_pdtv_regex().is_match(&normalized) { cat(5040) } else { cat(5030) };
    }
    if raw_hd_regex().is_match(&normalized) {
        return cat(5040);
    }
    cat(5000)
}
