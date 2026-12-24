//! GazelleGames (GGn): the `api.php` search of a Gazelle games tracker, by API key, its
//! platforms as categories and its download links made with the account's passkey.

use std::sync::{Arc, LazyLock, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::Value as Json;

use crate::categories::Category;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session};
use crate::model::Release;
use crate::native::{NativeSettings, required};
use crate::search::SearchQuery;
use crate::service::SchemaField;

use super::util::{
    api_key_field, category_map, checkbox, html_decode, int, long, member, newest_first, present,
    private_info, set_categories, site_time, site_url, text, text_or_empty, torrent_page,
};

/// The platforms and categories of the site, as `(tracker id, standard id)`; each is described
/// by its id.
const CATEGORIES: &[(&str, u32)] = &[
    // Apple
    ("Mac", 1090),
    ("iOS", 4060),
    ("Apple Bandai Pippin", 1090),
    ("Apple II", 1090),
    // Google
    ("Android", 4070),
    // Microsoft
    ("DOS", 4050),
    ("Windows", 4050),
    ("Xbox", 1040),
    ("Xbox 360", 1050),
    // Nintendo
    ("Game Boy", 1090),
    ("Game Boy Advance", 1090),
    ("Game Boy Color", 1090),
    ("NES", 1090),
    ("Nintendo 64", 1090),
    ("Nintendo 3DS", 1090),
    ("New Nintendo 3DS", 1090),
    ("Nintendo DS", 1010),
    ("Nintendo GameCube", 1090),
    ("Pokemon Mini", 1090),
    ("SNES", 1090),
    ("Switch", 1090),
    ("Switch 2", 1090),
    ("Virtual Boy", 1090),
    ("Wii", 1030),
    ("Wii U", 1130),
    // Sony
    ("PlayStation 1", 1090),
    ("PlayStation 2", 1090),
    ("PlayStation 3", 1080),
    ("PlayStation 4", 1180),
    ("PlayStation Portable", 1020),
    ("PlayStation Vita", 1120),
    // Sega
    ("Dreamcast", 1090),
    ("Game Gear", 1090),
    ("Master System", 1090),
    ("Mega Drive", 1090),
    ("Pico", 1090),
    ("Saturn", 1090),
    ("SG-1000", 1090),
    // Atari
    ("Atari 2600", 1090),
    ("Atari 5200", 1090),
    ("Atari 7800", 1090),
    ("Atari Jaguar", 1090),
    ("Atari Lynx", 1090),
    ("Atari ST", 1090),
    // Amstrad
    ("Amstrad CPC", 1090),
    // Bandai
    ("Bandai WonderSwan", 1090),
    ("Bandai WonderSwan Color", 1090),
    // Commodore
    ("Commodore 64", 1090),
    ("Commodore 128", 1090),
    ("Commodore Amiga", 1090),
    ("Amiga CD32", 1090),
    ("Commodore Plus-4", 1090),
    ("Commodore VIC-20", 1090),
    // NEC
    ("NEC PC-98", 1090),
    ("NEC PC-FX", 1090),
    ("NEC SuperGrafx", 1090),
    ("NEC TurboGrafx-16", 1090),
    // Sinclair
    ("ZX Spectrum", 1090),
    // Spectravideo
    ("MSX", 1090),
    ("MSX 2", 1090),
    // Tiger
    ("Game.com", 1090),
    ("Gizmondo", 1090),
    // VTech
    ("V.Smile", 1090),
    ("CreatiVision", 1090),
    // Tabletop games
    ("Board Game", 1090),
    ("Card Game", 1090),
    ("Miniature Wargames", 1090),
    ("Pen and Paper RPG", 1090),
    // Other
    ("3DO", 1090),
    ("Casio Loopy", 1090),
    ("Casio PV-1000", 1090),
    ("Colecovision", 1090),
    ("Emerson Arcadia 2001", 1090),
    ("Entex Adventure Vision", 1090),
    ("Epoch Super Casette Vision", 1090),
    ("Fairchild Channel F", 1090),
    ("Funtech Super Acan", 1090),
    ("GamePark GP32", 1090),
    ("General Computer Vectrex", 1090),
    ("Interactive DVD", 1090),
    ("Linux", 1090),
    ("Hartung Game Master", 1090),
    ("Magnavox-Phillips Odyssey", 1090),
    ("Mattel Intellivision", 1090),
    ("Memotech MTX", 1090),
    ("Miles Gordon Sam Coupe", 1090),
    ("Nokia N-Gage", 1090),
    ("Oculus Quest", 1090),
    ("Ouya", 1090),
    ("Philips Videopac+", 1090),
    ("Philips CD-i", 1090),
    ("Phone/PDA", 1090),
    ("RCA Studio II", 1090),
    ("Sharp X1", 1090),
    ("Sharp X68000", 1090),
    ("SNK Neo Geo", 1090),
    ("SNK Neo Geo Pocket", 1090),
    ("Taito Type X", 1090),
    ("Tandy Color Computer", 1090),
    ("Tangerine Oric", 1090),
    ("Thomson MO5", 1090),
    ("Watara Supervision", 1090),
    ("Retro - Other", 1090),
];

