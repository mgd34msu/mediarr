//! Toloka.to: a Ukrainian semi-private forum tracker, searched through its tracker.php page,
//! with Prowlarr's clean-up of its Ukrainian release names.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use encoding_rs::UTF_8;
use regex::Regex;

use super::common::{self, ACCEPT_HTML, Meta, Page, Params, cat::*, regex};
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
    name: "Toloka.to",
    description: "Toloka.to is a Semi-Private Ukrainian torrent site with a thriving file-sharing community",
    language: "uk-UA",
    privacy: Privacy::SemiPrivate,
    links: &["https://toloka.to/"],
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q], music: &[P::Q], book: &[P::Q], raw_search: true };

/// Forum id, standard category, forum name.
const CATEGORIES: &[(&str, u32, &str)] = &[
    ("117", MOVIES, "Українське кіно"),
    ("84", MOVIES, "|-Мультфільми і казки"),
    ("42", MOVIES, "|-Художні фільми"),
    ("124", TV, "|-Телесеріали"),
    ("125", TV, "|-Мультсеріали"),
    ("129", MOVIES, "|-АртХаус"),
    ("219", MOVIES, "|-Аматорське відео"),
    ("118", MOVIES, "Українське озвучення"),
    ("16", MOVIES, "|-Фільми"),
    ("32", TV, "|-Телесеріали"),
    ("19", MOVIES, "|-Мультфільми"),
    ("44", TV, "|-Мультсеріали"),
    ("127", TV_ANIME, "|-Аніме"),
    ("55", MOVIES, "|-АртХаус"),
    ("94", MOVIES_OTHER, "|-Трейлери"),
    ("144", MOVIES, "|-Короткометражні"),
    ("190", MOVIES, "Українські субтитри"),
    ("70", MOVIES, "|-Фільми"),
    ("192", TV, "|-Телесеріали"),
    ("193", MOVIES, "|-Мультфільми"),
    ("195", TV, "|-Мультсеріали"),
    ("194", TV_ANIME, "|-Аніме"),
    ("196", MOVIES, "|-АртХаус"),
    ("197", MOVIES, "|-Короткометражні"),
    ("225", TV_DOCUMENTARY, "Документальні фільми українською"),
    ("21", TV_DOCUMENTARY, "|-Українські наукові документальні фільми"),
    ("131", TV_DOCUMENTARY, "|-Українські історичні документальні фільми"),
    ("226", TV_DOCUMENTARY, "|-BBC"),
    ("227", TV_DOCUMENTARY, "|-Discovery"),
    ("228", TV_DOCUMENTARY, "|-National Geographic"),
    ("229", TV_DOCUMENTARY, "|-History Channel"),
    ("230", TV_DOCUMENTARY, "|-Інші іноземні документальні фільми"),
    ("119", TV_OTHER, "Телепередачі українською"),
    ("18", TV_OTHER, "|-Музичне відео"),
    ("132", TV_OTHER, "|-Телевізійні шоу та програми"),
    ("157", TV_SPORT, "Український спорт"),
    ("235", TV_SPORT, "|-Олімпіада"),
    ("170", TV_SPORT, "|-Чемпіонати Європи з футболу"),
    ("162", TV_SPORT, "|-Чемпіонати світу з футболу"),
    ("166", TV_SPORT, "|-Чемпіонат та Кубок України з футболу"),
    ("167", TV_SPORT, "|-Єврокубки"),
    ("168", TV_SPORT, "|-Збірна України"),
    ("169", TV_SPORT, "|-Закордонні чемпіонати"),
    ("54", TV_SPORT, "|-Футбольне відео"),
    ("158", TV_SPORT, "|-Баскетбол, хоккей, волейбол, гандбол, футзал"),
    ("159", TV_SPORT, "|-Бокс, реслінг, бойові мистецтва"),
    ("160", TV_SPORT, "|-Авто, мото"),
    ("161", TV_SPORT, "|-Інший спорт, активний відпочинок"),
    ("96", MOVIES_HD, "|-Фільми в HD"),
    ("173", TV_HD, "|-Серіали в HD"),
    ("139", MOVIES_HD, "|-Мультфільми в HD"),
    ("174", TV_HD, "|-Мультсеріали в HD"),
    ("140", TV_DOCUMENTARY, "|-Документальні фільми в HD"),
    ("120", MOVIES_DVD, "DVD українською"),
    ("66", MOVIES_DVD, "|-Художні фільми та серіали в DVD"),
    ("137", MOVIES_DVD, "|-Мультфільми та мультсеріали в DVD"),
    ("137", TV, "|-Мультфільми та мультсеріали в DVD"),
    ("138", MOVIES_DVD, "|-Документальні фільми в DVD"),
    ("237", MOVIES, "Відео для мобільних (iOS, Android, Windows Phone)"),
    ("33", AUDIO_VIDEO, "Звукові доріжки та субтитри"),
    ("8", AUDIO, "Українська музика (lossy)"),
    ("23", AUDIO, "|-Поп, Естрада"),
    ("24", AUDIO, "|-Джаз, Блюз"),
    ("43", AUDIO, "|-Етно, Фольклор, Народна, Бардівська"),
    ("35", AUDIO, "|-Інструментальна, Класична та неокласична"),
    ("37", AUDIO, "|-Рок, Метал, Альтернатива, Панк, СКА"),
    ("36", AUDIO, "|-Реп, Хіп-хоп, РнБ"),
    ("38", AUDIO, "|-Електронна музика"),
    ("56", AUDIO, "|-Невидане"),
    ("98", AUDIO_LOSSLESS, "Українська музика (lossless)"),
    ("100", AUDIO_LOSSLESS, "|-Поп, Естрада"),
    ("101", AUDIO_LOSSLESS, "|-Джаз, Блюз"),
    ("102", AUDIO_LOSSLESS, "|-Етно, Фольклор, Народна, Бардівська"),
    ("103", AUDIO_LOSSLESS, "|-Інструментальна, Класична та неокласична"),
    ("104", AUDIO_LOSSLESS, "|-Рок, Метал, Альтернатива, Панк, СКА"),
    ("105", AUDIO_LOSSLESS, "|-Реп, Хіп-хоп, РнБ"),
    ("106", AUDIO_LOSSLESS, "|-Електронна музика"),
    ("11", BOOKS, "Друкована література"),
    ("134", BOOKS, "|-Українська художня література (до 1991 р.)"),
    ("177", BOOKS, "|-Українська художня література (після 1991 р.)"),
    ("178", BOOKS, "|-Зарубіжна художня література"),
    ("179", BOOKS, "|-Наукова література (гуманітарні дисципліни)"),
    ("180", BOOKS, "|-Наукова література (природничі дисципліни)"),
    ("183", BOOKS, "|-Навчальна та довідкова"),
    ("181", BOOKS_MAGS, "|-Періодика"),
    ("182", BOOKS, "|-Батькам та малятам"),
    ("184", BOOKS_COMICS, "|-Графіка (комікси, манґа, BD та інше)"),
    ("185", AUDIO_AUDIOBOOK, "Аудіокниги українською"),
    ("135", AUDIO_AUDIOBOOK, "|-Українська художня література"),
    ("186", AUDIO_AUDIOBOOK, "|-Зарубіжна художня література"),
    ("187", AUDIO_AUDIOBOOK, "|-Історія, біографістика, спогади"),
    ("189", AUDIO_AUDIOBOOK, "|-Сирий матеріал"),
    ("9", PC, "Windows"),
    ("25", PC, "|-Windows"),
    ("199", PC, "|-Офіс"),
    ("200", PC, "|-Антивіруси та безпека"),
    ("201", PC, "|-Мультимедія"),
    ("202", PC, "|-Утиліти, обслуговування, мережа"),
    ("239", PC, "Linux, Mac OS"),
    ("26", PC, "|-Linux"),
    ("27", PC_MAC, "|-Mac OS"),
    ("211", PC_MOBILE_ANDROID, "|-Android"),
    ("122", PC_MOBILE_IOS, "|-iOS"),
    ("40", PC_MOBILE_OTHER, "|-Інші мобільні платформи"),
    ("10", PC_GAMES, "Ігри українською"),
    ("28", PC_GAMES, "|-PC ігри"),
    ("259", PC_GAMES, "|-Mac ігри"),
    ("29", PC_GAMES, "|-Українізації, доповнення, патчі..."),
    ("30", PC_GAMES, "|-Мобільні та консольні ігри"),
    ("41", PC_MOBILE_IOS, "|-iOS"),
    ("212", PC_MOBILE_ANDROID, "|-Android"),
    ("205", PC_GAMES, "Переклад ігор українською"),
];

