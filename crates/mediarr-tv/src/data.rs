//! What a series keeps of its metadata: the title's data, its seasons and episodes as items,
//! its identifiers, and how names are built from it (upstream Sonarr's `Series`, `Season`
//! and `Episode`).

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use mediarr_core::Core;
use mediarr_core::entity::title;
use mediarr_core::media::library::{Item, NewItem, Title, TitleDetail};
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::sea_query::extension::{postgres, sqlite};
use mediarr_db::sea_orm::{ColumnTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use mediarr_metadata::model::{CreditKind, Episode, Freshness, ImageKind, Outcome, Season, Series};
use mediarr_releases::language::Language;
use mediarr_releases::naming::{NamingEpisode, NamingTitle, SeriesType as NamingSeriesType};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

/// TheTVDB among the metadata providers. Releases, TheXEM and Sonarr number series as it does.
pub const TVDB: &str = "tvdb";

/// Most cast members kept with a series.
const CREDITS_KEPT: usize = 40;

/// One field of a title's data, as the database reads it out of the JSON.
fn field(core: &Core, key: &str) -> Expr {
    let data = Expr::col(title::Column::Data);
    match core.db().db_backend() {
        DbBackend::Postgres => postgres::PgExpr::cast_json_field(data, key),
        _ => sqlite::SqliteExpr::cast_json_field(data, key),
    }
}

/// The ids of the series whose status is this one, in the order of their names.
pub(crate) async fn with_status(core: &Core, status: &str) -> mediarr_core::Result<Vec<i64>> {
    use mediarr_db::sea_orm::sea_query::ExprTrait;
    Ok(title::Entity::find()
        .select_only()
        .column(title::Column::Id)
        .filter(title::Column::MediaType.eq(crate::MEDIA_TYPE))
        .filter(field(core, "status").eq(status))
        .order_by_asc(title::Column::SortKey)
        .into_tuple()
        .all(core.db().conn())
        .await?)
}

/// How many series have the season and episode numbers of TheTVDB (see [`numbered_by`]).
/// Only the list of sources of each is read.
pub(crate) async fn numbered_by_tvdb(core: &Core) -> mediarr_core::Result<usize> {
    let rows: Vec<(i64, Option<String>)> = title::Entity::find()
        .select_only()
        .column(title::Column::Id)
        .column_as(field(core, "sources"), "sources")
        .filter(title::Column::MediaType.eq(crate::MEDIA_TYPE))
        .into_tuple()
        .all(core.db().conn())
        .await?;
    // A migrated series that was not read again yet has no sources, only its TVDB id.
    let linked: HashSet<i64> = if rows.iter().any(|(_, sources)| sources.is_none()) {
        core.library().links_of(crate::MEDIA_TYPE, TVDB).await?.into_values().collect()
    } else {
        HashSet::new()
    };
    Ok(rows
        .into_iter()
        .filter(|(id, sources)| match sources {
            Some(sources) => serde_json::from_str::<Vec<String>>(sources)
                .is_ok_and(|sources| sources.first().is_some_and(|first| first == TVDB)),
            None => linked.contains(id),
        })
        .count())
}

/// How a series numbers its episodes (upstream's `SeriesTypes`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TvSeriesType)]
pub enum SeriesType {
    #[default]
    Standard,
    Daily,
    Anime,
}

impl SeriesType {
    pub fn as_str(self) -> &'static str {
        match self {
            SeriesType::Standard => "standard",
            SeriesType::Daily => "daily",
            SeriesType::Anime => "anime",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "standard" => Some(SeriesType::Standard),
            "daily" => Some(SeriesType::Daily),
            "anime" => Some(SeriesType::Anime),
            _ => None,
        }
    }

    pub fn of(title: &Title) -> Self {
        title.data.get("seriesType").and_then(Value::as_str).and_then(Self::parse).unwrap_or_default()
    }

    pub fn naming(self) -> NamingSeriesType {
        match self {
            SeriesType::Standard => NamingSeriesType::Standard,
            SeriesType::Daily => NamingSeriesType::Daily,
            SeriesType::Anime => NamingSeriesType::Anime,
        }
    }
}

fn image_kind(kind: ImageKind) -> &'static str {
    match kind {
        ImageKind::Poster => "poster",
        ImageKind::Fanart => "fanart",
        ImageKind::Banner => "banner",
        ImageKind::Logo => "clearlogo",
        ImageKind::Clearart => "clearart",
        ImageKind::Thumb => "thumb",
        ImageKind::Disc => "disc",
        ImageKind::Headshot => "headshot",
        ImageKind::Screenshot => "screenshot",
        ImageKind::Cover => "cover",
        ImageKind::Other => "other",
    }
}