/// How GazelleGames presents itself.
pub(super) fn info() -> IndexerInfo {
    let mut info = private_info(
        "GazelleGames",
        "GazelleGames (GGn) is a Private Torrent Tracker for GAMES",
        &["https://gazellegames.net/"],
    );
    let mut entries: Vec<(&str, u32, Option<&str>)> =
        CATEGORIES.iter().map(|(t, id)| (*t, *id, Some(*t))).collect();
    // The site's categories proper, beside its platforms.
    entries.extend([
        ("1", 4050, Some("Games")),
        ("2", 4010, Some("Applications")),
        ("3", 7020, Some("E-Books")),
        ("4", 3050, Some("OST")),
    ]);
    set_categories(&mut info, category_map(&entries));
    info
}

/// The settings of GazelleGames.
pub(super) fn fields() -> Vec<SchemaField> {
    vec![
        api_key_field(
            "apikey",
            "API Key from the Site (Found in Settings => Access Settings). Must have User and Torrents permissions",
        ),
        checkbox("searchGroupNames", "Search Group Names", "Search releases by group names"),
        checkbox("freeleechOnly", "Freeleech Only", "Search freeleech releases only").advanced(),
    ]
}

/// Problems with the settings of GazelleGames.
pub(super) fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("apikey", "API Key")])
}

/// Builds the GazelleGames indexer.
pub(super) fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    let passkey = Mutex::new(settings.opt_text("passkey"));
    Ok(Arc::new(GazelleGames { info: info(), settings, passkey }))
}

/// GazelleGames.
pub(super) struct GazelleGames {
    info: IndexerInfo,
    settings: NativeSettings,
    /// The account's passkey, read from the API once.
    passkey: Mutex<Option<String>>,
}

impl std::fmt::Debug for GazelleGames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GazelleGames").field("url", &self.settings.base_url).finish_non_exhaustive()
    }
}

fn year_regex() -> &'static Regex {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(?:19|20|21)\d{2}\b").unwrap_or_else(|e| panic!("{e}")));
    &RE
}

/// The site's freeleech kinds: by name or number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FreeTorrent {
    Normal,
    FreeLeech,
    Neutral,
    Either,
}

impl FreeTorrent {
    fn parse(value: Option<&str>) -> Self {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("1" | "freeleech") => FreeTorrent::FreeLeech,
            Some("2" | "neutral") => FreeTorrent::Neutral,
            Some("3" | "either") => FreeTorrent::Either,
            _ => FreeTorrent::Normal,
        }
    }
}

impl GazelleGames {
    fn api_url(&self) -> String {
        format!("{}/api.php", self.settings.base_url.trim().trim_end_matches('/'))
    }