/// The mark of a page seen while logged in.
const LOGGED_IN: &str = "logout=true";

static INFO: LazyLock<IndexerInfo> =
    LazyLock::new(|| common::torrent_info(META, PARAMS, common::category_map(CATEGORIES)));

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "Toloka",
        info: || INFO.clone(),
        fields,
        validate: common::validate_credentials,
        build,
    }
}

fn fields() -> Vec<SchemaField> {
    let mut fields = common::credential_fields();
    fields.extend([
        common::checkbox("freeleechOnly", "Freeleech Only", false, Some("Search Freeleech torrents only")),
        common::checkbox("stripCyrillicLetters", "Strip Cyrillic Letters", true, None),
    ]);
    fields
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Toloka {
        base_url: settings.base_url.clone(),
        username: settings.text("username"),
        password: settings.text("password"),
        freeleech_only: settings.bool("freeleechOnly"),
        strip_cyrillic: settings.bool_or("stripCyrillicLetters", true),
    }))
}

struct Toloka {
    base_url: String,
    username: String,
    password: String,
    freeleech_only: bool,
    strip_cyrillic: bool,
}

impl std::fmt::Debug for Toloka {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Toloka")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .field("freeleech_only", &self.freeleech_only)
            .field("strip_cyrillic", &self.strip_cyrillic)
            .finish_non_exhaustive()
    }
}

