//! RuTracker.org: a Russian semi-private forum tracker, searched through its tracker.php page,
//! with the title clean-up Prowlarr applies to its Russian release names.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use encoding_rs::WINDOWS_1251;
use mediarr_http::Url;
use regex::Regex;

use super::common::{self, ACCEPT_HTML, Meta, Page, Params, regex};
use super::rutracker_categories::CATEGORIES;
use crate::categories::Category;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, session_in_client};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const META: Meta = Meta {
    name: "RuTracker.org",
    description: "RuTracker.org is a RUSSIAN Semi-Private site with a thriving file-sharing community",
    language: "ru-RU",
    privacy: Privacy::SemiPrivate,
    links: &["https://rutracker.org/", "https://rutracker.net/", "https://rutracker.nl/"],
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q], music: &[P::Q], book: &[P::Q], raw_search: true };

/// The mark of a page seen while logged in.
const LOGGED_IN: &str = "id=\"logged-in-username\"";

/// RuTracker searches at most 200 forums at once.
const MAX_FORUMS: usize = 200;

static INFO: LazyLock<IndexerInfo> =
    LazyLock::new(|| common::torrent_info(META, PARAMS, common::category_map(CATEGORIES)));

static SEARCH_WILDCARDS: LazyLock<Regex> = LazyLock::new(|| regex("[^a-zA-Zа-яА-ЯёЁ0-9]+"));

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "RuTracker",
        info: || INFO.clone(),
        fields,
        validate: common::validate_credentials,
        build,
    }
}

fn fields() -> Vec<SchemaField> {
    let mut fields = common::credential_fields();
    fields.extend([
        common::checkbox("russianLetters", "Strip Russian letters", false, Some("Removes russian letters")),
        common::checkbox("useMagnetLinks", "Use Magnet Links", false, Some("When enabled this option will disable torrent links")),
        common::checkbox(
            "addRussianToTitle",
            "Add RUS to titles",
            false,
            Some("Add RUS to end of all titles to improve language detection by Sonarr and Radarr. Will cause English-only results to be misidentified."),
        ),
        common::checkbox("moveFirstTagsToEndOfReleaseTitle", "Move first tags to end of release title", false, None),
        common::checkbox("moveAllTagsToEndOfReleaseTitle", "Move all tags to end of release title", false, None),
    ]);
    fields
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(RuTracker {
        base_url: settings.base_url.clone(),
        username: settings.text("username"),
        password: settings.text("password"),
        titles: TitleOptions {
            strip_cyrillic: settings.bool("russianLetters"),
            move_first_tags: settings.bool("moveFirstTagsToEndOfReleaseTitle"),
            move_all_tags: settings.bool("moveAllTagsToEndOfReleaseTitle"),
            add_russian: settings.bool("addRussianToTitle"),
        },
        use_magnet_links: settings.bool("useMagnetLinks"),
    }))
}

/// The title clean-up the settings ask for.
#[derive(Debug, Clone, Copy, Default)]
struct TitleOptions {
    strip_cyrillic: bool,
    move_first_tags: bool,
    move_all_tags: bool,
    add_russian: bool,
}

struct RuTracker {
    base_url: String,
    username: String,
    password: String,
    titles: TitleOptions,
    use_magnet_links: bool,
}

impl std::fmt::Debug for RuTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuTracker")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .field("titles", &self.titles)
            .field("use_magnet_links", &self.use_magnet_links)
            .finish_non_exhaustive()
    }
}

impl RuTracker {
    fn search_request(&self, term: &str, forums: Option<&[String]>, season: i32) -> IndexerRequest {
        let nm = if term.trim().is_empty() {
            term.to_string()
        } else {
            let mut nm = SEARCH_WILDCARDS.replace_all(term, "%").replace('-', " ");
            if season != 0 {
                nm.push_str(&format!(" ТВ | Сезон: {season}"));
            }
            nm
        };
        let mut params = vec![("nm", nm)];
        if let Some(forums) = forums.filter(|f| !f.is_empty()) {
            params.push(("f", forums.join(",")));
        }
        let url = format!("{}forum/tracker.php?{}", self.base_url, common::query_string(&params));
        IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_HTML))
    }

    fn parse_row(&self, page: &Page, row: usize) -> Option<Release> {
        // A release awaiting moderation has no download link yet.
        let download = page.find(row, "td.tor-size > a.tr-dl")?;
        let details = page.find(row, "td.t-title-col > div.t-title > a.tLink")?;
        let info_url = format!("{}forum/{}", self.base_url, page.attr(details, "href").unwrap_or_default());
        let download_url =
            format!("{}forum/{}", self.base_url, page.attr(download, "href").unwrap_or_default());
        let title = page.text(details).trim().to_string();
        let forum = page.attr_of(row, "td.f-name-col > div.f-name > a", "href");
        let categories =
            common::categories_of(&INFO.categories, common::query_argument(forum.as_deref(), "f").as_deref());
        let size = page.attr_of(row, "td.tor-size", "data-ts_text").and_then(|s| parse_util::bytes(&s));
        let seeders = match page.find(row, "td:nth-child(7)") {
            Some(cell) if !page.text(cell).contains("дн") => page
                .text_of(cell, "b")
                .filter(|s| !s.trim().is_empty())
                .map(|s| common::int(Some(&s)))
                .unwrap_or(0),
            _ => 0,
        };
        let leechers = common::int(page.text_of(row, "td:nth-child(8)").as_deref());
        let grabs = common::int(page.text_of(row, "td:nth-child(9)").as_deref());
        let publish_date = page
            .attr_of(row, "td:nth-child(10)", "data-ts_text")
            .and_then(|t| t.trim().parse::<i64>().ok())
            .and_then(crate::dates::from_unix);
        Some(Release {
            guid: Some(info_url.clone()),
            title: Some(parse_title(&title, &categories, self.titles)),
            description: Some(title),
            download_url: Some(if self.use_magnet_links { info_url.clone() } else { download_url }),
            info_url: Some(info_url),
            categories,
            size,
            seeders: Some(seeders),
            peers: Some(leechers + seeders),
            grabs: Some(grabs),
            publish_date,
            download_volume_factor: Some(1.0),
            upload_volume_factor: Some(1.0),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(0),
            ..Release::default()
        })
    }
}

