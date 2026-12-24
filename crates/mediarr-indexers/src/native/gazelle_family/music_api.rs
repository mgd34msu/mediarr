//! Orpheus and Redacted: Gazelle music trackers searched through `ajax.php` with an API key
//! instead of a login.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mediarr_http::Url;
use serde_json::Value as Json;

use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{self, Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session};
use crate::model::{Release, SearchParam as P};
use crate::native::{NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

use super::util::{
    Params, TokenUse, api_key_field, browse_results, category_map, flag, gazelle_categories, html_decode,
    int, json_answer, long, member, newest_first, present, private_info, send_with_token, set_categories,
    site_time, site_url, text, text_or_empty, token_field, torrent_page,
};

/// Which of the two trackers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tracker {
    Orpheus,
    Redacted,
}

/// How the tracker presents itself.
pub(super) fn info(tracker: Tracker) -> IndexerInfo {
    let mut info = match tracker {
        Tracker::Orpheus => private_info(
            "Orpheus",
            "Orpheus (APOLLO) is a Private Torrent Tracker for MUSIC",
            &["https://orpheus.network/"],
        ),
        Tracker::Redacted => {
            let mut info = private_info(
                "Redacted",
                "REDActed (Aka.PassTheHeadPhones) is one of the most well-known music trackers.",
                &["https://redacted.sh/"],
            );
            info.legacy_links = vec!["https://redacted.ch/".into()];
            info
        }
    };
    info.supports_redirect = true;
    info.capabilities.limits_default = Some(50);
    info.capabilities.limits_max = Some(50);
    info.capabilities.music_search = vec![P::Q, P::Artist, P::Album, P::Year];
    info.capabilities.book_search = vec![P::Q];
    set_categories(
        &mut info,
        category_map(&[
            ("1", 3000, Some("Music")),
            ("2", 4000, Some("Applications")),
            ("3", 7020, Some("E-Books")),
            ("4", 3030, Some("Audiobooks")),
            ("5", 8000, Some("E-Learning Videos")),
            ("6", 8000, Some("Comedy")),
            ("7", 7030, Some("Comics")),
        ]),
    );
    info
}

/// The tracker's settings.
pub(super) fn fields(tracker: Tracker) -> Vec<SchemaField> {
    let mut out = vec![
        api_key_field("apikey", "API Key from the Site (Found in Settings => Access Settings)"),
        token_field(),
    ];
    if tracker == Tracker::Redacted {
        out.push(
            SchemaField::new("freeloadOnly", "Freeload Only", "checkbox", serde_json::json!(false))
                .help("Search freeload torrents only. End date: 31 January 2024, 23:59 UTC.")
                .advanced(),
        );
    }
    out
}

/// Problems with the tracker's settings.
pub(super) fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("apikey", "API Key")])
}

/// Builds the tracker's indexer.
pub(super) fn build(tracker: Tracker, settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    let token = TokenUse::from_settings(&settings);
    let freeload_only = tracker == Tracker::Redacted && settings.bool("freeloadOnly");
    Ok(Arc::new(MusicApi {
        tracker,
        info: info(tracker),
        api_key: settings.text("apikey"),
        token,
        freeload_only,
        settings,
    }))
}

/// Orpheus or Redacted.
pub(super) struct MusicApi {
    tracker: Tracker,
    info: IndexerInfo,
    settings: NativeSettings,
    api_key: String,
    token: TokenUse,
    freeload_only: bool,
}

impl std::fmt::Debug for MusicApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MusicApi")
            .field("tracker", &self.tracker)
            .field("url", &self.settings.base_url)
            .finish_non_exhaustive()
    }
}

impl MusicApi {
    /// The `Authorization` header the API takes.
    fn authorization(&self) -> String {
        match self.tracker {
            Tracker::Orpheus => format!("token {}", self.api_key),
            Tracker::Redacted => self.api_key.clone(),
        }
    }

