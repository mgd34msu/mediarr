//! SpeedApp.io and RetroFlix: one JSON API behind a bearer token got by logging in with email
//! and password, as Prowlarr's `SpeedAppBase`.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::{Value as Json, json};

use super::common::{self, Token, cat, push};
use crate::categories::CategoryMap;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    self, Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Capabilities, Privacy, Protocol, Release, SearchParam};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const PAGE_SIZE: u32 = 100;

/// The sites that run SpeedApp's software.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Site {
    SpeedApp,
    RetroFlix,
}

impl Site {
    fn implementation(self) -> &'static str {
        match self {
            Site::SpeedApp => "SpeedApp",
            Site::RetroFlix => "RetroFlix",
        }
    }

    /// Seconds a release must be seeded.
    fn minimum_seed_time(self) -> i64 {
        match self {
            Site::SpeedApp => 172_800,
            Site::RetroFlix => 432_000,
        }
    }

    fn categories(self) -> CategoryMap {
        let mut map = CategoryMap::new();
        let table: &[(&str, u32, &str)] = match self {
            Site::SpeedApp => &[
                ("38", 2000, "Movie Packs"),
                ("10", 2030, "Movies: SD"),
                ("35", 2030, "Movies: SD Ro"),
                ("8", 2040, "Movies: HD"),
                ("29", 2040, "Movies: HD Ro"),
                ("7", 2070, "Movies: DVD"),
                ("2", 2070, "Movies: DVD Ro"),
                ("17", 2050, "Movies: BluRay"),
                ("24", 2050, "Movies: BluRay Ro"),
                ("59", 2000, "Movies: Ro"),
                ("57", 2045, "Movies: 4K (2160p) Ro"),
                ("61", 2045, "Movies: 4K (2160p)"),
                ("41", 5000, "TV Packs"),
                ("66", 5000, "TV Packs Ro"),
                ("45", 5030, "TV Episodes"),
                ("46", 5030, "TV Episodes Ro"),
                ("43", 5040, "TV Episodes HD"),
                ("44", 5040, "TV Episodes HD Ro"),
                ("60", 5000, "TV Ro"),
                ("11", 4050, "Games: PC-ISO"),
                ("52", 1000, "Games: Console"),
                ("1", 4010, "Applications"),
                ("14", 4000, "Applications: Linux"),
                ("37", 4030, "Applications: Mac"),
                ("19", 4040, "Applications: Mobile"),
                ("62", 5000, "TV Cartoons"),
                ("3", 5070, "TV Anime / Hentai"),
                ("6", 7020, "E-books"),
                ("5", 3000, "Music"),
                ("64", 3020, "Music Video"),
                ("68", 3040, "Music Lossless"),
                ("18", 8000, "Images"),
                ("22", 5060, "TV Sports"),
                ("58", 5060, "TV Sports Ro"),
                ("9", 5080, "TV Documentary"),
                ("63", 5080, "TV Documentary Ro"),
                ("65", 8000, "Tutorial"),
                ("67", 8010, "Miscellaneous"),
                ("15", 6000, "\u{58}XX Movies"),
                ("47", 6000, "\u{58}XX DVD"),
                ("48", 6000, "\u{58}XX HD"),
                ("49", 6060, "\u{58}XX Images"),
                ("50", 6000, "\u{58}XX Packs"),
                ("51", 6000, "\u{58}XX SD"),
            ],
            Site::RetroFlix => &[
                ("401", 2000, "Movies"),
                ("402", 5000, "TV Series"),
                ("406", 3020, "Music Videos"),
                ("407", 5060, "Sports"),
                ("409", 7000, "Books"),
                ("408", 3000, "HQ Audio"),
            ],
        };
        for (tracker, id, desc) in table {
            map.add(tracker, cat(*id), Some(desc));
        }
        map
    }

    fn info(self) -> IndexerInfo {
        use SearchParam as P;
        let categories = self.categories();
        let capabilities = Capabilities {
            search: vec![P::Q],
            tv_search: vec![P::Q, P::ImdbId, P::Season, P::Ep],
            movie_search: vec![P::Q, P::ImdbId],
            music_search: vec![P::Q],
            book_search: vec![P::Q],
            categories: categories.tree(false),
            ..Capabilities::default()
        };
        let (name, link, legacy, description, language) = match self {
            Site::SpeedApp => (
                "SpeedApp.io",
                "https://speedapp.io/",
                "https://speedapp.io",
                "SpeedApp is a ROMANIAN Private Torrent Tracker for MOVIES / TV / GENERAL",
                "ro-RO",
            ),
            Site::RetroFlix => (
                "RetroFlix",
                "https://retroflix.club/",
                "https://retroflix.net/",
                "RetroFlix (RFX) is a Private Torrent Tracker for Classic Movies / TV / General Releases",
                "en-US",
            ),
        };
        IndexerInfo {
            name: name.into(),
            description: description.into(),
            language: language.into(),
            protocol: Protocol::Torrent,
            privacy: Privacy::Private,
            links: vec![link.into()],
            legacy_links: vec![legacy.into()],
            capabilities,
            categories,
            supports_rss: true,
            supports_search: true,
            supports_pagination: true,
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

/// The definitions of the sites.
pub(super) fn definitions() -> Vec<NativeDefinition> {
    vec![
        Site::SpeedApp.definition(|| Site::SpeedApp.info(), |s| SpeedApp::build(Site::SpeedApp, s)),
        Site::RetroFlix.definition(|| Site::RetroFlix.info(), |s| SpeedApp::build(Site::RetroFlix, s)),
    ]
}

fn fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("email", "Email", "textbox", json!("")).help("Site Email"),
        SchemaField::new("password", "Password", "password", json!("")).help("Site Password").secret(),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("email", "Email"), ("password", "Password")])
}

