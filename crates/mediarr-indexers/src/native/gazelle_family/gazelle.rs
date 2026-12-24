//! Prowlarr's Gazelle base: the `ajax.php` browse API of Gazelle trackers, reached after a login
//! with username and password (or with a cookie on the sites that take one), and the sites
//! built on it.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mediarr_http::Url;
use serde_json::Value as Json;

use crate::cardigann::is_torrent;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    self, Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::Release;
use crate::native::{NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

use super::util::{
    Params, TokenUse, browse_results, checkbox, credential_fields, flag, gazelle_categories, html_decode,
    int, json_answer, long, member, newest_first, poster_url, prefer_token, present, site_time, site_url,
    text, text_or_empty, token_field, torrent_page, tv_search_string,
};
use super::{great_poster_wall, secret_cinema, sites};

/// A tracker built on the Gazelle base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Site {
    AlphaRatio,
    BrokenStones,
    CGPeers,
    DesiGaane,
    DicMusic,
    SecretCinema,
    GreatPosterWall,
}

impl Site {
    /// Whether the site takes a cookie instead of a login (for accounts with two-factor login).
    fn takes_cookie(self) -> bool {
        matches!(self, Site::DicMusic | Site::GreatPosterWall)
    }

    /// Whether an IMDb id is searched as a tag rather than as a catalogue number.
    fn imdb_in_tags(self) -> bool {
        self == Site::AlphaRatio
    }
}

/// The settings of a Gazelle site.
pub(super) fn fields(site: Site) -> Vec<SchemaField> {
    let mut out = credential_fields();
    if site.takes_cookie() {
        out.push(
            SchemaField::new("cookie", "Cookie", "textbox", serde_json::json!(""))
                .help(
                    "Use the Cookie field only if 2FA is enabled for your account, leave it empty otherwise.",
                )
                .secret(),
        );
    }
    out.push(token_field());
    match site {
        Site::AlphaRatio => {
            out.push(checkbox("freeleechOnly", "Freeleech Only", "Search freeleech releases only"));
            out.push(checkbox("excludeScene", "Exclude SCENE", "Exclude SCENE releases from results"));
        }
        Site::GreatPosterWall => {
            out.push(checkbox("freeleechOnly", "Freeleech Only", "Search freeleech torrents only"))
        }
        _ => {}
    }
    out
}

/// Problems with the settings of a Gazelle site.
pub(super) fn validate(site: Site, settings: &NativeSettings) -> Vec<(String, String)> {
    if !site.takes_cookie() {
        return required(settings, &[("username", "Username"), ("password", "Password")]);
    }
    let cookie = settings.opt_text("cookie");
    let username = settings.opt_text("username");
    let password = settings.opt_text("password");
    let mut out = Vec::new();
    if cookie.is_none() {
        out.extend(required(settings, &[("username", "Username"), ("password", "Password")]));
    }
    if username.is_none() && password.is_none() && cookie.is_none() {
        out.push(("cookie".into(), "Cookie is required".into()));
    }
    out
}

/// Builds a Gazelle site's indexer.
pub(super) fn build(site: Site, settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Gazelle::new(site, settings)))
}

/// A Gazelle tracker.
#[derive(Debug)]
pub(super) struct Gazelle {
    site: Site,
    info: IndexerInfo,
    settings: NativeSettings,
    pub(super) token: TokenUse,
    cookie: Option<String>,
}

impl Gazelle {
    fn new(site: Site, settings: NativeSettings) -> Self {
        let token = TokenUse::from_settings(&settings);
        let cookie = if site.takes_cookie() { settings.opt_text("cookie") } else { None };
        Self { site, info: sites::info(site), settings, token, cookie }
    }

    pub(super) fn base_url(&self) -> &str {
        &self.settings.base_url
    }

    /// The parameters every search sends.
    fn basic_parameters(&self, query: &SearchQuery, term: &str) -> Params {
        let mut params = Params::new(&[("action", "browse"), ("order_by", "time"), ("order_way", "desc")]);
        if !term.trim().is_empty() {
            params.set("searchstr", term.replace('.', " "));
        }
        if !query.categories.is_empty() {
            for category in self.info.categories.to_tracker(&query.categories, false) {
                params.set(&format!("filter_cat[{category}]"), "1");
            }
        }
        match self.site {
            Site::AlphaRatio => {
                if self.settings.bool("freeleechOnly") {
                    params.set("freetorrent", "1");
                }
                if self.settings.bool("excludeScene") {
                    params.set("scene", "0");
                }
                if let (Some(limit), Some(offset)) =
                    (query.limit.filter(|l| *l > 0), query.offset.filter(|o| *o > 0))
                {
                    params.set("page", (offset / limit + 1).to_string());
                }
            }
            Site::GreatPosterWall if self.settings.bool("freeleechOnly") => params.set("freetorrent", "1"),
            _ => {}
        }
        params
    }