#[async_trait]
impl Indexer for RuTracker {
    fn info(&self) -> &IndexerInfo {
        &INFO
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = query.term();
        let season = if query.kind == SearchType::Tv { query.season.unwrap_or(0) } else { 0 };
        let mut pageables = Vec::new();
        if query.categories.is_empty() {
            pageables.push(vec![self.search_request(term, None, season)]);
        } else {
            let mut forums = INFO.categories.to_tracker(&query.categories, false);
            let mut seen = std::collections::HashSet::new();
            forums.retain(|f| seen.insert(f.clone()));
            for chunk in forums.chunks(MAX_FORUMS) {
                pageables.push(vec![self.search_request(term, Some(chunk), season)]);
            }
        }
        Ok(vec![pageables])
    }

    fn parse(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        // A blocked account or address is answered with a page that has no rows.
        common::check_status(response, &request.http.url)?;
        let page = Page::parse(&response.text(WINDOWS_1251));
        let mut releases: Vec<Release> = page
            .find_all(page.root(), "table#tor-tbl > tbody > tr")
            .into_iter()
            .filter_map(|row| self.parse_row(&page, row))
            .collect();
        releases.sort_by_key(|r| std::cmp::Reverse(r.publish_date));
        Ok(releases)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        if !common::is_page(response) {
            return false;
        }
        response.url.as_str().contains("login.php")
            || response.header("location").is_some_and(|l| l.contains("login.php"))
            || !response.text(WINDOWS_1251).contains(LOGGED_IN)
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let login_url = format!("{}forum/login.php", self.base_url);
        let form = [
            ("login_username".to_string(), self.username.clone()),
            ("login_password".to_string(), self.password.clone()),
            ("login".to_string(), "Login".to_string()),
            ("redirect".to_string(), "index.php".to_string()),
        ];
        let mut req = HttpRequest::post(&login_url).form(&form, WINDOWS_1251).header("Referer", &login_url);
        req.follow_redirects = true;
        req.timeout = Some(session.timeout);
        let response = session.http.send(&req).await?;
        let text = response.text(WINDOWS_1251);
        if !text.contains(LOGGED_IN) {
            let page = Page::parse(&text);
            let message = page
                .text_of(page.root(), "h4.warnColor1.tCenter.mrg_16, div.msg-main")
                .map(|m| m.trim().to_string())
                .unwrap_or_else(|| "RuTracker Auth Failed".to_string());
            return Err(IndexerError::Auth(message));
        }
        Ok(session_in_client())
    }

    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        if self.use_magnet_links && link.as_str().contains("viewtopic.php?t=") {
            let mut req = HttpRequest::get(link.as_str()).header("Accept", ACCEPT_HTML);
            req.cookies = session.cookies.clone();
            req.timeout = Some(session.timeout);
            let response = session.http.send(&req).await?;
            common::check_status(&response, link.as_str())?;
            let page = Page::parse(&response.text(WINDOWS_1251));
            let magnet = page
                .attr_of(page.root(), "table.attach a.magnet-link[href^=\"magnet:?\"]", "href")
                .ok_or_else(|| IndexerError::Download(format!("Failed to fetch magnet link from {link}")))?;
            return Ok(HttpRequest::get(magnet));
        }
        let mut req = HttpRequest::get(link.as_str());
        req.cookies = session.cookies.clone();
        Ok(req)
    }
}

// ---------------------------------------------------------------------------------------------
// Titles