fn day(date: Option<NaiveDate>) -> Value {
    date.map(|d| Value::String(d.format("%Y-%m-%d").to_string())).unwrap_or(Value::Null)
}

/// Upstream's `SeriesStatusType`: `continuing`, `ended`, `upcoming`, or `deleted` once the
/// provider no longer knows the series.
pub fn status_of(series: &Series) -> &'static str {
    let today = Utc::now().date_naive();
    let provider = series.status.as_deref().unwrap_or("").to_ascii_lowercase();
    if provider.contains("ended") || provider.contains("cancel") {
        return "ended";
    }
    if series.first_aired.is_none_or(|d| d > today)
        && (provider.is_empty()
            || provider.contains("upcoming")
            || provider.contains("planned")
            || provider.contains("development")
            || provider.contains("pilot")
            || provider.contains("determined"))
    {
        return "upcoming";
    }
    "continuing"
}

/// The certification of the series in the United States, as upstream shows it.
pub fn certification_of(series: &Series) -> Option<String> {
    series
        .certifications
        .iter()
        .find(|c| c.country.eq_ignore_ascii_case("US"))
        .or_else(|| series.certifications.first())
        .map(|c| c.rating.clone())
        .filter(|r| !r.is_empty())
}

/// The language name the library keeps for an ISO 639 code.
pub fn language_name(code: &str) -> Option<String> {
    let language = match code.to_ascii_lowercase().as_str() {
        // TheTVDB's codes for Cantonese and for the Chinese of Taiwan.
        "yue" | "zhtw" => Some(Language::CHINESE),
        code => Language::by_code(code),
    };
    language.map(|l| l.name().to_string())
}

/// The language a series was made in, by its code. A language the library does not know counts as
/// English, as upstream has it: without any, a profile that wants the original language refuses
/// every release that names one.
fn original_language(code: &str) -> Option<String> {
    let code = code.trim();
    (!code.is_empty()).then(|| language_name(code).unwrap_or_else(|| "English".into()))
}

/// The slug the series' page is addressed by (upstream's `TitleSlug`): the title in lower
/// case, words joined by dashes, with the year when the provider gave one.
pub fn title_slug(title: &str, year: Option<i32>) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let mut slug = out.trim_matches('-').to_string();
    if let Some(year) = year.filter(|y| *y > 0)
        && !slug.ends_with(&year.to_string())
    {
        slug = format!("{slug}-{year}");
    }
    slug
}

fn number_of(ids: &BTreeMap<String, String>, key: &str) -> Option<i64> {
    ids.get(key).and_then(|v| v.trim().parse::<i64>().ok()).filter(|v| *v > 0)
}

/// The title data of a series: every field the descriptor declares and what the rest of the
/// application reads. What belongs to the library and not to the provider (the series type,
/// scene numbering, the scene names) is kept by the caller.
pub fn title_data(series: &Series) -> Value {
    let ratings: serde_json::Map<String, Value> = series
        .ratings
        .iter()
        .map(|r| (r.source.clone(), json!({ "value": r.value, "votes": r.votes })))
        .collect();
    let images: Vec<Value> = series
        .images
        .iter()
        .filter(|i| i.season.is_none())
        .map(
            |i| json!({ "kind": image_kind(i.kind), "url": i.url, "local": i.local, "language": i.language }),
        )
        .collect();
    let credits: Vec<Value> = series
        .credits
        .iter()
        .filter(|c| c.kind == CreditKind::Cast)
        .take(CREDITS_KEPT)
        .map(|c| {
            json!({
                "kind": "cast",
                "name": c.name,
                "character": c.character,
                "order": c.order,
                "tmdbId": c.ids.get("tmdb"),
                "image": c.images.iter().find(|i| i.kind == ImageKind::Headshot).map(|i| i.url.clone()),
            })
        })
        .collect();
    json!({
        "tvdbId": number_of(&series.ids, "tvdb"),
        "tmdbId": number_of(&series.ids, "tmdb"),
        "tvMazeId": number_of(&series.ids, "tvmaze"),
        "imdbId": series.ids.get("imdb"),
        "titleSlug": title_slug(&series.title, series.year),
        "originalTitle": series.original_title,
        "originalLanguage": series.original_language.as_deref().and_then(original_language),
        "originalLanguageCode": series.original_language,
        "originalCountry": series.original_country,
        "status": status_of(series),
        "network": series.networks.first().map(|n| n.name.clone()),
        "firstAired": day(series.first_aired),
        "lastAired": day(series.last_aired),
        "runtime": series.runtime.unwrap_or(0),
        "airTime": series.air_time,
        "airDays": series.air_days,
        "certification": certification_of(series),
        "genres": series.genres,
        "ratings": ratings,
        "popularity": series.popularity,
        "website": series.website,
        "images": images,
        "alternateTitles": series.alternate_titles.iter().map(|a| json!({ "title": a.title, "season": a.season, "language": a.language, "country": a.country })).collect::<Vec<_>>(),
        "translations": series.translations.iter().filter(|t| t.title.is_some()).map(|t| json!({ "language": t.language, "region": t.region, "title": t.title })).collect::<Vec<_>>(),
        "credits": credits,
        "sources": series.sources,
    })
}