/// A site running SpeedApp's software.
#[derive(Debug)]
pub struct SpeedApp {
    site: Site,
    info: IndexerInfo,
    base_url: String,
    email: String,
    password: String,
    token: Token,
}

impl SpeedApp {
    fn build(site: Site, settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
        Ok(Arc::new(Self {
            site,
            info: site.info(),
            email: settings.text("email"),
            password: settings.text("password"),
            base_url: settings.base_url,
            token: Token::default(),
        }))
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.token.get().unwrap_or_default())
    }

    /// Logs in with the account's email and password for an API token.
    async fn fetch_token(&self, session: &Session) -> Result<String, IndexerError> {
        let body = json!({ "username": self.email, "password": self.password });
        let mut request = HttpRequest::post(format!("{}api/login", self.base_url))
            .body("application/json", body.to_string().into_bytes());
        request.rate_limit = self.rate_limit();
        request.timeout = Some(session.timeout);
        request.follow_redirects = true;
        let response = session.http.send(&request).await?;
        if !response.is_success() {
            let message = format!("the login was refused with status {}", response.status);
            return Err(if matches!(response.status, 400 | 401 | 403) {
                IndexerError::Auth(message)
            } else {
                IndexerError::Status { status: response.status, message }
            });
        }
        let parsed: Json = serde_json::from_slice(&response.body)
            .map_err(|e| IndexerError::Parse(format!("the login answer is not JSON: {e}")))?;
        common::text(&parsed, "token")
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| IndexerError::Auth("the login answer holds no token".into()))
    }

    fn request(
        &self,
        query: &SearchQuery,
        imdb_id: Option<String>,
        season: Option<i32>,
        episode: Option<&str>,
    ) -> IndexerRequest {
        let mut pairs = Vec::new();
        push(&mut pairs, "itemsPerPage", common::limit_of(query, PAGE_SIZE).to_string());
        push(&mut pairs, "sort", "torrent.createdAt");
        push(&mut pairs, "direction", "desc");
        if let Some(page) = common::page_of(query) {
            push(&mut pairs, "page", page.to_string());
        }
        match imdb_id.filter(|i| !i.trim().is_empty()) {
            Some(imdb) => push(&mut pairs, "imdbId", imdb),
            None => push(&mut pairs, "search", query.sanitized_term()),
        }
        if let Some(season) = season {
            push(&mut pairs, "season", season.to_string());
        }
        if let Some(episode) = episode {
            push(&mut pairs, "episode", episode);
        }
        for category in self.info.categories.to_tracker(&query.categories, false) {
            push(&mut pairs, "categories[]", category);
        }
        let url = format!("{}api/torrent?{}", self.base_url, common::query_string(&pairs));
        IndexerRequest::new(HttpRequest::get(url).header("Accept", "application/json"))
    }

    fn release(&self, torrent: &Json, now: DateTime<Utc>) -> Result<Release, IndexerError> {
        let url = common::text(torrent, "url");
        let id = common::int(torrent, "id").unwrap_or(0);
        let category = common::field(torrent, "category").and_then(|c| common::int(c, "id")).unwrap_or(0);
        let seeders = common::int32(torrent, "seeders").unwrap_or(0);
        let created = common::text(torrent, "created_at").unwrap_or_default();
        let publish_date = common::parse_date(&created, now)
            .ok_or_else(|| IndexerError::Parse(format!("the release date {created:?} could not be read")))?;
        Ok(Release {
            guid: url.clone(),
            title: Some(clean_title(&common::text(torrent, "name").unwrap_or_default())),
            description: common::text(torrent, "short_description"),
            size: Some(common::int(torrent, "size").unwrap_or(0)),
            imdb_id: parse_util::imdb_id(common::text(torrent, "imdb_id").as_deref()).map_or(0, i64::from),
            download_url: Some(format!("{}api/torrent/{id}/download", self.base_url)),
            poster_url: common::text(torrent, "poster"),
            info_url: url,
            grabs: Some(common::int32(torrent, "times_completed").unwrap_or(0)),
            publish_date: Some(publish_date),
            categories: self.info.categories.from_tracker(&category.to_string()),
            seeders: Some(seeders),
            peers: Some(common::int32(torrent, "leechers").unwrap_or(0) + seeders),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(self.site.minimum_seed_time()),
            download_volume_factor: Some(common::float(torrent, "download_volume_factor").unwrap_or(0.0)),
            upload_volume_factor: Some(common::float(torrent, "upload_volume_factor").unwrap_or(0.0)),
            ..Release::default()
        })
    }
}

