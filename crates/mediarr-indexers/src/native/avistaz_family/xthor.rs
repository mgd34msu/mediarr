//! Xthor: a JSON API reached with the account's passkey, as Prowlarr's `Xthor` (its request
//! generator, parser and settings).

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::{Value as Json, json};

use super::common::{self, cat, push};
use crate::categories::CategoryMap;
use crate::dates;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Capabilities, Privacy, Protocol, Release, SearchParam};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::search::{SearchQuery, SearchType};
use crate::service::{FieldOption, SchemaField};

/// The accent that searches French voices of France and of Quebec at once.
const ACCENT_FRENCH_BOTH: i64 = 47;

/// The tracker's anime categories, whose episode numbers the enhanced anime search rewrites.
const ANIME_CATEGORIES: [&str; 3] = ["101", "32", "110"];

/// The category of hidden torrents, never offered.
const HIDDEN_CATEGORY: i64 = 106;

/// The languages searches can be scoped to: `(value, name)`.
const ACCENTS: [(i64, &str); 48] = [
    (0, "All Voices (default)"),
    (1, "Françaises"),
    (2, "Quebecoises"),
    (47, "Françaises et Québécoises"),
    (3, "Anglaises"),
    (4, "Japonaises"),
    (5, "Espagnoles"),
    (6, "Allemandes"),
    (7, "Chinoises"),
    (8, "Italiennes"),
    (9, "Coréennes"),
    (10, "Danoises"),
    (11, "Russes"),
    (12, "Portugaises"),
    (13, "Hindi"),
    (14, "Hollandaises"),
    (15, "Suédoises"),
    (16, "Norvégiennes"),
    (17, "Thaïlandaises"),
    (18, "Hébreu"),
    (19, "Persanes"),
    (20, "Arabes"),
    (21, "Turques"),
    (22, "Hongroises"),
    (23, "Polonaises"),
    (24, "Finnoises"),
    (25, "Indonésiennes"),
    (26, "Roumaines"),
    (27, "Malaisiennes"),
    (28, "Estoniennes"),
    (29, "Islandaises"),
    (30, "Grecques"),
    (31, "Serbes"),
    (32, "Norvégiennes (2)"),
    (33, "Ukrainiennes"),
    (34, "Bulgares"),
    (35, "Tagalogues"),
    (36, "Xhosa"),
    (37, "Kurdes"),
    (38, "Bengali"),
    (39, "Amhariques"),
    (40, "Bosniaques"),
    (41, "Malayalam"),
    (42, "Télougou"),
    (43, "Bambara"),
    (44, "Catalanes"),
    (45, "Tchèques"),
    (46, "Afrikaans"),
];

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "Xthor", info, fields, validate: no_validation, build }
}

