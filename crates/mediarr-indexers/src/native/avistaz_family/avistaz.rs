//! The AvistaZ network (AnimeZ, AvistaZ, CinemaZ, ExoticaZ, PrivateHD): one JSON API behind a
//! bearer token got by logging in with username, password and PID, as Prowlarr's `AvistazBase`.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mediarr_http::Url;
use serde_json::{Value as Json, json};

use super::common::{self, Token, cat, push};
use crate::categories::CategoryMap;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Capabilities, Privacy, Protocol, Release, SearchParam};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const PAGE_SIZE: u32 = 50;
const HD_RESOLUTIONS: [&str; 3] = ["1080p", "1080i", "720p"];

/// The sites of the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Site {
    AnimeZ,
    AvistaZ,
    CinemaZ,
    ExoticaZ,
    PrivateHD,
}

impl Site {
    fn implementation(self) -> &'static str {
        match self {
            Site::AnimeZ => "AnimeZ",
            Site::AvistaZ => "AvistaZ",
            Site::CinemaZ => "CinemaZ",
            Site::ExoticaZ => "ExoticaZ",
            Site::PrivateHD => "PrivateHD",
        }
    }

    fn link(self) -> &'static str {
        match self {
            Site::AnimeZ => "https://animez.to/",
            Site::AvistaZ => "https://avistaz.to/",
            Site::CinemaZ => "https://cinemaz.to/",
            Site::ExoticaZ => "https://exoticaz.to/",
            Site::PrivateHD => "https://privatehd.to/",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Site::AnimeZ => "AnimeZ (ex-AnimeTorrents) is a Private Torrent Tracker for ANIME / MANGA",
            Site::AvistaZ => "Aka AsiaTorrents",
            Site::CinemaZ => {
                "CinemaZ (EuTorrents) is a Private Torrent Tracker for FOREIGN NON-ASIAN MOVIES."
            }
            Site::ExoticaZ => "ExoticaZ (YourExotic) is a Private Torrent Tracker for 3X",
            Site::PrivateHD => {
                "PrivateHD (PHD) is a Private Torrent Tracker for HD MOVIES / TV and the sister-site of AvistaZ, CinemaZ, ExoticaZ, and AnimeZ"
            }
        }
    }

    fn categories(self) -> CategoryMap {
        let mut map = CategoryMap::new();
        match self {
            Site::AnimeZ => {
                for (tracker, id, desc) in [
                    ("TV", 5070, "Anime > TV"),
                    ("TV_SHORT", 5070, "Anime > TV Short"),
                    ("MOVIE", 2000, "Anime > Movie"),
                    ("SPECIAL", 5070, "Anime > Special"),
                    ("OVA", 5070, "Anime > OVA"),
                    ("ONA", 5070, "Anime > ONA"),
                    ("MUSIC", 5070, "Anime > Music"),
                    ("MANGA", 7030, "Manga > Manga"),
                    ("NOVEL", 7060, "Manga > Novel"),
                    ("ONE_SHOT", 7060, "Manga > One-Shot"),
                ] {
                    map.add(tracker, cat(id), Some(desc));
                }
            }
            Site::ExoticaZ => {
                for (tracker, id, desc) in [
                    ("1", 6040, "Video Clip"),
                    ("2", 6050, "Video Pack"),
                    ("3", 6050, "Siterip Pack"),
                    ("4", 6050, "Pornstar Pack"),
                    ("5", 6010, "DVD"),
                    ("6", 6040, "BluRay"),
                    ("7", 6060, "Photo Pack"),
                    ("8", 6060, "Books & Magazines"),
                ] {
                    map.add(tracker, cat(id), Some(desc));
                }
            }
            Site::AvistaZ | Site::CinemaZ | Site::PrivateHD => {
                for id in [2000, 2045, 2040, 2030] {
                    map.add("1", cat(id), None);
                }
                for id in [5000, 5045, 5040, 5030] {
                    map.add("2", cat(id), None);
                }
            }
        }
        map
    }

    fn capabilities(self, map: &CategoryMap) -> Capabilities {
        use SearchParam as P;
        let (tv, movie, book) = match self {
            Site::AnimeZ => (vec![P::Q, P::Season, P::Ep], vec![P::Q], vec![P::Q]),
            Site::AvistaZ | Site::PrivateHD => (
                vec![P::Q, P::Season, P::Ep, P::ImdbId, P::TvdbId, P::Genre],
                vec![P::Q, P::ImdbId, P::TmdbId, P::Genre],
                Vec::new(),
            ),
            Site::CinemaZ => (
                vec![P::Q, P::Season, P::Ep, P::ImdbId, P::Genre],
                vec![P::Q, P::ImdbId, P::Genre],
                Vec::new(),
            ),
            Site::ExoticaZ => (Vec::new(), Vec::new(), Vec::new()),
        };
        Capabilities {
            limits_max: Some(PAGE_SIZE),
            limits_default: Some(PAGE_SIZE),
            search: vec![P::Q],
            tv_search: tv,
            movie_search: movie,
            book_search: book,
            categories: map.tree(false),
            ..Capabilities::default()
        }
    }

    fn info(self) -> IndexerInfo {
        let categories = self.categories();
        IndexerInfo {
            name: self.implementation().to_string(),
            description: self.description().to_string(),
            language: "en-US".into(),
            protocol: Protocol::Torrent,
            privacy: Privacy::Private,
            links: vec![self.link().to_string()],
            legacy_links: Vec::new(),
            capabilities: self.capabilities(&categories),
            categories,
            supports_rss: true,
            supports_search: true,
            supports_pagination: false,
            supports_redirect: false,
        }
    }

    fn definition(
        self,
        info: fn() -> IndexerInfo,
        build: fn(NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError>,
    ) -> NativeDefinition {
        NativeDefinition { implementation: self.implementation(), info, fields, validate, build }
    }
}