impl Toloka {
    fn parse_row(&self, page: &Page, row: usize, now: DateTime<Utc>) -> Option<Release> {
        // A release awaiting moderation has no download link yet.
        let download = page.attr_of(row, "td:nth-child(6) > a", "href")?;
        let info_url = format!(
            "{}{}",
            self.base_url,
            page.attr_of(row, "td:nth-child(3) > a", "href").unwrap_or_default()
        );
        let title =
            page.text_of(row, "td:nth-child(3) > a").map(|t| t.trim().to_string()).unwrap_or_default();
        let forum = page.attr_of(row, "td:nth-child(2) > a", "href").unwrap_or_default();
        let categories =
            common::categories_of(&INFO.categories, common::query_argument(Some(&forum), "f").as_deref());
        let seeders = common::int(page.text_of(row, "td:nth-child(10) > b").as_deref());
        let leechers =
            common::int(page.text_of(row, "td:nth-child(11) > b").map(|t| t.trim().to_string()).as_deref());
        let added = page.text_of(row, "td:nth-child(13)").map(|t| t.trim().to_string()).unwrap_or_default();
        let download_volume_factor =
            if page.find(row, "img[src=\"images/gold.gif\"], img[src=\"images/authors.gif\"]").is_some() {
                0.0
            } else if page.find(row, "img[src=\"images/silver.gif\"]").is_some() {
                0.5
            } else if page.find(row, "img[src=\"images/bronze.gif\"]").is_some() {
                0.75
            } else {
                1.0
            };
        Some(Release {
            guid: Some(info_url.clone()),
            info_url: Some(info_url),
            download_url: Some(format!("{}{download}", self.base_url)),
            title: Some(parse_title(&title, &categories, self.strip_cyrillic)),
            description: Some(title),
            categories,
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            size: page.text_of(row, "td:nth-child(7)").and_then(|s| parse_util::bytes(s.trim())),
            grabs: Some(common::int(page.text_of(row, "td:nth-child(9)").as_deref())),
            publish_date: crate::dates::from_fuzzy_time(&added, false, now).ok(),
            download_volume_factor: Some(download_volume_factor),
            upload_volume_factor: Some(1.0),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(0),
            ..Release::default()
        })
    }
}

#[async_trait]
impl Indexer for Toloka {
    fn info(&self) -> &IndexerInfo {
        &INFO
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let mut term = query.sanitized_term();
        if query.kind == SearchType::Tv
            && let Some(season) = query.season.filter(|s| *s > 0)
        {
            term.push_str(&format!(" Сезон {season}"));
        }
        let nm = if term.trim().is_empty() { String::new() } else { term.replace('-', " ") };
        let mut params = vec![("o", "1".to_string()), ("s", "2".to_string()), ("nm", nm)];
        if self.freeleech_only {
            params.push(("sds", "1".to_string()));
        }
        for forum in INFO.categories.to_tracker(&query.categories, false) {
            params.push(("f[]", forum));
        }
        let url = format!("{}tracker.php?{}", self.base_url, common::query_string(&params));
        Ok(vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_HTML))]]])
    }

    fn parse(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        // A blocked account or address is answered with a page that has no rows.
        common::check_status(response, &request.http.url)?;
        let page = Page::parse(&response.text(UTF_8));
        Ok(page
            .find_all(page.root(), "table.forumline > tbody > tr[class*=prow]")
            .into_iter()
            .filter_map(|row| self.parse_row(&page, row, now))
            .collect())
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        common::is_page(response) && !response.text(UTF_8).contains(LOGGED_IN)
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let login_url = format!("{}login.php", self.base_url);
        let form = [
            ("username".to_string(), self.username.clone()),
            ("password".to_string(), self.password.clone()),
            ("autologin".to_string(), "on".to_string()),
            ("ssl".to_string(), "on".to_string()),
            ("redirect".to_string(), String::new()),
            ("login".to_string(), "Вхід".to_string()),
        ];
        let mut req = HttpRequest::post(&login_url).form(&form, UTF_8).header("Referer", &login_url);
        req.follow_redirects = true;
        req.timeout = Some(session.timeout);
        let response = session.http.send(&req).await?;
        let text = response.text(UTF_8);
        if !text.contains(LOGGED_IN) {
            let page = Page::parse(&text);
            let message = page
                .find(page.root(), "table.forumline table span.gen")
                .and_then(|n| page.first_child_text(n))
                .unwrap_or_else(|| "Unknown error message, please report.".to_string());
            return Err(IndexerError::Auth(message));
        }
        Ok(session_in_client())
    }
}