    fn api_key(&self) -> String {
        self.settings.text("apikey")
    }

    fn passkey(&self) -> String {
        self.passkey.lock().ok().and_then(|p| p.clone()).unwrap_or_default()
    }

    fn download_url(&self, torrent_id: &str) -> String {
        // The authkey is required but not checked; a fixed value saves following the one the
        // site cycles.
        let passkey = self.passkey();
        site_url(
            &self.settings.base_url,
            "torrents.php",
            &[
                ("action", "download"),
                ("id", torrent_id),
                ("authkey", "prowlarr"),
                ("torrent_pass", &passkey),
            ],
        )
    }

    fn title(group: &Json, torrent: &Json) -> String {
        let mut title = html_decode(&text_or_empty(torrent, "releaseTitle"));
        if let Some(year) = int(group, "year").filter(|y| *y > 0)
            && !title.trim().is_empty()
            && !year_regex().is_match(&title)
        {
            title.push_str(&format!(" ({year})"));
        }
        if let Some(remaster) = present(torrent, "remasterTitle") {
            title.push_str(&format!(
                " [{}]",
                format!("{} {}", html_decode(&remaster), text_or_empty(torrent, "remasterYear")).trim()
            ));
        }
        let mut flags = vec![
            format!("{} {}", text_or_empty(torrent, "format"), text_or_empty(torrent, "encoding"))
                .trim()
                .to_string(),
        ];
        let artists: Vec<String> = artists(group).into_iter().map(|(_, name)| name).collect();
        if !artists.is_empty() {
            flags.push(artists.join(", "));
        }
        for key in ["language", "region", "miscellaneous"] {
            if let Some(v) = text(torrent, key) {
                flags.push(v);
            }
        }
        if int(torrent, "dupable") == Some(1) {
            flags.push("Trumpable".into());
        }
        let flags: Vec<String> = flags.into_iter().filter(|f| !f.trim().is_empty()).collect();
        if !flags.is_empty() {
            title.push_str(&format!(" [{}]", flags.join(" / ")));
        }
        if let Some(dox) = present(torrent, "GameDOXType") {
            title.push_str(&format!(" [{}]", dox.trim()));
        }
        title
    }

    fn parse_groups(&self, groups: &serde_json::Map<String, Json>) -> Vec<Release> {
        let map = &self.info.categories;
        let freeleech_only = self.settings.bool("freeleechOnly");
        let mut out = Vec::new();
        for (group_id, group) in groups {
            let Some(torrents) = member(group, "torrents").and_then(Json::as_object) else { continue };
            let mut categories: Vec<Category> = Vec::new();
            for (_, name) in artists(group) {
                for c in map.from_tracker_desc(&name) {
                    if !categories.iter().any(|k| k.id == c.id) {
                        categories.push(c);
                    }
                }
            }
            for (torrent_id, torrent) in torrents {
                if !text(torrent, "torrentType").is_some_and(|t| t.eq_ignore_ascii_case("torrent")) {
                    continue;
                }
                let free_torrent = FreeTorrent::parse(text(torrent, "freeTorrent").as_deref());
                let free = matches!(free_torrent, FreeTorrent::FreeLeech | FreeTorrent::Neutral)
                    || super::util::flag(torrent, "lowSeedFL");
                if freeleech_only && !free {
                    continue;
                }
                if categories.is_empty() {
                    categories = map.from_tracker(&text_or_empty(torrent, "categoryId"));
                }
                let info_url = torrent_page(&self.settings.base_url, group_id, torrent_id);
                let seeders = int(torrent, "seeders").unwrap_or(0);
                out.push(Release {
                    guid: Some(info_url.clone()),
                    info_url: Some(info_url),
                    download_url: Some(self.download_url(torrent_id)),
                    title: Some(Self::title(group, torrent)),
                    categories: categories.clone(),
                    files: int(torrent, "fileCount"),
                    size: long(torrent, "size"),
                    grabs: int(torrent, "snatched"),
                    seeders: Some(seeders),
                    peers: Some(int(torrent, "leechers").unwrap_or(0) + seeders),
                    publish_date: site_time(torrent, "time", 0),
                    scene: Some(int(torrent, "scene") == Some(1)),
                    download_volume_factor: Some(if free { 0.0 } else { 1.0 }),
                    upload_volume_factor: Some(if free_torrent == FreeTorrent::Neutral { 0.0 } else { 1.0 }),
                    // Three days and eight hours.
                    minimum_seed_time: Some(288_000),
                    ..Release::default()
                });
            }
        }
        newest_first(out)
    }
}

