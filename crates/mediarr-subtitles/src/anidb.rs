//! The ids anime is looked up by at the providers that need them: AniDB's for an episode
//! (AnimeTosho by AniDB episode id; Jimaku and TsukiHime by AniDB episode number) and
//! AniList's for a series season or a film (Jimaku and TsukiHime). The AniDB series is found
//! from its TVDB id and season in the Anime-Lists mapping; the episode id is asked of AniDB's
//! HTTP API with the client the user registered there (200 calls a day). The AniList id is
//! read from the anime-lists project of Fribb, by AniDB series or by the film's IMDb id.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mediarr_http::{HttpClient, ReadAllowlist, Request};
use serde_json::Value;

use crate::settings::AnidbIntegration;
use crate::video::Video;

const MAPPINGS_URL: &str = "https://raw.githubusercontent.com/Anime-Lists/anime-lists/master/anime-list.xml";
const API_URL: &str = "http://api.anidb.net:9001/httpapi";
const ANILIST_IDS_URL: &str =
    "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-mini.json";
const DAY: Duration = Duration::from_secs(24 * 3600);
const DAILY_LIMIT: u32 = 200;

/// One `<anime>` of the mapping list.
#[derive(Debug, Clone)]
struct Anime {
    anidb_id: i64,
    tvdb_id: String,
    default_season: String,
    episode_offset: i32,
    /// `(tvdb season, offset, text)` of each `<mapping>`.
    mappings: Vec<(String, i32, String)>,
}

/// The AniList ids, by the AniDB series and by the IMDb id of a film.
#[derive(Debug, Default)]
struct AniListIds {
    by_anidb: HashMap<i64, i64>,
    by_imdb: HashMap<String, i64>,
}

/// What is kept between searches.
#[derive(Debug, Default)]
pub struct Cache {
    mappings: Option<(Instant, Vec<Anime>)>,
    anilist: Option<(Instant, Arc<AniListIds>)>,
    /// Episode number (as AniDB writes it) to episode id, per AniDB series.
    episodes: HashMap<i64, (Instant, Vec<(String, i64)>)>,
    /// The API calls of the current day.
    calls: (Option<Instant>, u32),
    /// AniDB banned the client or the quota ran out: no calls until then.
    throttled_until: Option<Instant>,
}

fn client(http: &HttpClient, url: &str) -> Result<HttpClient, String> {
    let origin = mediarr_http::Url::parse(url).map_err(|e| e.to_string())?.origin().ascii_serialization();
    http.for_service("subtitles:anidb", &origin, ReadAllowlist::builder("AniDB").get("read", ".*").build())
        .map_err(|e| e.to_string())
}

fn parse_mappings(xml: &str) -> Result<Vec<Anime>, String> {
    let doc =
        roxmltree::Document::parse(xml).map_err(|e| format!("the anime list could not be read: {e}"))?;
    let mut out = Vec::new();
    for anime in doc.descendants().filter(|n| n.has_tag_name("anime")) {
        let Some(anidb_id) = anime.attribute("anidbid").and_then(|a| a.parse().ok()) else { continue };
        let mappings = anime
            .descendants()
            // AniDB's specials (S1, S2) are numbered apart from its episodes, so their numbers
            // are of use to specials only.
            .filter(|n| {
                n.has_tag_name("mapping")
                    && (n.attribute("anidbseason") != Some("0") || n.attribute("tvdbseason") == Some("0"))
            })
            .map(|m| {
                (
                    m.attribute("tvdbseason").unwrap_or_default().to_string(),
                    m.attribute("offset").and_then(|o| o.parse().ok()).unwrap_or(0),
                    m.text().unwrap_or_default().to_string(),
                )
            })
            .collect();
        out.push(Anime {
            anidb_id,
            tvdb_id: anime.attribute("tvdbid").unwrap_or_default().to_string(),
            default_season: anime.attribute("defaulttvdbseason").unwrap_or_default().to_string(),
            episode_offset: anime.attribute("episodeoffset").and_then(|o| o.parse().ok()).unwrap_or(0),
            mappings,
        });
    }
    Ok(out)
}

