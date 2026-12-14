//! M-Team - TP: a JSON API on the site's `api.` host, reached with an API key, as Prowlarr's
//! `MTeamTp`. Downloads first ask the API for a download token link.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, FixedOffset, NaiveDateTime, TimeZone, Utc};
use mediarr_http::Url;
use serde_json::{Value as Json, json};

use super::common::{self, cat};
use crate::categories::CategoryMap;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session};
use crate::model::{Capabilities, Privacy, Protocol, Release, SearchParam};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const PAGE_SIZE: usize = 100;
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/87.0.4280.88 Safari/537.35";

/// The tracker's adult categories, searched in the API's adult mode.
const ADULT_CATEGORIES: [i64; 15] =
    [410, 424, 437, 431, 429, 430, 426, 432, 436, 440, 425, 433, 411, 412, 413];

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "MTeamTp", info, fields, validate, build }
}

fn categories() -> CategoryMap {
    let mut map = CategoryMap::new();
    for (tracker, id, desc) in [
        ("401", 2030, "Movie(電影)/SD"),
        ("419", 2040, "Movie(電影)/HD"),
        ("420", 2070, "Movie(電影)/DVDiSo"),
        ("421", 2050, "Movie(電影)/Blu-Ray"),
        ("439", 2040, "Movie(電影)/Remux"),
        ("403", 5030, "TV Series(影劇/綜藝)/SD"),
        ("402", 5040, "TV Series(影劇/綜藝)/HD"),
        ("438", 5040, "TV Series(影劇/綜藝)/BD"),
        ("435", 5030, "TV Series(影劇/綜藝)/DVDiSo"),
        ("404", 5080, "紀錄教育"),
        ("434", 3000, "Music(無損)"),
        ("406", 3020, "MV(演唱)"),
        ("423", 4050, "PCGame(PC遊戲)"),
        ("448", 1090, "TvGame(TV遊戲)"),
        ("405", 5070, "Anime(動畫)"),
        ("453", 5070, "Anime(動畫)/BluRay"),
        ("407", 5060, "Sports(運動)"),
        ("427", 7020, "Study/Edu ebook(教育書面)"),
        ("422", 4010, "Software(軟體)"),
        ("442", 3030, "Study/Edu audio(教育音檔)"),
        ("451", 2020, "教育影片"),
        ("409", 8000, "Misc(其他)"),
        ("410", 6000, "AV(有碼)/HD Censored"),
        ("424", 6080, "AV(有碼)/SD Censored"),
        ("437", 6010, "AV(有碼)/DVDiSo Censored"),
        ("431", 6000, "AV(有碼)/Blu-Ray Censored"),
        ("429", 6000, "AV(無碼)/HD Uncensored"),
        ("430", 6080, "AV(無碼)/SD Uncensored"),
        ("426", 6010, "AV(無碼)/DVDiSo Uncensored"),
        ("432", 6000, "AV(無碼)/Blu-Ray Uncensored"),
        ("436", 6000, "AV(網站)/0Day"),
        ("440", 6000, "AV(Gay)/HD"),
        ("425", 6000, "IV(寫真影集)/Video Collection"),
        ("433", 6060, "IV(寫真圖集)/Picture Collection"),
        ("411", 6000, "H-Game(遊戲)"),
        ("412", 6000, "H-Anime(動畫)"),
        ("413", 6000, "H-Comic(漫畫)"),
    ] {
        map.add(tracker, cat(id), Some(desc));
    }
    map
}

fn info() -> IndexerInfo {
    use SearchParam as P;
    let categories = categories();
    let capabilities = Capabilities {
        search: vec![P::Q],
        tv_search: vec![P::Q, P::Season, P::Ep, P::ImdbId],
        movie_search: vec![P::Q, P::ImdbId],
        music_search: vec![P::Q],
        book_search: vec![P::Q],
        categories: categories.tree(false),
        ..Capabilities::default()
    };
    IndexerInfo {
        name: "M-Team - TP".into(),
        description: "M-Team TP (MTTP) is a CHINESE Private Torrent Tracker for HD MOVIES / TV / 3X".into(),
        language: "zh-CN".into(),
        protocol: Protocol::Torrent,
        privacy: Privacy::Private,
        links: vec![
            "https://kp.m-team.cc/".into(),
            "https://tp.m-team.cc/".into(),
            "https://pt.m-team.cc/".into(),
        ],
        legacy_links: Vec::new(),
        capabilities,
        categories,
        supports_rss: true,
        supports_search: true,
        supports_pagination: false,
        supports_redirect: false,
    }
}