// ---------------------------------------------------------------------------------------------
// Titles

static TV_COMMA: LazyLock<Regex> = LazyLock::new(|| regex(r"\s(\d+),(\d+)"));
static TV_CYRILLIC_X: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)([\s-])Х+([\)\]])"));
static TV_MULTIPLE_SEASONS: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:Сезон|Seasons?)\s*[:]*\s+(\d+-\d+)"));
static UKR_SEASON_EPISODE_OF: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)Сезон\s*[:]*\s+(\d+).+(?:Серії|Серія|Серій|Епізоди?)+\s*[:]*\s+(\d+(?:-\d+)?)\s*з\s*([\w?])")
});
static UKR_SEASON_EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)Сезон\s*[:]*\s+(\d+).+(?:Серії|Серія|Серій|Епізоди?)+\s*[:]*\s+(\d+(?:-\d+)?)")
});
static UKR_SEASON: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)Сезон\s*[:]*\s+(\d+)"));
static UKR_EPISODE_OF: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:Серії|Серія|Серій|Епізоди?)+\s*[:]*\s+(\d+(?:-\d+)?)\s*з\s*([\w?])"));
static UKR_EPISODE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:Серії|Серія|Серій|Епізоди?)+\s*[:]*\s+(\d+(?:-\d+)?)"));
static ENG_SEASON_EPISODE_OF: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)Season\s*[:]*\s+(\d+).+(?:Episodes?)+\s*[:]*\s+(\d+(?:-\d+)?)\s*of\s*([\w?])")
});
static ENG_SEASON_EPISODE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)Season\s*[:]*\s+(\d+).+(?:Episodes?)+\s*[:]*\s+(\d+(?:-\d+)?)"));
static ENG_SEASON: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)Season\s*[:]*\s+(\d+(?:-\d+)?)"));
static ENG_EPISODE_OF: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:Episodes?)+\s*[:]*\s+(\d+(?:-\d+)?)\s*of\s*([\w?])"));
static ENG_EPISODE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:Episodes?)+\s*[:]+\s*[:]*\s+(\d+(?:-\d+)?)"));

const TITLE_TRIM: &[char] =
    &[' ', '&', ',', '.', '!', '?', '+', '-', '_', '|', '/', '\\', ':', ';', 'ʼ', '`'];

/// Toloka's release names in the form the media managers parse: Ukrainian and English season
/// and episode marks as `S01E02`, the Cyrillic optionally stripped and the leading tags moved
/// to the end.
fn parse_title(title: &str, categories: &[Category], strip_cyrillic: bool) -> String {
    let mut title = common::plain_dashes(title);
    if common::is_tv(categories) {
        title = TV_COMMA.replace_all(&title, " ${1}-${2}").into_owned();
        title = TV_CYRILLIC_X.replace_all(&title, "${1}XX${2}").into_owned();
        title = TV_MULTIPLE_SEASONS.replace_all(&title, "S${1}").into_owned();
        title = UKR_SEASON_EPISODE_OF.replace_all(&title, "S${1}E${2} of ${3}").into_owned();
        title = UKR_SEASON_EPISODE.replace_all(&title, "S${1}E${2}").into_owned();
        title = UKR_SEASON.replace_all(&title, "S${1}").into_owned();
        title = UKR_EPISODE_OF.replace_all(&title, "E${1} of ${2}").into_owned();
        title = UKR_EPISODE.replace_all(&title, "E${1}").into_owned();
        title = ENG_SEASON_EPISODE_OF.replace_all(&title, "S${1}E${2} of ${3}").into_owned();
        title = ENG_SEASON_EPISODE.replace_all(&title, "S${1}E${2}").into_owned();
        title = ENG_SEASON.replace_all(&title, "S${1}").into_owned();
        title = ENG_EPISODE_OF.replace_all(&title, "E${1} of ${2}").into_owned();
        title = ENG_EPISODE.replace_all(&title, "E${1}").into_owned();
    }
    if strip_cyrillic {
        title = common::trim_chars(&common::strip_cyrillic(&title, true), &[' ', '-']).to_string();
    }
    title = common::normalize_rips(&title);
    title = common::move_first_tags_to_end(common::trim_chars(&title, TITLE_TRIM));
    title = common::tidy_brackets(&title);
    title = common::trim_chars(&title, TITLE_TRIM).to_string();
    common::collapse_spaces(&title)
}