/// The definitions of the network's sites.
pub(super) fn definitions() -> Vec<NativeDefinition> {
    vec![
        Site::AnimeZ.definition(|| Site::AnimeZ.info(), |s| Avistaz::build(Site::AnimeZ, s)),
        Site::AvistaZ.definition(|| Site::AvistaZ.info(), |s| Avistaz::build(Site::AvistaZ, s)),
        Site::CinemaZ.definition(|| Site::CinemaZ.info(), |s| Avistaz::build(Site::CinemaZ, s)),
        Site::ExoticaZ.definition(|| Site::ExoticaZ.info(), |s| Avistaz::build(Site::ExoticaZ, s)),
        Site::PrivateHD.definition(|| Site::PrivateHD.info(), |s| Avistaz::build(Site::PrivateHD, s)),
    ]
}

fn fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("username", "Username", "textbox", json!(""))
            .help("Site Username. Only member rank and above can use the API on this indexer."),
        SchemaField::new("password", "Password", "password", json!("")).help("Site Password").secret(),
        SchemaField::new("pid", "PID", "password", json!(""))
            .help("PID from My Account or My Profile page")
            .secret(),
        SchemaField::new("freeleechOnly", "Freeleech Only", "checkbox", json!(false))
            .help("Search freeleech releases only"),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("username", "Username"), ("password", "Password"), ("pid", "PID")])
}

/// A site of the AvistaZ network.
#[derive(Debug)]
pub struct Avistaz {
    site: Site,
    info: IndexerInfo,
    base_url: String,
    username: String,
    password: String,
    pid: String,
    freeleech_only: bool,
    token: Token,
}