fn fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("apiKey", "API Key", "textbox", json!(""))
            .help("API Key from the Site (Found in User Control Panel => Laboratory)")
            .secret(),
        SchemaField::new("freeleechOnly", "Freeleech Only", "checkbox", json!(false))
            .help("Search freeleech releases only"),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("apiKey", "API Key")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    let api_url = api_url(&settings.base_url);
    Ok(Arc::new(MTeamTp {
        info: info(),
        api_key: settings.text("apiKey"),
        freeleech_only: settings.bool("freeleechOnly"),
        api_url,
        base_url: settings.base_url,
    }))
}

/// The API's address: the site's host with its first label replaced by `api`.
fn api_url(base_url: &str) -> String {
    let rest = base_url.find('.').map_or(base_url, |i| &base_url[i + 1..]);
    format!("https://api.{rest}")
}

/// Which of the API's search modes a request uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Adult,
}

/// M-Team - TP.
#[derive(Debug)]
pub struct MTeamTp {
    info: IndexerInfo,
    base_url: String,
    api_url: String,
    api_key: String,
    freeleech_only: bool,
}

impl MTeamTp {
    fn api(&self, path: &str) -> String {
        format!("{}/{}", self.api_url.trim_end_matches('/'), path.trim_start_matches('/'))
    }

    /// The requests of one mode: none when the categories asked for have nothing in it.
    fn paged(
        &self,
        mode: Mode,
        query: &SearchQuery,
        term: &str,
        imdb_id: Option<String>,
    ) -> Vec<IndexerRequest> {
        let mut mapped: Vec<i64> = Vec::new();
        for id in self
            .info
            .categories
            .to_tracker(&query.categories, false)
            .iter()
            .filter_map(|c| c.parse::<i64>().ok())
        {
            if !mapped.contains(&id) {
                mapped.push(id);
            }
        }
        let adult: Vec<i64> = mapped.iter().copied().filter(|c| ADULT_CATEGORIES.contains(c)).collect();
        let normal: Vec<i64> = mapped.iter().copied().filter(|c| !adult.contains(c)).collect();
        match mode {
            Mode::Adult if !adult.is_empty() => vec![self.request(mode, &adult, term, imdb_id)],
            Mode::Normal if mapped.is_empty() || !normal.is_empty() => {
                vec![self.request(mode, &normal, term, imdb_id)]
            }
            _ => Vec::new(),
        }
    }

    fn request(&self, mode: Mode, categories: &[i64], term: &str, imdb_id: Option<String>) -> IndexerRequest {
        let mut body = serde_json::Map::new();
        body.insert("mode".into(), json!(if mode == Mode::Adult { "adult" } else { "normal" }));
        body.insert("categories".into(), json!(categories.iter().map(i64::to_string).collect::<Vec<_>>()));
        if self.freeleech_only {
            body.insert("discount".into(), json!("FREE"));
        }
        if let Some(imdb) = imdb_id.filter(|i| !i.trim().is_empty()) {
            body.insert("imdb".into(), json!(imdb.trim()));
        }
        if !term.trim().is_empty() {
            body.insert("keyword".into(), json!(term.trim()));
        }
        body.insert("pageNumber".into(), json!(1));
        body.insert("pageSize".into(), json!(PAGE_SIZE));
        let http = HttpRequest::post(self.api("/api/torrent/search"))
            .header("x-api-key", &self.api_key)
            .header("Accept", "application/json")
            .header("User-Agent", USER_AGENT)
            .body("application/json", Json::Object(body).to_string().into_bytes());
        IndexerRequest::new(http)
    }