    fn imdb_parameter(&self) -> &'static str {
        if self.site.imdb_in_tags() { "taglist" } else { "cataloguenumber" }
    }

    fn search_parameters(&self, query: &SearchQuery) -> Params {
        match query.kind {
            SearchType::Movie if self.site == Site::GreatPosterWall => {
                let mut params = self.basic_parameters(query, query.term());
                if let Some(imdb) = query.full_imdb_id() {
                    params.set("searchstr", imdb);
                }
                params
            }
            SearchType::Movie => {
                let mut params = self.basic_parameters(query, &query.sanitized_term());
                if let Some(imdb) = query.full_imdb_id() {
                    params.set(self.imdb_parameter(), imdb);
                }
                params
            }
            SearchType::Tv => {
                let mut params = self.basic_parameters(query, &tv_search_string(query));
                if let Some(imdb) = query.full_imdb_id() {
                    params.set(self.imdb_parameter(), imdb);
                }
                params
            }
            SearchType::Music => {
                let mut params = self.basic_parameters(query, &query.sanitized_term());
                if let Some(artist) = query.artist.as_deref().filter(|a| !a.trim().is_empty() && *a != "VA") {
                    params.set("artistname", artist);
                }
                if let Some(album) = query.album.as_deref().filter(|a| !a.trim().is_empty()) {
                    params.set("groupname", album);
                }
                if let Some(label) = query.label.as_deref().filter(|l| !l.trim().is_empty()) {
                    params.set("recordlabel", label);
                }
                params
            }
            SearchType::Book | SearchType::Search => self.basic_parameters(query, &query.sanitized_term()),
        }
    }

    /// The download link of a torrent, asking for a freeleech token when one is to be used.
    pub(super) fn download_url(&self, torrent_id: &str, can_use_token: bool) -> String {
        if self.token.spends() && can_use_token {
            site_url(
                self.base_url(),
                "torrents.php",
                &[("action", "download"), ("id", torrent_id), ("usetoken", "1")],
            )
        } else {
            site_url(self.base_url(), "torrents.php", &[("action", "download"), ("id", torrent_id)])
        }
    }

    /// Releases of a browse answer, as the Gazelle base reads them.
    fn parse_results(&self, results: &[Json], now: DateTime<Utc>) -> Vec<Release> {
        let map = &self.info.categories;
        let mut out = Vec::new();
        for result in results {
            let poster = poster_url(self.base_url(), text(result, "cover").as_deref());
            let group_id = text_or_empty(result, "groupId");
            match member(result, "torrents").and_then(Json::as_array) {
                Some(torrents) => {
                    for torrent in torrents {
                        let neutral = flag(torrent, "isNeutralLeech");
                        let free =
                            flag(torrent, "isFreeLeech") || neutral || flag(torrent, "isPersonalFreeLeech");
                        let can_use_token = flag(torrent, "canUseToken");
                        if self.token == TokenUse::Required && !can_use_token && !free {
                            continue;
                        }
                        let id = text_or_empty(torrent, "torrentId");
                        let mut title = format!(
                            "{} - {} ({}) [{} {}] [{}]",
                            text_or_empty(result, "artist"),
                            text_or_empty(result, "groupName"),
                            text_or_empty(result, "groupYear"),
                            text_or_empty(torrent, "format"),
                            text_or_empty(torrent, "encoding"),
                            text_or_empty(torrent, "media"),
                        );
                        if flag(torrent, "hasCue") {
                            title.push_str(" [Cue]");
                        }
                        let info_url = torrent_page(self.base_url(), &group_id, &id);
                        let seeders = int(torrent, "seeders").unwrap_or(0);
                        out.push(Release {
                            guid: Some(info_url.clone()),
                            info_url: Some(info_url),
                            download_url: Some(self.download_url(&id, can_use_token && !free)),
                            title: Some(html_decode(&title)),
                            files: int(torrent, "fileCount"),
                            grabs: int(torrent, "snatches"),
                            size: long(torrent, "size"),
                            seeders: Some(seeders),
                            peers: Some(int(torrent, "leechers").unwrap_or(0) + seeders),
                            publish_date: site_time(torrent, "time", 0),
                            scene: Some(flag(torrent, "scene")),
                            poster_url: poster.clone(),
                            download_volume_factor: Some(if free { 0.0 } else { 1.0 }),
                            upload_volume_factor: Some(if neutral { 0.0 } else { 1.0 }),
                            categories: gazelle_categories(map, text(torrent, "category").as_deref()),
                            ..Release::default()
                        });
                    }
                }
                None => {
                    let neutral = flag(result, "isNeutralLeech");
                    let free = flag(result, "isFreeLeech") || neutral || flag(result, "isPersonalFreeLeech");
                    let can_use_token = flag(result, "canUseToken");
                    if self.token == TokenUse::Required && !can_use_token && !free {
                        continue;
                    }
                    let id = text_or_empty(result, "torrentId");
                    let info_url = torrent_page(self.base_url(), &group_id, &id);
                    let seeders = int(result, "seeders").unwrap_or(0);
                    let published =
                        present(result, "groupTime").and_then(|t| match t.trim().parse::<i64>() {
                            Ok(n) => crate::dates::from_unix(n),
                            Err(_) => crate::dates::from_fuzzy_time(&t, false, now).ok(),
                        });
                    out.push(Release {
                        guid: Some(info_url.clone()),
                        info_url: Some(info_url),
                        download_url: Some(self.download_url(&id, can_use_token && !free)),
                        title: Some(html_decode(&text_or_empty(result, "groupName"))),
                        size: long(result, "size"),
                        seeders: Some(seeders),
                        peers: Some(int(result, "leechers").unwrap_or(0) + seeders),
                        files: int(result, "fileCount"),
                        grabs: int(result, "snatches"),
                        publish_date: published,
                        poster_url: poster,
                        download_volume_factor: Some(if free { 0.0 } else { 1.0 }),
                        upload_volume_factor: Some(if neutral { 0.0 } else { 1.0 }),
                        categories: gazelle_categories(map, text(result, "category").as_deref()),
                        ..Release::default()
                    });
                }
            }
        }
        newest_first(out)
    }
}