fn categories() -> CategoryMap {
    let mut map = CategoryMap::new();
    for (tracker, id, desc) in [
        ("118", 2050, "Films 2160p/Bluray"),
        ("119", 2050, "Films 2160p/Remux"),
        ("107", 2045, "Films 2160p/x265"),
        ("1", 2050, "Films 1080p/BluRay"),
        ("2", 2050, "Films 1080p/Remux"),
        ("100", 2040, "Films 1080p/x265"),
        ("4", 2040, "Films 1080p/x264"),
        ("5", 2040, "Films 720p/x264"),
        ("7", 2030, "Films SD/x264"),
        ("3", 2060, "Films 3D"),
        ("6", 2030, "Films XviD"),
        ("8", 2070, "Films DVD"),
        ("122", 2040, "Films HDTV"),
        ("94", 2080, "Films WEBDL"),
        ("95", 2080, "Films WEBRiP"),
        ("12", 5080, "Films Documentaire"),
        ("31", 2020, "Films Animation"),
        ("33", 2020, "Films Spectacle"),
        ("125", 5060, "Films Sports"),
        ("20", 3020, "Films Concerts, Clips"),
        ("9", 2020, "Films VOSTFR"),
        ("104", 5050, "Series BluRay"),
        ("13", 5050, "Series Pack VF"),
        ("15", 5040, "Series HD VF"),
        ("14", 5030, "Series SD VF"),
        ("98", 5050, "Series Pack VOSTFR"),
        ("17", 5040, "Series HD VOSTFR"),
        ("16", 5030, "Series SD VOSTFR"),
        ("101", 5070, "Series Packs Anime"),
        ("32", 5070, "Series Animes"),
        ("110", 5070, "Series Anime VOSTFR"),
        ("123", 5050, "Series Animation"),
        ("109", 5080, "Series DOC"),
        ("34", 5050, "Series Sport"),
        ("30", 5050, "Series Emission TV"),
        ("36", 6000, "MISC XxX/Films"),
        ("105", 6000, "MISC XxX/Séries"),
        ("114", 6000, "MISC XxX/Lesbiennes"),
        ("115", 6000, "MISC XxX/Gays"),
        ("113", 6000, "MISC XxX/Hentai"),
        ("120", 6000, "MISC XxX/Magazines"),
        ("24", 7020, "Livres Romans"),
        ("124", 3030, "Livres Audio Books"),
        ("96", 7010, "Livres  Magazines"),
        ("99", 7050, "Livres Bandes dessinées"),
        ("116", 7020, "Livres Romans Jeunesse"),
        ("102", 7030, "Livres Comics"),
        ("103", 7050, "Livres Mangas"),
        ("25", 4050, "Logiciels Jeux PC"),
        ("27", 1080, "Logiciels Playstation"),
        ("111", 4030, "Logiciels Jeux MAC"),
        ("26", 1050, "Logiciels XboX"),
        ("112", 4000, "Logiciels Jeux Linux"),
        ("28", 1030, "Logiciels Nintendo"),
        ("29", 1010, "Logiciels NDS"),
        ("117", 4000, "Logiciels ROM"),
        ("21", 4000, "Logiciels Applis PC"),
        ("22", 4030, "Logiciels Applis Mac"),
        ("23", 4070, "Logiciels Smartphone"),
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
        tv_search: vec![P::Q, P::Season, P::Ep],
        movie_search: vec![P::Q, P::TmdbId],
        music_search: vec![P::Q],
        book_search: vec![P::Q],
        categories: categories.tree(false),
        ..Capabilities::default()
    };
    IndexerInfo {
        name: "Xthor".into(),
        description: "Xthor is a general Private torrent site".into(),
        language: "fr-FR".into(),
        protocol: Protocol::Torrent,
        privacy: Privacy::Private,
        links: vec!["https://api.xthor.tk/".into()],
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
    let accents = ACCENTS
        .iter()
        .map(|(value, name)| FieldOption { value: value.to_string(), name: (*name).to_string() })
        .collect();
    let pages = [
        (1, "1 (32 results - default / best perf.)"),
        (2, "2 (64 results)"),
        (3, "3 (96 results)"),
        (4, "4 (128 results - hard limit max)"),
    ]
    .iter()
    .map(|(value, name)| FieldOption { value: value.to_string(), name: (*name).to_string() })
    .collect();
    vec![
        SchemaField::new("passkey", "Passkey", "password", json!("")).help("Site Passkey").secret(),
        SchemaField::new("freeleechOnly", "Freeleech only", "checkbox", json!(false))
            .help("If you want to discover only freeleech torrents to not impact your ratio, check the related box."),
        SchemaField::new("accent", "Specific language", "select", json!(0))
            .help("You can scope your searches with a specific language / accent.")
            .options(accents),
        SchemaField::new("enhancedFrenchAccent", "Do you want to use enhanced FRENCH search?", "checkbox", json!(false))
            .help("If you search for VFF or VFQ accent, it will also search with VFF+VFQ accent."),
        SchemaField::new("needMultiReplacement", "Replace MULTI keyword", "checkbox", json!(false))
            .help("Useful if you want MULTI release to be parsed as another language"),
        SchemaField::new("multiReplacement", "MULTI replacement", "textbox", json!("")).help("Word used to replace \"MULTI\" keyword in release title"),
        SchemaField::new("subReplacement", "SUB replacement", "textbox", json!(""))
            .help("Do you want to replace \"VOSTFR\" and \"SUBFRENCH\" with specific word?"),
        SchemaField::new("enhancedAnime", "Do you want to use enhanced ANIME search?", "checkbox", json!(true)).help(
            "if you have \"Anime\", this will improve queries made to this tracker related to this type when making searches. (This will change the episode number to EXXX)",
        ),
        SchemaField::new("byPassPageForTmDbid", "Do you want to bypass max pages for TMDB searches? (Radarr) - Hard limit of 4", "checkbox", json!(true))
            .help("(recommended) this indexer is compatible with TMDB queries (for movies only), so when requesting content with an TMDB ID, we will search directly ID on API. Results will be more accurate, so you can enable a max pages bypass for this query type.")
            .advanced(),
        SchemaField::new("maxPages", "How many pages do you want to follow?", "select", json!(1))
            .help("(not recommended) you can increase max pages to follow when making a request. But be aware that this API is very buggy on tracker side, most of time, results of next pages are same as the first page. Even if we deduplicate rows, you will loose performance for the same results.")
            .options(pages)
            .advanced(),
    ]
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Xthor {
        info: info(),
        passkey: settings.text("passkey"),
        freeleech_only: settings.bool("freeleechOnly"),
        accent: settings.int("accent").unwrap_or(0),
        enhanced_french_accent: settings.bool("enhancedFrenchAccent"),
        need_multi_replacement: settings.bool("needMultiReplacement"),
        multi_replacement: settings.text("multiReplacement"),
        sub_replacement: settings.text("subReplacement"),
        enhanced_anime: settings.bool_or("enhancedAnime", true),
        bypass_page_for_tmdb: settings.bool_or("byPassPageForTmDbid", true),
        max_pages: settings.int("maxPages").unwrap_or(1),
        base_url: settings.base_url,
    }))
}