/// Where the data of a title says when it was last read from its providers.
pub const LAST_SYNC: &str = "lastInfoSync";

/// The value of [`LAST_SYNC`] for what has just been read.
pub fn synced_now() -> Value {
    json!(Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// Whether no source failed to answer. One that was not asked, or does not know the series,
/// has answered as far as it ever will.
pub fn all_answered(freshness: &Freshness) -> bool {
    !freshness
        .sources
        .iter()
        .any(|r| matches!(r.outcome, Outcome::Unreachable | Outcome::RateLimited | Outcome::KeyRejected))
}

/// Keeps the identifiers the library had and an answer lacks because a source did not answer:
/// without them media servers and requests no longer know the title until the next refresh.
pub fn keep_identifiers(
    links: &mut BTreeMap<String, String>,
    old_links: &BTreeMap<String, String>,
    data: &mut Value,
    old_data: &Value,
) {
    for (scheme, id) in old_links {
        links.entry(scheme.clone()).or_insert_with(|| id.clone());
    }
    for key in ["tvdbId", "tmdbId", "tvMazeId", "imdbId"] {
        if data.get(key).is_none_or(Value::is_null)
            && let Some(old) = old_data.get(key).filter(|v| !v.is_null())
        {
            data[key] = old.clone();
        }
    }
}

/// The identifiers a series is linked to its providers by.
pub fn links_of(series: &Series) -> BTreeMap<String, String> {
    series
        .ids
        .iter()
        .filter(|(k, v)| {
            !v.is_empty()
                && v.as_str() != "0"
                && matches!(k.as_str(), "tvdb" | "tmdb" | "imdb" | "tvmaze" | "trakt" | "tvrage" | "wikidata")
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// The foreign id a series is stored under: its TVDB id, as upstream keys series, else the
/// TMDB or TVmaze id it was found by.
pub fn foreign_id(series: &Series) -> Option<String> {
    ["tvdb", "tmdb", "tvmaze"]
        .iter()
        .find_map(|scheme| number_of(&series.ids, scheme).map(|id| format!("{scheme}:{id}")))
}

/// What a season is called.
pub fn season_name(number: i32) -> String {
    if number == 0 { "Specials".to_string() } else { format!("Season {number}") }
}

/// The data of a season item.
pub fn season_data(season: Option<&Season>, series: &Series) -> Value {
    let images: Vec<Value> = series
        .images
        .iter()
        .filter(|i| season.is_some_and(|s| i.season == Some(s.number)))
        .chain(season.into_iter().flat_map(|s| s.images.iter()))
        .map(|i| json!({ "kind": image_kind(i.kind), "url": i.url }))
        .collect();
    json!({
        "title": season.and_then(|s| s.title.clone()),
        "overview": season.and_then(|s| s.overview.clone()),
        "airDate": day(season.and_then(|s| s.air_date)),
        "images": images,
    })
}

/// The moment an episode aired: the provider's, else the one worked out from its day.
fn air_moment(episode: &Episode, series: &Series) -> Option<DateTime<Utc>> {
    episode.air_date_utc.or_else(|| broadcast_moment(series, episode.air_date?))
}

/// When an episode of a series shows on `day`. The series' air time is the broadcaster's own
/// local time, so it gives a moment only when the country is known too; without both there is
/// no moment, only a day.
pub(crate) fn broadcast_moment(series: &Series, day: NaiveDate) -> Option<DateTime<Utc>> {
    let time = chrono::NaiveTime::parse_from_str(series.air_time.as_deref()?.trim(), "%H:%M").ok()?;
    let offset = utc_offset_minutes(series.original_country.as_deref()?)?;
    Some(day.and_time(time).and_utc() - chrono::Duration::minutes(offset))
}

/// How far ahead of UTC broadcasters of a country are, in minutes, without summer time (so up
/// to an hour late in summer). For a country with several time zones it is the one schedules
/// are given in. Countries are named by two or three letters, as the providers do.
fn utc_offset_minutes(country: &str) -> Option<i64> {
    let hours = match country.trim().to_ascii_lowercase().as_str() {
        "mx" | "mex" => -6,
        "us" | "usa" | "ca" | "can" | "co" | "col" | "pe" | "per" => -5,
        "cl" | "chl" => -4,
        "ar" | "arg" | "br" | "bra" | "uy" | "ury" => -3,
        "gb" | "gbr" | "ie" | "irl" | "pt" | "prt" | "is" | "isl" => 0,
        "at" | "aut" | "be" | "bel" | "ch" | "che" | "cz" | "cze" | "de" | "deu" | "dk" | "dnk" | "es"
        | "esp" | "fr" | "fra" | "hr" | "hrv" | "hu" | "hun" | "it" | "ita" | "lu" | "lux" | "nl" | "nld"
        | "no" | "nor" | "pl" | "pol" | "rs" | "srb" | "se" | "swe" | "si" | "svn" | "sk" | "svk" => 1,
        "bg" | "bgr" | "ee" | "est" | "eg" | "egy" | "fi" | "fin" | "gr" | "grc" | "il" | "isr" | "lt"
        | "ltu" | "lv" | "lva" | "ro" | "rou" | "ua" | "ukr" | "za" | "zaf" => 2,
        "ru" | "rus" | "sa" | "sau" | "tr" | "tur" => 3,
        "ae" | "are" => 4,
        "in" | "ind" => return Some(330),
        "id" | "idn" | "th" | "tha" | "vn" | "vnm" => 7,
        "cn" | "chn" | "hk" | "hkg" | "my" | "mys" | "ph" | "phl" | "sg" | "sgp" | "tw" | "twn" => 8,
        "jp" | "jpn" | "kr" | "kor" => 9,
        "au" | "aus" => 10,
        "nz" | "nzl" => 12,
        _ => return None,
    };
    Some(hours * 60)
}

/// The data of an episode item.
pub fn episode_data(episode: &Episode, series: &Series) -> Value {
    let ratings: serde_json::Map<String, Value> = episode
        .ratings
        .iter()
        .map(|r| (r.source.clone(), json!({ "value": r.value, "votes": r.votes })))
        .collect();
    json!({
        "tvdbId": number_of(&episode.ids, "tvdb"),
        "airDate": day(episode.air_date),
        "airDateUtc": air_moment(episode, series).map(|m| m.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
        "runtime": episode.runtime.or(series.runtime),
        "absoluteNumber": episode.absolute_number.filter(|n| *n > 0),
        "overview": episode.overview,
        "airsAfterSeason": episode.airs_after_season,
        "airsBeforeSeason": episode.airs_before_season,
        "airsBeforeEpisode": episode.airs_before_episode,
        "finaleType": episode.finale,
        "ratings": ratings,
        "images": episode.images.iter().map(|i| json!({ "kind": image_kind(i.kind), "url": i.url })).collect::<Vec<_>>(),
    })
}

/// The foreign id an episode is kept under: its TVDB id, else its place in the series.
pub fn episode_foreign_id(episode: &Episode) -> Option<String> {
    number_of(&episode.ids, "tvdb")
        .map(|id| format!("tvdb:{id}"))
        .or_else(|| number_of(&episode.ids, "tmdb").map(|id| format!("tmdb:{id}")))
        .or_else(|| number_of(&episode.ids, "tvmaze").map(|id| format!("tvmaze:{id}")))
}

/// The episodes of the provider, without two in one place (upstream drops repeats of a
/// season and number, and for anime repeats of an absolute number, the later season first).
pub fn distinct_episodes(series: &Series, anime: bool) -> Vec<Episode> {
    let mut seen = HashSet::new();
    let mut episodes: Vec<Episode> =
        series.episodes.iter().filter(|e| seen.insert((e.season, e.number))).cloned().collect();
    if anime {
        let mut with: Vec<Episode> =
            episodes.iter().filter(|e| e.absolute_number.is_some_and(|n| n > 0)).cloned().collect();
        with.sort_by_key(|a| std::cmp::Reverse(a.season));
        let mut absolute = HashSet::new();
        with.retain(|e| absolute.insert(e.absolute_number));
        let without: Vec<Episode> =
            episodes.iter().filter(|e| !e.absolute_number.is_some_and(|n| n > 0)).cloned().collect();
        episodes = with.into_iter().chain(without).collect();
    }
    episodes.sort_by_key(|e| (e.season, e.number));
    episodes
}

/// The seasons of a series as items, each with its episodes.
pub fn new_items(series: &Series, anime: bool) -> Vec<NewItem> {
    let episodes = distinct_episodes(series, anime);
    let mut numbers: Vec<i32> = series.seasons.iter().map(|s| s.number).collect();
    numbers.extend(episodes.iter().map(|e| e.season));
    numbers.sort_unstable();
    numbers.dedup();
    numbers
        .into_iter()
        .filter(|n| *n >= 0)
        .map(|number| {
            let season = series.seasons.iter().find(|s| s.number == number);
            NewItem {
                kind: "season".into(),
                number: Some(number),
                name: season_name(number),
                foreign_id: None,
                data: season_data(season, series),
                children: episodes
                    .iter()
                    .filter(|e| e.season == number && e.number >= 0)
                    .map(|e| new_episode(e, series))
                    .collect(),
            }
        })
        .collect()
}

/// One episode as a new item.
pub fn new_episode(episode: &Episode, series: &Series) -> NewItem {
    NewItem {
        kind: "episode".into(),
        number: Some(episode.number),
        name: episode.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "TBA".into()),
        foreign_id: episode_foreign_id(episode),
        data: episode_data(episode, series),
        children: Vec::new(),
    }
}

// ----- reading what is stored ------------------------------------------------------------------

pub fn text(data: &Value, key: &str) -> Option<String> {
    data.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

pub fn int(data: &Value, key: &str) -> Option<i64> {
    data.get(key).and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
}

pub fn flag(data: &Value, key: &str) -> bool {
    data.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// A day or moment of the data.
pub fn moment(data: &Value, key: &str) -> Option<DateTime<Utc>> {
    let raw = text(data, key)?;
    if let Ok(full) = DateTime::parse_from_rfc3339(&raw) {
        return Some(full.with_timezone(&Utc));
    }
    NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(|d| d.and_utc())
}

/// When an episode aired or airs. With only the day known it counts as aired once that day is
/// over, so that nothing is searched for or missed before it can be out.
pub fn air_date_utc(episode: &Item) -> Option<DateTime<Utc>> {
    moment(&episode.data, "airDateUtc").or_else(|| {
        let start = moment(&episode.data, "airDate")?;
        Some(start + chrono::Duration::days(1) - chrono::Duration::seconds(1))
    })
}

/// An episode as the rest of this crate reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeView<'a> {
    pub item: &'a Item,
    pub season: i32,
    pub number: i32,
}

impl EpisodeView<'_> {
    pub fn absolute(&self) -> Option<i32> {
        int(&self.item.data, "absoluteNumber").and_then(|n| i32::try_from(n).ok()).filter(|n| *n > 0)
    }

    pub fn scene_season(&self) -> Option<i32> {
        int(&self.item.data, "sceneSeasonNumber").and_then(|n| i32::try_from(n).ok())
    }

    pub fn scene_episode(&self) -> Option<i32> {
        int(&self.item.data, "sceneEpisodeNumber").and_then(|n| i32::try_from(n).ok())
    }

    pub fn scene_absolute(&self) -> Option<i32> {
        int(&self.item.data, "sceneAbsoluteNumber").and_then(|n| i32::try_from(n).ok())
    }

    pub fn air_date(&self) -> Option<String> {
        text(&self.item.data, "airDate").map(|d| d.chars().take(10).collect())
    }

    pub fn air_date_utc(&self) -> Option<DateTime<Utc>> {
        air_date_utc(self.item)
    }

    pub fn monitored_in(&self, version_id: i64) -> bool {
        self.item.monitored_in.contains(&version_id)
    }

    pub fn has_aired(&self, now: DateTime<Utc>) -> bool {
        self.air_date_utc().is_some_and(|d| d <= now)
    }
}

/// The season number of every season item, by id.
pub fn season_numbers(detail: &TitleDetail) -> BTreeMap<i64, i32> {
    detail.items.iter().filter(|i| i.kind == "season").map(|i| (i.id, i.number.unwrap_or(0))).collect()
}

/// Every episode of a series, in season and number order.
pub fn episodes(detail: &TitleDetail) -> Vec<EpisodeView<'_>> {
    let seasons = season_numbers(detail);
    let mut out: Vec<EpisodeView<'_>> = detail
        .items
        .iter()
        .filter(|i| i.kind == "episode")
        .map(|item| EpisodeView {
            item,
            season: item.parent_id.and_then(|p| seasons.get(&p).copied()).unwrap_or(0),
            number: item.number.unwrap_or(0),
        })
        .collect();
    out.sort_by_key(|e| (e.season, e.number));
    out
}

/// The season items of a series, in order.
pub fn seasons(detail: &TitleDetail) -> Vec<&Item> {
    let mut out: Vec<&Item> = detail.items.iter().filter(|i| i.kind == "season").collect();
    out.sort_by_key(|s| s.number.unwrap_or(0));
    out
}

/// The scene names stored with a series (`sceneNames`), with the season each is for.
pub fn scene_names(title: &Title) -> Vec<(String, Option<i32>)> {
    title
        .data
        .get("sceneNames")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|n| {
                    let name = n.get("title")?.as_str()?.to_string();
                    let season = n.get("season").and_then(Value::as_i64).and_then(|s| i32::try_from(s).ok());
                    Some((name, season))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Every name releases of a series may carry: its title, original title, alternate titles,
/// translations and the scene names.
pub fn names_of(title: &Title) -> Vec<String> {
    let mut names = vec![title.name.clone()];
    names.extend(text(&title.data, "originalTitle"));
    if let Some(list) = title.data.get("alternateTitles").and_then(Value::as_array) {
        names.extend(list.iter().filter_map(|a| {
            a.as_str()
                .map(str::to_string)
                .or_else(|| a.get("title").and_then(Value::as_str).map(str::to_string))
        }));
    }
    if let Some(list) = title.data.get("translations").and_then(Value::as_array) {
        names.extend(list.iter().filter_map(|t| t.get("title").and_then(Value::as_str).map(str::to_string)));
    }
    names.extend(scene_names(title).into_iter().map(|(n, _)| n));
    names.sort();
    names.dedup();
    names
}

/// The series as names are built from it.
pub fn naming_title(title: &Title) -> NamingTitle {
    let data = &title.data;
    let id = |link: &str, key: &str| {
        title
            .links
            .get(link)
            .and_then(|v| v.parse::<i32>().ok())
            .or_else(|| int(data, key).and_then(|v| i32::try_from(v).ok()))
            .unwrap_or(0)
    };
    NamingTitle {
        title: title.name.clone(),
        year: title.year.unwrap_or(0),
        original_title: text(data, "originalTitle"),
        certification: text(data, "certification"),
        imdb_id: title.links.get("imdb").cloned().or_else(|| text(data, "imdbId")),
        tmdb_id: id("tmdb", "tmdbId"),
        tvdb_id: id("tvdb", "tvdbId"),
        tvmaze_id: id("tvmaze", "tvMazeId"),
        series_type: SeriesType::of(title).naming(),
        genres: data
            .get("genres")
            .and_then(Value::as_array)
            .map(|g| g.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default(),
        ..Default::default()
    }
}

/// The episodes of a file as names are built from them.
pub fn naming_episodes(detail: &TitleDetail, items: &[i64]) -> Vec<NamingEpisode> {
    episodes(detail)
        .into_iter()
        .filter(|e| items.contains(&e.item.id))
        .map(|e| NamingEpisode {
            season_number: e.season,
            episode_number: e.number,
            absolute_episode_number: e.absolute(),
            title: e.item.name.clone(),
            air_date: e.air_date(),
        })
        .collect()
}

/// The metadata provider whose season and episode numbers a series has: the first of those it
/// was put together from. A migrated series that was not read again yet has Sonarr's, which
/// are TheTVDB's.
pub fn numbered_by(title: &Title) -> Option<String> {
    title
        .data
        .get("sources")
        .and_then(Value::as_array)
        .and_then(|sources| sources.first())
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| tvdb_id(title).map(|_| TVDB.to_string()))
}

/// The TVDB id of a series in the library.
pub fn tvdb_id(title: &Title) -> Option<i64> {
    title
        .links
        .get("tvdb")
        .and_then(|v| v.parse().ok())
        .or_else(|| int(&title.data, "tvdbId"))
        .filter(|v| *v > 0)
}