/// The artists (platforms) of a group, as `(id, name)`.
fn artists(group: &Json) -> Vec<(String, String)> {
    member(group, "artists")
        .and_then(Json::as_array)
        .map(|list| list.iter().map(|a| (text_or_empty(a, "id"), text_or_empty(a, "name"))).collect())
        .unwrap_or_default()
}

#[async_trait]
impl Indexer for GazelleGames {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    /// Reads the account's passkey, which download links need.
    async fn prepare(&self, session: &Session) -> Result<(), IndexerError> {
        if !self.passkey().is_empty() {
            return Ok(());
        }
        let mut request = HttpRequest::get(format!("{}?request=quick_user", self.api_url()))
            .header("Accept", "application/json")
            .header("X-API-Key", &self.api_key());
        request.rate_limit = self.rate_limit();
        request.timeout = Some(session.timeout);
        let response = session.http.send(&request).await?;
        let failed = || IndexerError::Auth("Failed to authenticate with GazelleGames.".into());
        let document: Json = serde_json::from_slice(&response.body).map_err(|_| failed())?;
        if text(&document, "status").as_deref() != Some("success") {
            return Err(failed());
        }
        let passkey = member(&document, "response").and_then(|r| present(r, "passkey")).ok_or_else(failed)?;
        if let Ok(mut slot) = self.passkey.lock() {
            *slot = Some(passkey);
        }
        Ok(())
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let mut params: Vec<(String, String)> = [
            ("request", "search"),
            ("search_type", "torrents"),
            ("empty_groups", "filled"),
            ("order_by", "time"),
            ("order_way", "desc"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
        let term = query.sanitized_term();
        if !term.trim().is_empty() {
            let key = if self.settings.bool("searchGroupNames") { "groupname" } else { "searchstr" };
            params.push((key.into(), term.replace('.', " ")));
        }
        let mut platforms: Vec<String> = Vec::new();
        for category in self.info.categories.to_tracker(&query.categories, false) {
            if !category.chars().all(|c| c.is_ascii_digit()) && !platforms.contains(&category) {
                platforms.push(category);
            }
        }
        params.extend(platforms.into_iter().map(|p| ("artistcheck[]".to_string(), p)));
        if self.settings.bool("freeleechOnly") {
            params.push(("freetorrent".into(), "1".into()));
        }
        let query_string = params
            .iter()
            .map(|(k, v)| format!("{k}={}", crate::cardigann::template::url_encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let request = HttpRequest::get(format!("{}?{query_string}", self.api_url()))
            .header("Accept", "application/json")
            .header("X-API-Key", &self.api_key());
        Ok(vec![vec![vec![IndexerRequest::new(request)]]])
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
                message: format!("Unexpected response status {} code from indexer request", response.status),
            });
        }
        let content_type = response.content_type().unwrap_or("");
        if !content_type.contains("application/json") {
            return Err(IndexerError::Parse(format!(
                "Unexpected response header {content_type} from indexer request, expected application/json"
            )));
        }
        let document: Json = serde_json::from_slice(&response.body).map_err(IndexerError::parse)?;
        if text(&document, "status").as_deref() != Some("success") {
            return Ok(Vec::new());
        }
        Ok(member(&document, "response")
            .and_then(Json::as_object)
            .map(|groups| self.parse_groups(groups))
            .unwrap_or_default())
    }
}