    fn search_request(&self, query: &SearchQuery, mut params: Params) -> IndexerRequest {
        let term = query.sanitized_term().trim().to_string();
        params.set("action", "browse");
        params.set("order_by", "time");
        params.set("order_way", "desc");
        if !term.is_empty() {
            params.set("searchstr", term);
        }
        for category in self.info.categories.to_tracker(&query.categories, false) {
            params.set(&format!("filter_cat[{category}]"), "1");
        }
        if self.freeload_only {
            params.set("freetorrent", "4");
        }
        let url = format!("{}/ajax.php?{}", self.settings.base_url.trim_end_matches('/'), params.query());
        let request = HttpRequest::get(url)
            .header("Accept", "application/json")
            .header("Authorization", &self.authorization());
        IndexerRequest::new(request)
    }

    fn download_url(&self, torrent_id: &str, can_use_token: bool) -> String {
        // The trackers refuse `usetoken=0`; the parameter is only sent to use a token.
        if self.token.spends() && can_use_token {
            site_url(
                &self.settings.base_url,
                "ajax.php",
                &[("action", "download"), ("id", torrent_id), ("usetoken", "1")],
            )
        } else {
            site_url(&self.settings.base_url, "ajax.php", &[("action", "download"), ("id", torrent_id)])
        }
    }

    fn title(result: &Json, torrent: &Json) -> String {
        let mut title = format!(
            "{} - {} ({})",
            text_or_empty(result, "artist"),
            text_or_empty(result, "groupName"),
            text_or_empty(result, "groupYear")
        );
        if let Some(kind) = present(result, "releaseType").filter(|k| k != "Unknown") {
            title.push_str(&format!(" [{kind}]"));
        }
        if let Some(remaster) = present(torrent, "remasterTitle") {
            title.push_str(&format!(
                " [{}]",
                format!("{remaster} {}", text_or_empty(torrent, "remasterYear")).trim()
            ));
        }
        let mut flags = vec![
            format!("{} {}", text_or_empty(torrent, "format"), text_or_empty(torrent, "encoding")),
            text_or_empty(torrent, "media"),
        ];
        if flag(torrent, "hasLog") {
            flags.push(format!("Log ({}%)", int(torrent, "logScore").unwrap_or(0)));
        }
        if flag(torrent, "hasCue") {
            flags.push("Cue".into());
        }
        format!("{title} [{}]", flags.join(" / "))
    }

    /// Whether a torrent counts as freeleech, and whether its upload does not count.
    fn factors(&self, item: &Json) -> (bool, bool) {
        let freeload = self.tracker == Tracker::Redacted && flag(item, "isFreeload");
        let neutral = flag(item, "isNeutralLeech");
        let free = flag(item, "isFreeLeech") || neutral || freeload || flag(item, "isPersonalFreeLeech");
        (free, neutral || freeload)
    }

    /// Whether a torrent is left out by the settings.
    fn skipped(&self, item: &Json) -> bool {
        (self.token == TokenUse::Required && !flag(item, "canUseToken"))
            || (self.freeload_only && !flag(item, "isFreeload"))
    }