/// Xthor.
#[derive(Debug)]
pub struct Xthor {
    info: IndexerInfo,
    base_url: String,
    passkey: String,
    freeleech_only: bool,
    accent: i64,
    enhanced_french_accent: bool,
    need_multi_replacement: bool,
    multi_replacement: String,
    sub_replacement: String,
    enhanced_anime: bool,
    bypass_page_for_tmdb: bool,
    max_pages: i64,
}

impl Xthor {
    /// One page of a search; `forced_accent` overrides the accent setting when not 0.
    fn request(
        &self,
        term: &str,
        query: &SearchQuery,
        page: i64,
        tmdb_id: &str,
        forced_accent: i64,
    ) -> IndexerRequest {
        static EPISODE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(" ([0-9]+)").unwrap_or_else(|e| panic!("{e}")));
        let tracker_cats = self.info.categories.to_tracker(&query.categories, false);
        let mut pairs = Vec::new();
        push(&mut pairs, "passkey", self.passkey.clone());
        if !tmdb_id.trim().is_empty() {
            push(&mut pairs, "tmdbid", tmdb_id);
        } else if !term.trim().is_empty() {
            // Apostrophes are left out (a search for America's Next Top Model).
            let mut search = term.replace('\'', "");
            if self.enhanced_anime && tracker_cats.iter().any(|c| ANIME_CATEGORIES.contains(&c.as_str())) {
                search = EPISODE.replace_all(&search, " E$1").into_owned();
            }
            push(&mut pairs, "search", search);
        }
        if self.freeleech_only {
            push(&mut pairs, "freeleech", "1");
        }
        if !tracker_cats.is_empty() {
            push(&mut pairs, "category", tracker_cats.join("+"));
        }
        if self.accent >= 1 && forced_accent == 0 {
            push(&mut pairs, "accent", self.accent.to_string());
        }
        if forced_accent != 0 {
            push(&mut pairs, "accent", forced_accent.to_string());
        }
        if page > 0 {
            push(&mut pairs, "page", page.to_string());
        }
        let url = format!("{}?{}", self.base_url.trim_end_matches('/'), common::query_string(&pairs));
        IndexerRequest::new(HttpRequest::get(url).header("Accept", "text/html"))
    }

    /// The pages of a search, each with its French accent twin when the enhanced search asks.
    fn tier(&self, query: &SearchQuery, term: &str, tmdb_id: &str) -> Vec<Vec<IndexerRequest>> {
        let mut tier = Vec::new();
        let mut page = 0;
        while page < self.max_pages {
            tier.push(vec![self.request(term, query, page, tmdb_id, 0)]);
            if self.enhanced_french_accent && (self.accent == 1 || self.accent == 2) {
                tier.push(vec![self.request(term, query, page, tmdb_id, ACCENT_FRENCH_BOTH)]);
            }
            if !tmdb_id.trim().is_empty() && self.bypass_page_for_tmdb {
                break;
            }
            page += 1;
        }
        tier
    }

    fn title(&self, name: &str) -> String {
        static MULTI: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)([\.\- ])MULTI([\.\- ])").unwrap_or_else(|e| panic!("{e}")));
        let mut title = name.to_string();
        if self.need_multi_replacement {
            title = MULTI
                .replace_all(&title, |c: &regex::Captures<'_>| {
                    format!("{}{}{}", &c[1], self.multi_replacement, &c[2])
                })
                .into_owned();
        }
        if !self.sub_replacement.is_empty() {
            title =
                title.replace("VOSTFR", &self.sub_replacement).replace("SUBFRENCH", &self.sub_replacement);
        }
        title
    }

    fn release(&self, torrent: &Json, details_base: &str) -> Release {
        let id = common::int(torrent, "id").unwrap_or(0);
        let details = format!("{details_base}/details.php?id={id}");
        let seeders = common::int32(torrent, "seeders").unwrap_or(0);
        Release {
            categories: self
                .info
                .categories
                .from_tracker(&common::int(torrent, "category").unwrap_or(0).to_string()),
            title: Some(self.title(&common::text(torrent, "name").unwrap_or_default())),
            seeders: Some(seeders),
            peers: Some(seeders + common::int32(torrent, "leechers").unwrap_or(0)),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(345_600),
            publish_date: dates::from_unix(common::int(torrent, "added").unwrap_or(0)),
            size: Some(common::int(torrent, "size").unwrap_or(0)),
            grabs: Some(common::int32(torrent, "times_completed").unwrap_or(0)),
            files: Some(common::int32(torrent, "numfiles").unwrap_or(0)),
            upload_volume_factor: Some(1.0),
            download_volume_factor: Some(if common::int(torrent, "freeleech") == Some(1) {
                0.0
            } else {
                1.0
            }),
            guid: Some(details.clone()),
            info_url: Some(details),
            download_url: common::text(torrent, "download_link"),
            tmdb_id: common::int(torrent, "tmdb_id").unwrap_or(0),
            ..Release::default()
        }
    }
}