impl Avistaz {
    fn build(site: Site, settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
        Ok(Arc::new(Self {
            site,
            info: site.info(),
            username: settings.text("username"),
            password: settings.text("password"),
            pid: settings.text("pid"),
            freeleech_only: settings.bool("freeleechOnly"),
            base_url: settings.base_url,
            token: Token::default(),
        }))
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.token.get().unwrap_or_default())
    }

    /// Asks the API for a token with the account's username, password and PID.
    async fn fetch_token(&self, session: &Session) -> Result<String, IndexerError> {
        let pairs = vec![
            ("username".to_string(), self.username.clone()),
            ("password".to_string(), self.password.clone()),
            ("pid".to_string(), self.pid.trim().to_string()),
        ];
        let mut request = HttpRequest::post(format!("{}api/v1/jackett/auth", self.base_url))
            .header("Accept", "application/json")
            .form(&pairs, encoding_rs::UTF_8);
        request.rate_limit = self.rate_limit();
        request.timeout = Some(session.timeout);
        let response = session.http.send(&request).await?;
        if matches!(response.status, 401 | 422) {
            return Err(IndexerError::Auth(error_message(&response)));
        }
        if !response.is_success() {
            return Err(IndexerError::Status {
                status: response.status,
                message: "Unable to connect to indexer".into(),
            });
        }
        let body: Json = serde_json::from_slice(&response.body).map_err(|_| {
            IndexerError::Parse("Invalid response from AvistaZ, the response is not valid JSON".into())
        })?;
        common::text(&body, "token")
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| IndexerError::Auth("AvistaZ did not hand out a token".into()))
    }

    /// The parameters every search starts with.
    fn basic_parameters(&self, query: &SearchQuery, genre: Option<&str>) -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        let mapped = self.info.categories.to_tracker(&query.categories, false);
        if self.site == Site::AnimeZ {
            push(&mut pairs, "limit", common::limit_of(query, PAGE_SIZE).to_string());
            for category in &mapped {
                push(&mut pairs, "format[]", category.clone());
            }
            if let Some(page) = common::page_of(query) {
                push(&mut pairs, "page", page.to_string());
            }
            if self.freeleech_only {
                push(&mut pairs, "freeleech", "1");
            }
            return pairs;
        }
        push(&mut pairs, "in", "1");
        push(&mut pairs, "type", if mapped.len() == 1 { mapped[0].clone() } else { "0".to_string() });
        push(&mut pairs, "limit", common::limit_of(query, PAGE_SIZE).to_string());
        if let Some(page) = common::page_of(query) {
            push(&mut pairs, "page", page.to_string());
        }
        if self.freeleech_only {
            push(&mut pairs, "discount[]", "1");
        }
        if let Some(genre) = genre.filter(|g| !g.trim().is_empty()) {
            push(&mut pairs, "tags", genre);
        }
        // A resolution filter narrows the search when only some resolutions are asked for.
        let cats = &query.categories;
        let has = |ids: &[u32]| ids.iter().any(|id| cats.contains(id));
        if !has(&[2000, 5000, 3000]) {
            if has(&[2045, 5045]) {
                push(&mut pairs, "video_quality[]", "6");
            }
            if has(&[2040, 5040]) {
                push(&mut pairs, "video_quality[]", "2");
                push(&mut pairs, "video_quality[]", "7");
                push(&mut pairs, "video_quality[]", "3");
            }
            if has(&[2030, 5030]) {
                push(&mut pairs, "video_quality[]", "1");
            }
        }
        pairs
    }

    /// The season and episode as the site names them; AvistaZ has episodes without a season.
    fn episode_term(&self, query: &SearchQuery) -> String {
        let episode = query.episode.as_deref().unwrap_or("");
        if self.site == Site::AvistaZ && query.season.is_none_or(|s| s == 0) && !episode.trim().is_empty() {
            return format!("E{episode}");
        }
        query.episode_search_string()
    }

    fn request(&self, pairs: &[(String, String)]) -> IndexerRequest {
        let url = format!("{}api/v1/jackett/torrents?{}", self.base_url, common::query_string(pairs));
        IndexerRequest::new(HttpRequest::get(url).header("Accept", "application/json"))
    }

    fn categories_of(&self, row: &Json) -> Result<Vec<crate::categories::Category>, IndexerError> {
        match self.site {
            Site::AnimeZ => {
                Ok(self.info.categories.from_tracker(&common::text(row, "format").unwrap_or_default()))
            }
            Site::ExoticaZ => Ok(common::field(row, "category")
                .and_then(Json::as_object)
                .map(|o| o.keys().flat_map(|k| self.info.categories.from_tracker(k)).collect())
                .unwrap_or_default()),
            _ => {
                let quality = common::text(row, "video_quality").unwrap_or_default();
                let kind = common::text(row, "type").unwrap_or_default();
                let hd = HD_RESOLUTIONS.contains(&quality.as_str());
                let uhd = quality == "2160p";
                let id = match kind.to_uppercase().as_str() {
                    "MOVIE" if hd => 2040,
                    "MOVIE" if uhd => 2045,
                    "MOVIE" => 2030,
                    "TV-SHOW" if hd => 5040,
                    "TV-SHOW" if uhd => 5045,
                    "TV-SHOW" => 5030,
                    "MUSIC" => 3000,
                    _ => {
                        return Err(IndexerError::Parse(format!(
                            "Error parsing Avistaz category type \"{kind}\""
                        )));
                    }
                };
                Ok(vec![cat(id)])
            }
        }
    }

    fn title_of(&self, row: &Json) -> Option<String> {
        let file_name = common::text(row, "file_name");
        if self.site == Site::AnimeZ {
            return common::text(row, "release_title").filter(|t| !t.trim().is_empty()).or(file_name);
        }
        file_name
    }

    fn release(&self, row: &Json, now: DateTime<Utc>) -> Result<Release, IndexerError> {
        let details = common::text(row, "url");
        let seed = common::int32(row, "seed");
        let leech = common::int32(row, "leech");
        let size = common::int(row, "file_size");
        let created = common::text(row, "created_at_iso").unwrap_or_default();
        let publish_date = common::parse_date(&created, now)
            .ok_or_else(|| IndexerError::Parse(format!("the release date {created:?} could not be read")))?;
        let languages = |name: &str| -> Vec<String> {
            common::field(row, name)
                .and_then(Json::as_array)
                .map(|list| list.iter().filter_map(|l| common::text(l, "language")).collect())
                .unwrap_or_default()
        };
        let mut release = Release {
            guid: details.clone(),
            info_url: details,
            title: self.title_of(row),
            download_url: common::text(row, "download"),
            categories: self.categories_of(row)?,
            info_hash: common::text(row, "info_hash"),
            size,
            files: common::int32(row, "file_count"),
            grabs: common::int32(row, "completed"),
            seeders: seed,
            peers: leech.zip(seed).map(|(l, s)| l + s),
            publish_date: Some(publish_date),
            download_volume_factor: common::float(row, "download_multiply"),
            upload_volume_factor: common::float(row, "upload_multiply"),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(259_200),
            languages: languages("audio"),
            subs: languages("subtitle"),
            ..Release::default()
        };
        if let Some(size) = size.filter(|s| *s > 0) {
            let gigabytes = size as f64 / 1024f64.powi(3);
            release.minimum_seed_time = Some(if gigabytes > 50.0 {
                ((100.0 * gigabytes.ln()) - 219.2023) as i64 * 3600
            } else {
                259_200 + (gigabytes * 7200.0) as i64
            });
        }
        if let Some(ids) = common::field(row, "movie_tv") {
            release.imdb_id = parse_util::imdb_id(common::text(ids, "imdb").as_deref()).map_or(0, i64::from);
            release.tmdb_id =
                common::text(ids, "tmdb").and_then(|t| parse_util::coerce_int(&t)).map_or(0, i64::from);
            release.tvdb_id =
                common::text(ids, "tvdb").and_then(|t| parse_util::coerce_int(&t)).map_or(0, i64::from);
        }
        Ok(release)
    }
}