    fn release(&self, torrent: &Json) -> Result<Release, IndexerError> {
        let number = |value: &Json, name: &str| -> Result<i64, IndexerError> {
            common::int(value, name)
                .ok_or_else(|| IndexerError::Parse(format!("the torrent's {name} is not a number")))
        };
        let small =
            |n: i64| i32::try_from(n).map_err(|_| IndexerError::Parse(format!("{n} is out of range")));
        let id = number(torrent, "id")?;
        let status = common::field(torrent, "status")
            .ok_or_else(|| IndexerError::Parse("the torrent has no status".into()))?;
        let seeders = small(number(status, "seeders")?)?;
        let leechers = small(number(status, "leechers")?)?;
        let discount = common::text(status, "discount").unwrap_or_default().to_uppercase();
        let info_url = format!("{}/detail/{id}", self.base_url.trim_end_matches('/'));
        let mut release = Release {
            guid: Some(info_url.clone()),
            title: Some(parse_util::normalize_multi_spaces(
                &common::text(torrent, "name").unwrap_or_default(),
            )),
            info_url: Some(info_url),
            download_url: Some(format!("{}?id={id}", self.api("/api/torrent/genDlToken"))),
            categories: self
                .info
                .categories
                .from_tracker(&common::text(torrent, "category").unwrap_or_default()),
            description: common::text(torrent, "smallDescr"),
            files: Some(small(number(torrent, "numfiles")?)?),
            size: Some(number(torrent, "size")?),
            grabs: Some(small(number(status, "timesCompleted")?)?),
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            download_volume_factor: Some(match discount.as_str() {
                "FREE" | "_2X_FREE" => 0.0,
                "PERCENT_50" | "_2X_PERCENT_50" => 0.5,
                "PERCENT_70" => 0.3,
                _ => 1.0,
            }),
            upload_volume_factor: Some(match discount.as_str() {
                "_2X_FREE" | "_2X_PERCENT_50" => 2.0,
                _ => 1.0,
            }),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(172_800),
            ..Release::default()
        };
        // Times are the site's, in China Standard Time.
        if let Some(created) = common::text(status, "createdDate")
            && let Ok(naive) = NaiveDateTime::parse_from_str(created.trim(), "%Y-%m-%d %H:%M:%S")
            && let Some(offset) = FixedOffset::east_opt(8 * 3600)
            && let Some(local) = offset.from_local_datetime(&naive).single()
        {
            release.publish_date = Some(local.with_timezone(&Utc));
        }
        Ok(release)
    }
}

#[async_trait]
impl Indexer for MTeamTp {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn page_size(&self) -> usize {
        PAGE_SIZE
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        if !common::kind_supported(&self.info.capabilities, query.kind) {
            return Ok(Vec::new());
        }
        let term = query.sanitized_term();
        let tier = match query.kind {
            SearchType::Movie => vec![self.paged(Mode::Normal, query, &term, query.full_imdb_id())],
            SearchType::Tv => {
                let tv_term = format!("{term} {}", query.episode_search_string()).trim().to_string();
                vec![self.paged(Mode::Normal, query, &tv_term, query.full_imdb_id())]
            }
            SearchType::Music | SearchType::Book => vec![self.paged(Mode::Normal, query, &term, None)],
            SearchType::Search => vec![
                self.paged(Mode::Normal, query, &term, None),
                self.paged(Mode::Adult, query, &term, None),
            ],
        };
        Ok(vec![tier])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status != 200 {
            return Err(common::unexpected_status(response));
        }
        common::require_json(response)?;
        let body: Json = serde_json::from_slice(&response.body).map_err(|_| {
            IndexerError::Parse("Invalid response received from M-Team, not a valid JSON".into())
        })?;
        let Some(torrents) =
            common::field(&body, "data").and_then(|d| common::field(d, "data")).and_then(Json::as_array)
        else {
            if let Some(message) = common::text(&body, "message")
                .filter(|m| !m.trim().is_empty() && m.to_uppercase() != "SUCCESS")
            {
                return Err(IndexerError::Parse(format!(
                    "Invalid response received from M-Team. Response from API: {message}"
                )));
            }
            return Ok(Vec::new());
        };
        let mut releases = torrents.iter().map(|t| self.release(t)).collect::<Result<Vec<_>, _>>()?;
        common::newest_first(&mut releases);
        Ok(releases)
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }

    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        let mut token_request = HttpRequest::post(link.as_str())
            .header("x-api-key", &self.api_key)
            .header("Accept", "application/json")
            .header("User-Agent", USER_AGENT);
        token_request.rate_limit = self.rate_limit();
        token_request.timeout = Some(session.timeout);
        let response = session.http.send(&token_request).await?;
        let body: Json = serde_json::from_slice(&response.body).map_err(|_| {
            IndexerError::Download("Invalid response received from M-Team, not a valid JSON".into())
        })?;
        let location = common::text(&body, "data")
            .filter(|d| !d.trim().is_empty())
            .ok_or_else(|| IndexerError::Download(format!("Unable to find download link for: {link}")))?;
        let mut request = HttpRequest::get(location).header("User-Agent", USER_AGENT);
        request.follow_redirects = true;
        Ok(request)
    }
}