static DOUBLE_4K: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\b(2160p), 4K\b"));
static TV_COMMA: LazyLock<Regex> = LazyLock::new(|| regex(r"\s(\d+),(\d+)"));
static TV_CYRILLIC_X: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)([\s-])Х+([\s\)\]])"));
static TV_SEASON_EPISODE_OF: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)Сезон\s*[:]*\s+(\d+).+(?:Серии|Эпизод|Выпуски)+\s*[:]*\s+(\d+(?:-\d+)?)\s*из\s*([\w?])")
});
static TV_SEASON_EPISODE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)Сезон\s*[:]*\s+(\d+).+(?:Серии|Эпизод|Выпуски)+\s*[:]*\s+(\d+(?:-\d+)?)"));
static TV_SEASON: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)Сезон\s*[:]*\s+(\d+(?:-\d+)?)"));
static TV_EPISODE_OF: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:Серии|Эпизод|Выпуски)+\s*[:]*\s+(\d+(?:-\d+)?)\s*из\s*([\w?])"));
static TV_EPISODE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:Серии|Эпизод|Выпуски)+\s*[:]*\s+(\d+(?:-\d+)?)"));
static TV_SEASON_ANIME: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)ТВ[-]*(?:(\d+))"));
static TV_EPISODE_ANIME_OF: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\[(\d+(\+\d+)?)\s+из\s+(\d+(\+\d+)?)\]"));
static BLURAY_DISC: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bBlu-ray Disc\b"));
static DIRECTOR: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(\([\x{0400}-\x{04FF}\W]+)(?:\s/\s(.+?))?\)"));
static VOICE_OVER: LazyLock<Regex> = LazyLock::new(|| regex(r"((?:\dx\s)?(?:[A-Z])?VO\s\(.+?\))"));
static R5: LazyLock<Regex> = LazyLock::new(|| regex(r"(.*)(.R5.)(.*)"));
static SUBTITLES: LazyLock<Regex> = LazyLock::new(|| regex(r"(\bSub\b[^+]*\b|\b[\+]*Sub[\+]*\b)"));
static KURAZH: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bКураж-Бамбей\b"));
static PLUS_RUNS: LazyLock<Regex> = LazyLock::new(|| regex(r"\s+\+(?:\s+\+)+\s+"));

const TITLE_TRIM: &[char] = &[' ', '&', ',', '.', '!', '?', '+', '-', '_', '|', '/', '\\', ':'];

/// RuTracker's release names in the form the media managers parse: season and episode marks
/// in English, the director and voice-over credits dropped, and the chosen tag moves.
fn parse_title(title: &str, categories: &[Category], options: TitleOptions) -> String {
    let tv = common::is_tv(categories);
    let movie = common::is_movie(categories);
    let mut title = common::plain_dashes(title);
    title = DOUBLE_4K.replace_all(&title, "${1}").into_owned();
    if tv {
        title = TV_COMMA.replace_all(&title, " ${1}-${2}").into_owned();
        title = TV_CYRILLIC_X.replace_all(&title, "${1}XX${2}").into_owned();
        title = TV_SEASON_EPISODE_OF.replace_all(&title, "S${1}E${2} of ${3}").into_owned();
        title = TV_SEASON_EPISODE.replace_all(&title, "S${1}E${2}").into_owned();
        title = TV_SEASON.replace_all(&title, "S${1}").into_owned();
        title = TV_EPISODE_OF.replace_all(&title, "E${1} of ${2}").into_owned();
        title = TV_EPISODE.replace_all(&title, "E${1}").into_owned();
        title = TV_SEASON_ANIME.replace_all(&title, "S${1}").into_owned();
        title = TV_EPISODE_ANIME_OF.replace_all(&title, "E${1} of ${3}").into_owned();
    } else if movie {
        title = BLURAY_DISC.replace_all(&title, "BR-DISK").into_owned();
    }
    if tv || movie {
        title = DIRECTOR.replace_all(&title, "").into_owned();
        title = VOICE_OVER.replace_all(&title, "").into_owned();
        title = R5.replace_all(&title, "${1}").into_owned();
        title = SUBTITLES.replace_all(&title, "").into_owned();
    }
    // Upstream's check for an existing RUS mark never matches (its pattern holds a backspace
    // character), so the mark is always added.
    if options.add_russian && (tv || movie) {
        title.push_str(" RUS");
    }
    if options.strip_cyrillic {
        title = common::trim_chars(&common::strip_cyrillic(&title, true), &[' ', '-']).to_string();
    }
    if options.move_all_tags {
        title = common::move_all_tags_to_end(&title);
    } else if options.move_first_tags {
        title = common::move_first_tags_to_end(&title);
    }
    title = common::normalize_rips(&title);
    title = KURAZH.replace_all(&title, "kurazh").into_owned();
    title = common::tidy_brackets(&title);
    title = PLUS_RUNS.replace_all(&title, " + ").into_owned();
    title = common::trim_chars(&title, TITLE_TRIM).to_string();
    common::collapse_spaces(&title)
}