/// The title without the request markers the site adds.
fn clean_title(title: &str) -> String {
    static REQUEST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\[REQUEST(ED)?\]").unwrap_or_else(|e| panic!("{e}")));
    REQUEST.replace_all(title, "").trim_matches([' ', '.']).to_string()
}

#[async_trait]
impl Indexer for SpeedApp {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        match self.site {
            Site::SpeedApp => Duration::from_secs(2),
            Site::RetroFlix => Duration::from_millis(2100),
        }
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
        let request = match query.kind {
            SearchType::Movie => self.request(query, query.full_imdb_id(), None, None),
            SearchType::Tv => {
                self.request(query, query.full_imdb_id(), query.season, query.episode.as_deref())
            }
            SearchType::Search | SearchType::Music | SearchType::Book => {
                self.request(query, None, None, None)
            }
        };
        Ok(vec![vec![vec![request]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status != 200 {
            return Err(common::unexpected_status(response));
        }
        common::require_json(response)?;
        let body = common::json_body(response)?;
        let rows = body
            .as_array()
            .ok_or_else(|| IndexerError::Parse("the answer is not a list of torrents".into()))?;
        rows.iter().map(|row| self.release(row, now)).collect()
    }

    fn authorize(&self, request: &mut HttpRequest) {
        request.set_header("Authorization", &self.bearer());
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        response.status == 401
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let token = self.fetch_token(session).await?;
        self.token.set(Some(token));
        Ok(SessionUpdate::default())
    }

    fn cleanup(&self, releases: Vec<Release>, query: &SearchQuery) -> Vec<Release> {
        indexer::filter_by_query(indexer::cleanup(self.info.protocol, releases), query)
    }
}