/// The message of an error answer, or a general one.
fn error_message(response: &HttpResponse) -> String {
    serde_json::from_slice::<Json>(&response.body)
        .ok()
        .and_then(|v| common::text(&v, "message"))
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| "Unauthorized request to indexer".into())
}

#[async_trait]
impl Indexer for Avistaz {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        Duration::from_millis(6100)
    }

    fn page_size(&self) -> usize {
        PAGE_SIZE as usize
    }

    async fn prepare(&self, session: &Session) -> Result<(), IndexerError> {
        if self.token.get().is_none() {
            let token = self.fetch_token(session).await?;
            self.token.set(Some(token));
        }
        Ok(())
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        if !common::kind_supported(&self.info.capabilities, query.kind) {
            return Ok(Vec::new());
        }
        let term = query.sanitized_term().trim().to_string();
        let pairs = match query.kind {
            SearchType::Book => return Ok(Vec::new()),
            SearchType::Search | SearchType::Music => {
                let mut pairs = self.basic_parameters(query, None);
                push(&mut pairs, "search", term);
                pairs
            }
            SearchType::Movie => {
                let mut pairs = self.basic_parameters(query, query.genre.as_deref());
                if query.imdb_id.as_deref().is_some_and(|i| !i.trim().is_empty()) {
                    push(&mut pairs, "imdb", query.full_imdb_id().unwrap_or_default());
                } else if let Some(tmdb) = query.tmdb_id {
                    push(&mut pairs, "tmdb", tmdb.to_string());
                } else {
                    push(&mut pairs, "search", term);
                }
                pairs
            }
            SearchType::Tv => {
                let mut pairs = self.basic_parameters(query, query.genre.as_deref());
                let episode = self.episode_term(query);
                if query.imdb_id.as_deref().is_some_and(|i| !i.trim().is_empty()) {
                    push(&mut pairs, "imdb", query.full_imdb_id().unwrap_or_default());
                    push(&mut pairs, "search", episode.trim());
                } else if let Some(tvdb) = query.tvdb_id {
                    push(&mut pairs, "tvdb", tvdb.to_string());
                    push(&mut pairs, "search", episode.trim());
                } else {
                    push(&mut pairs, "search", format!("{} {episode}", query.sanitized_term()).trim());
                }
                pairs
            }
        };
        Ok(vec![vec![vec![self.request(&pairs)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        match response.status {
            404 => return Ok(Vec::new()),
            429 => return Err(IndexerError::RequestLimit("API Request Limit Reached".into())),
            401 => return Err(IndexerError::Auth(error_message(response))),
            200 => {}
            _ => return Err(common::unexpected_status(response)),
        }
        common::require_json(response)?;
        let body = common::json_body(response)?;
        let rows = common::field(&body, "data").and_then(Json::as_array).cloned().unwrap_or_default();
        let mut releases = rows.iter().map(|row| self.release(row, now)).collect::<Result<Vec<_>, _>>()?;
        common::newest_first(&mut releases);
        Ok(releases)
    }

    fn authorize(&self, request: &mut HttpRequest) {
        request.set_header("Authorization", &self.bearer());
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        matches!(response.status, 401 | 412)
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let token = self.fetch_token(session).await?;
        self.token.set(Some(token));
        Ok(SessionUpdate::default())
    }

    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        if self.site == Site::AnimeZ {
            let mut request = HttpRequest::get(link.as_str()).header("Accept", "application/json");
            self.authorize(&mut request);
            return Ok(request);
        }
        let mut request = HttpRequest::get(link.as_str());
        request.cookies = session.cookies.clone();
        Ok(request)
    }
}