/// Turns the API's state into an error when it is one.
fn check_api_state(body: &Json) -> Result<(), IndexerError> {
    let code = common::field(body, "error").and_then(|e| common::int(e, "code"));
    match code {
        Some(0 | 2 | 3) => Ok(()),
        Some(1) => Err(IndexerError::Auth("Passkey not found in tracker's database".into())),
        Some(4) => Err(IndexerError::Parse("Tracker is under DDOS attack, API disabled".into())),
        Some(8) => {
            Err(IndexerError::Parse("Triggered AntiSpam Protection, please delay your requests!".into()))
        }
        _ => Err(IndexerError::Parse("Unknown state, aborting querying".into())),
    }
}

#[async_trait]
impl Indexer for Xthor {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        Duration::from_millis(2500)
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        if !common::kind_supported(&self.info.capabilities, query.kind) {
            return Ok(Vec::new());
        }
        let term = query.sanitized_term();
        let tier = match query.kind {
            SearchType::Movie => {
                self.tier(query, &term, &query.tmdb_id.map(|t| t.to_string()).unwrap_or_default())
            }
            SearchType::Tv => {
                let tv_term = format!("{term} {}", query.episode_search_string()).trim().to_string();
                self.tier(query, &tv_term, "")
            }
            SearchType::Search | SearchType::Music | SearchType::Book => self.tier(query, &term, ""),
        };
        Ok(vec![tier])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let text = response.text(encoding_rs::WINDOWS_1252);
        if text.trim().is_empty() || text.trim() == "null" {
            return Ok(Vec::new());
        }
        let body: Json = serde_json::from_str(&text)
            .map_err(|e| IndexerError::Parse(format!("the answer is not valid JSON: {e}")))?;
        check_api_state(&body)?;
        let details_base = self.base_url.replace("api.", "").trim_end_matches('/').to_string();
        let torrents = common::field(&body, "torrents").and_then(Json::as_array).cloned().unwrap_or_default();
        Ok(torrents
            .iter()
            .filter(|t| common::int(t, "category") != Some(HIDDEN_CATEGORY))
            .map(|t| self.release(t, &details_base))
            .collect())
    }
}