#[async_trait]
impl Indexer for Gazelle {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        if self.site == Site::AlphaRatio { Duration::from_secs(3) } else { Duration::from_secs(2) }
    }

    fn page_size(&self) -> usize {
        50
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let params = self.search_parameters(query);
        let url = format!("{}?{}", self.settings.url("ajax.php"), params.query());
        let request = HttpRequest::get(url).header("Accept", "application/json");
        Ok(vec![vec![vec![IndexerRequest::new(request)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        match self.site {
            Site::SecretCinema => secret_cinema::parse(self, response),
            Site::GreatPosterWall => great_poster_wall::parse(self, response),
            _ => {
                let document = json_answer(response)?;
                Ok(browse_results(&document).map(|r| self.parse_results(r, now)).unwrap_or_default())
            }
        }
    }

    fn cookies(&self) -> Option<String> {
        self.cookie.clone()
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        if self.cookie.is_some() || is_torrent(response) {
            return false;
        }
        if response.redirected() || (300..400).contains(&response.status) {
            return true;
        }
        let body = String::from_utf8_lossy(&response.body);
        ["\"bad credentials\"", "\"groupName\":\"wrong-creds\""].iter().any(|m| body.contains(m))
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        if self.cookie.is_some() {
            return Ok(SessionUpdate::default());
        }
        let login_url = self.settings.url("login.php");
        let pairs = [
            ("username".to_string(), self.settings.text("username")),
            ("password".to_string(), self.settings.text("password")),
            ("keeplogged".to_string(), "1".to_string()),
        ];
        let mut request = HttpRequest::post(login_url.clone())
            .form(&pairs, encoding_rs::UTF_8)
            .header("Referer", &login_url)
            .header("Accept", "application/json");
        request.follow_redirects = true;
        request.rate_limit = self.rate_limit();
        request.timeout = Some(session.timeout);
        session.http.send(&request).await?;
        // The client keeps the session cookies the site set during the login.
        Ok(SessionUpdate { cookies: Some(None) })
    }

    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        let mut request = HttpRequest::get(link.as_str());
        request.cookies = self.cookies().or_else(|| session.cookies.clone());
        prefer_token(session, request, self.token, self.rate_limit()).await
    }

    fn cleanup(&self, releases: Vec<Release>, query: &SearchQuery) -> Vec<Release> {
        let mut cleaned = indexer::cleanup(self.info.protocol, releases);
        if self.site == Site::GreatPosterWall && query.is_rss() {
            cleaned.truncate(50);
        }
        cleaned
    }
}