/// The AniDB series, its episode number and the season's offset for a TVDB episode.
fn show_information(list: &[Anime], tvdb_id: i64, season: i32, episode: i32) -> Option<(i64, i32, i32)> {
    let (tvdb_id, season_text) = (tvdb_id.to_string(), season.to_string());
    let mut animes: Vec<&Anime> =
        list.iter().filter(|a| a.tvdb_id == tvdb_id && a.default_season == season_text).collect();
    if animes.is_empty() {
        let mut found = None;
        for special in list.iter().filter(|a| a.tvdb_id == tvdb_id && a.default_season == "a") {
            let offset =
                special.mappings.iter().find(|(s, _, _)| *s == season_text).map(|(_, o, _)| *o).unwrap_or(0);
            found = Some((special.anidb_id, offset));
        }
        let (anidb_id, offset) = found?;
        return Some((anidb_id, episode - offset, offset));
    }
    animes.sort_by_key(|a| a.episode_offset);
    let (mut anidb_id, mut offset) = (None, 0);
    for anime in animes {
        for (_, _, text) in anime.mappings.iter().filter(|(season, _, _)| *season == season_text) {
            for reference in text.split(';').filter(|r| !r.is_empty()) {
                let Some((anidb_episode, tvdb_part)) = reference.split_once('-') else { continue };
                if tvdb_part.split('+').any(|e| e.trim().parse::<i32>().ok() == Some(episode))
                    && let Ok(number) = anidb_episode.trim().parse::<i32>()
                {
                    return Some((anime.anidb_id, number, 0));
                }
            }
        }
        if episode > anime.episode_offset {
            anidb_id = Some(anime.anidb_id);
            offset = anime.episode_offset;
        }
    }
    anidb_id.map(|id| (id, episode - offset, offset))
}

async fn mappings(http: &HttpClient, cache: &tokio::sync::Mutex<Cache>) -> Result<Vec<Anime>, String> {
    {
        let cache = cache.lock().await;
        if let Some((at, list)) = &cache.mappings
            && at.elapsed() < DAY
        {
            return Ok(list.clone());
        }
    }
    let request = Request::get(MAPPINGS_URL).map_err(|e| e.to_string())?.timeout(Duration::from_secs(30));
    let response = client(http, MAPPINGS_URL)?.execute(request).await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("the anime list answered {}", response.status()));
    }
    let text = response.text().await.map_err(|e| e.to_string())?;
    let list = parse_mappings(&text)?;
    cache.lock().await.mappings = Some((Instant::now(), list.clone()));
    Ok(list)
}

async fn episode_id(
    http: &HttpClient,
    cache: &tokio::sync::Mutex<Cache>,
    settings: &AnidbIntegration,
    series: i64,
    number: i32,
) -> Result<Option<i64>, String> {
    let wanted = number.to_string();
    {
        let mut cache = cache.lock().await;
        if let Some((at, episodes)) = cache.episodes.get(&series)
            && at.elapsed() < DAY
        {
            return Ok(episodes.iter().find(|(n, _)| *n == wanted).map(|(_, id)| *id));
        }
        if cache.throttled_until.is_some_and(|until| Instant::now() < until) {
            return Ok(None);
        }
        if cache.calls.0.is_none_or(|start| start.elapsed() >= DAY) {
            cache.calls = (Some(Instant::now()), 0);
        }
        if cache.calls.1 >= DAILY_LIMIT {
            cache.throttled_until = cache.calls.0.map(|start| start + DAY);
            return Err("the daily AniDB API request limit is reached".into());
        }
        cache.calls.1 += 1;
    }
    let version = if settings.client_version.trim().is_empty() {
        "1".to_string()
    } else {
        settings.client_version.trim().to_string()
    };
    let request = Request::get(API_URL)
        .map_err(|e| e.to_string())?
        .query(&[
            ("request", "anime"),
            ("client", settings.client.trim()),
            ("clientver", version.as_str()),
            ("protover", "1"),
            ("aid", series.to_string().as_str()),
        ])
        .timeout(Duration::from_secs(10));
    let response = client(http, API_URL)?.execute(request).await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("AniDB answered {}", response.status()));
    }
    let text = response.text().await.map_err(|e| e.to_string())?;
    let doc =
        roxmltree::Document::parse(&text).map_err(|e| format!("AniDB's answer could not be read: {e}"))?;
    let root = doc.root_element();
    match root.attribute("code") {
        Some("500") => {
            cache.lock().await.throttled_until = Some(Instant::now() + DAY);
            return Err("AniDB API abuse detected: the client is banned for now".into());
        }
        Some("302") => return Err("AniDB API client error: the client is disabled or does not exist".into()),
        _ => {}
    }
    let Some(list) = root.children().find(|n| n.has_tag_name("episodes")) else {
        return Err("AniDB's answer holds no episodes".into());
    };
    let episodes: Vec<(String, i64)> = list
        .children()
        .filter(|n| n.has_tag_name("episode"))
        .filter_map(|e| {
            let id = e.attribute("id")?.parse().ok()?;
            let number = e.children().find(|c| c.has_tag_name("epno"))?.text()?.trim().to_string();
            Some((number, id))
        })
        .collect();
    let found = episodes.iter().find(|(n, _)| *n == wanted).map(|(_, id)| *id);
    cache.lock().await.episodes.insert(series, (Instant::now(), episodes));
    Ok(found)
}