    fn parse_results(&self, results: &[Json], now: DateTime<Utc>) -> Vec<Release> {
        let map = &self.info.categories;
        let base = &self.settings.base_url;
        let mut out = Vec::new();
        for result in results {
            let group_id = text_or_empty(result, "groupId");
            match member(result, "torrents").and_then(Json::as_array) {
                Some(torrents) => {
                    for torrent in torrents {
                        if self.skipped(torrent) {
                            continue;
                        }
                        let id = text_or_empty(torrent, "torrentId");
                        let info_url = torrent_page(base, &group_id, &id);
                        let (free, no_upload) = self.factors(torrent);
                        let seeders = int(torrent, "seeders").unwrap_or(0);
                        out.push(Release {
                            guid: Some(info_url.clone()),
                            info_url: Some(info_url),
                            download_url: Some(self.download_url(&id, flag(torrent, "canUseToken") && !free)),
                            title: Some(html_decode(&Self::title(result, torrent))),
                            artist: Some(html_decode(&text_or_empty(result, "artist"))),
                            album: Some(html_decode(&text_or_empty(result, "groupName"))),
                            year: int(result, "groupYear").unwrap_or(0),
                            size: long(torrent, "size"),
                            seeders: Some(seeders),
                            peers: Some(int(torrent, "leechers").unwrap_or(0) + seeders),
                            publish_date: site_time(torrent, "time", 0),
                            scene: Some(flag(torrent, "scene")),
                            files: int(torrent, "fileCount"),
                            grabs: int(torrent, "snatches"),
                            download_volume_factor: Some(if free { 0.0 } else { 1.0 }),
                            upload_volume_factor: Some(if no_upload { 0.0 } else { 1.0 }),
                            categories: gazelle_categories(map, text(torrent, "category").as_deref()),
                            ..Release::default()
                        });
                    }
                }
                // Releases other than music have one torrent to a group, described by the group.
                None => {
                    if self.skipped(result) {
                        continue;
                    }
                    let id = text_or_empty(result, "torrentId");
                    let info_url = torrent_page(base, &group_id, &id);
                    let (free, no_upload) = self.factors(result);
                    let seeders = int(result, "seeders").unwrap_or(0);
                    let group_time = text(result, "groupTime").unwrap_or_default();
                    let published = match self.tracker {
                        Tracker::Orpheus => match group_time.trim().parse::<i64>() {
                            Ok(n) => crate::dates::from_unix(n),
                            Err(_) => crate::dates::from_fuzzy_time(&group_time, false, now).ok(),
                        },
                        Tracker::Redacted => {
                            crate::dates::from_unix(crate::parse_util::coerce_long(&group_time).unwrap_or(0))
                        }
                    };
                    out.push(Release {
                        guid: Some(info_url.clone()),
                        info_url: Some(info_url),
                        download_url: Some(self.download_url(&id, flag(result, "canUseToken") && !free)),
                        title: Some(html_decode(&text_or_empty(result, "groupName"))),
                        size: long(result, "size"),
                        seeders: Some(seeders),
                        peers: Some(int(result, "leechers").unwrap_or(0) + seeders),
                        publish_date: published,
                        files: int(result, "fileCount"),
                        grabs: int(result, "snatches"),
                        download_volume_factor: Some(if free { 0.0 } else { 1.0 }),
                        upload_volume_factor: Some(if no_upload { 0.0 } else { 1.0 }),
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
impl Indexer for MusicApi {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        Duration::from_secs(3)
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let mut params = Params::default();
        match query.kind {
            SearchType::Movie | SearchType::Tv => return Ok(Vec::new()),
            SearchType::Music => {
                if let Some(artist) = query.artist.as_deref().filter(|a| !a.trim().is_empty() && *a != "VA") {
                    params.set("artistname", artist);
                }
                if let Some(album) = query.album.as_deref().filter(|a| !a.trim().is_empty()) {
                    params.set("groupname", album);
                }
                if let Some(year) = query.year {
                    params.set("year", year.to_string());
                }
            }
            SearchType::Book | SearchType::Search => {}
        }
        Ok(vec![vec![vec![self.search_request(query, params)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let document = json_answer(response)?;
        Ok(browse_results(&document).map(|r| self.parse_results(r, now)).unwrap_or_default())
    }

    async fn download_request(&self, _session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        Ok(HttpRequest::get(link.as_str()).header("Authorization", &self.authorization()))
    }

    async fn send_download(
        &self,
        session: &Session,
        request: &HttpRequest,
    ) -> Result<HttpResponse, IndexerError> {
        send_with_token(session, request, self.token).await
    }

    fn cleanup(&self, releases: Vec<Release>, query: &SearchQuery) -> Vec<Release> {
        let mut cleaned = indexer::cleanup(self.info.protocol, releases);
        if query.is_rss() {
            cleaned.truncate(50);
        }
        cleaned
    }
}