fn parse_anilist_ids(json: &str) -> Result<AniListIds, String> {
    let list: Vec<Value> =
        serde_json::from_str(json).map_err(|e| format!("the AniList id list could not be read: {e}"))?;
    let mut ids = AniListIds::default();
    for anime in list {
        let Some(anilist) = anime["anilist_id"].as_i64() else { continue };
        if let Some(anidb) = anime["anidb_id"].as_i64() {
            ids.by_anidb.insert(anidb, anilist);
        }
        // Series share their IMDb id across seasons and specials, so only a film is found by
        // it.
        if anime["type"].as_str() == Some("MOVIE") {
            for imdb in anime["imdb_id"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                ids.by_imdb.entry(imdb.to_string()).or_insert(anilist);
            }
        }
    }
    Ok(ids)
}

async fn anilist_ids(
    http: &HttpClient,
    cache: &tokio::sync::Mutex<Cache>,
) -> Result<Arc<AniListIds>, String> {
    {
        let cache = cache.lock().await;
        if let Some((at, ids)) = &cache.anilist
            && at.elapsed() < DAY
        {
            return Ok(ids.clone());
        }
    }
    let request = Request::get(ANILIST_IDS_URL).map_err(|e| e.to_string())?.timeout(Duration::from_secs(30));
    let response = client(http, ANILIST_IDS_URL)?.execute(request).await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("the AniList id list answered {}", response.status()));
    }
    let text = response.text().await.map_err(|e| e.to_string())?;
    let ids = Arc::new(parse_anilist_ids(&text)?);
    cache.lock().await.anilist = Some((Instant::now(), ids.clone()));
    Ok(ids)
}

/// The AniList id of the video: of the AniDB series its season belongs to, or of the film.
async fn refine_anilist(
    http: &HttpClient,
    cache: &tokio::sync::Mutex<Cache>,
    video: &mut Video,
) -> Result<(), String> {
    if video.is_movie() {
        let Some(imdb) = video.imdb_id.clone().filter(|_| video.anilist_id.is_none()) else {
            return Ok(());
        };
        video.anilist_id = anilist_ids(http, cache).await?.by_imdb.get(&imdb).copied();
    } else if let Some(series) = video.anidb_id {
        // The season's own id comes first: one the library has for the series names its
        // first season.
        if let Some(id) = anilist_ids(http, cache).await?.by_anidb.get(&series) {
            video.anilist_id = Some(*id);
        }
    }
    Ok(())
}

/// Fills in the AniDB series, episode id and season offset of an episode the library knows
/// by its TVDB id, and the AniList id of an episode or a film. Nothing changes when the lists
/// do not have it. AniDB itself is asked only when the user turned it on.
pub async fn refine(
    http: &HttpClient,
    cache: &tokio::sync::Mutex<Cache>,
    settings: &AnidbIntegration,
    video: &mut Video,
) -> Result<(), String> {
    let mut episode_of_series = None;
    if video.is_episode()
        && video.anidb_id.is_none()
        && let (Some(tvdb), Some(episode)) = (video.series_tvdb_id, video.episode)
    {
        let season = video.season.unwrap_or(0);
        let list = mappings(http, cache).await?;
        if let Some((series, number, offset)) = show_information(&list, tvdb, season, episode) {
            video.anidb_id = Some(series);
            video.anidb_season_offset = Some(-offset);
            video.anidb_episode = Some(number);
            episode_of_series = Some((series, number));
        }
    }
    let anilist = refine_anilist(http, cache, video).await;
    if let Some((series, number)) = episode_of_series
        && video.anidb_episode_id.is_none()
        && settings.enabled
        && !settings.client.trim().is_empty()
    {
        video.anidb_episode_id = episode_id(http, cache, settings, series, number).await?;
    }
    anilist
}
