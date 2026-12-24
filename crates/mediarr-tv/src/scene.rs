//! The scene's view of a series (upstream Sonarr's `DataAugmentation`: `SceneMappingService`
//! and `XemService`), without any Servarr host: the names and numbering the release scene
//! uses come from TheXEM, and those of anime from the anime-lists, both through the metadata
//! gateway and its cache.
//!
//! What is learned is kept with the series: the scene names and the anime mappings in the
//! title's data (`sceneNames`, `animeMappings`, `useSceneNumbering`), the scene numbers of an
//! episode in its data (`sceneSeasonNumber`, `sceneEpisodeNumber`, `sceneAbsoluteNumber`,
//! `unverifiedSceneNumbering`). A number a person set (`sceneOverride`) is never replaced.

use std::collections::{BTreeMap, HashMap, HashSet};

use mediarr_core::commands::CommandContext;
use mediarr_core::media::library::{ItemChange, TitleChange};
use mediarr_core::{Core, Error, Result};
use mediarr_metadata::Gateway;
use mediarr_metadata::gateway::Mappings;
use mediarr_metadata::model::{Outcome, SceneNumber};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::data::{self, EpisodeView};
use crate::{MEDIA_TYPE, TITLE_DATA};

/// The scene numbers a person sets for an episode; all left out takes the person's numbers
/// away again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = SeriesSceneOverride)]
pub struct SceneOverride {
    #[serde(default)]
    pub scene_season_number: Option<i32>,
    #[serde(default)]
    pub scene_episode_number: Option<i32>,
    #[serde(default)]
    pub scene_absolute_number: Option<i32>,
}

/// One scene name of a series, as the interface shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesSceneName)]
pub struct SceneName {
    pub title: String,
    #[schema(required = true)]
    pub season: Option<i32>,
    pub source: String,
}

/// The source of the names that come from the anime-lists: their seasons are TVDB's, those of
/// every other source the scene's.
pub const ANIME_LISTS: &str = "anime-lists";

const SCENE_KEYS: [&str; 4] =
    ["sceneSeasonNumber", "sceneEpisodeNumber", "sceneAbsoluteNumber", "unverifiedSceneNumbering"];

fn gateway(core: &Core) -> Result<std::sync::Arc<Gateway>> {
    core.service::<Gateway>().ok_or_else(|| Error::Internal("the metadata service is not running".into()))
}

/// Reads the scene mappings of every series again (upstream's `UpdateSceneMappingCommand`).
pub async fn update_all(ctx: &CommandContext, core: &Core) -> Result<String> {
    let mut updated = 0;
    let mut failed = 0;
    let mut stopped = String::new();
    let ids = core.library().title_ids(MEDIA_TYPE).await?;
    for (index, &title_id) in ids.iter().enumerate() {
        if ctx.is_cancelled() {
            stopped = format!(", stopped after {index} of {}", ids.len());
            break;
        }
        if index > 0 && index.is_multiple_of(10) {
            ctx.progress(format!("Reading scene mappings, {index} of {} series done", ids.len())).await;
        }
        match update_title(core, title_id).await {
            Ok(true) => updated += 1,
            Ok(false) => {}
            Err(error) => {
                failed += 1;
                tracing::debug!(title_id, %error, "the scene mappings of a series could not be read");
            }
        }
    }
    Ok(format!(
        "Updated the scene mappings of {updated} series{}{stopped}",
        if failed > 0 { format!(", {failed} could not be read") } else { String::new() }
    ))
}

/// Reads the scene names and numbering of one series and keeps them with it. Says whether
/// anything changed.
pub async fn update_title(core: &Core, title_id: i64) -> Result<bool> {
    let detail = core.library().get_title(title_id).await?;
    let Some(tvdb) = data::tvdb_id(&detail.title) else {
        return Ok(false);
    };
    let (mappings, freshness) = gateway(core)?
        .mappings(MEDIA_TYPE, "tvdb", &tvdb.to_string())
        .await
        .map_err(|e| Error::Conflict(e.to_string()))?;
    let unanswered = |provider: &str| {
        freshness.sources.iter().any(|r| {
            r.provider == provider
                && matches!(r.outcome, Outcome::Unreachable | Outcome::RateLimited | Outcome::KeyRejected)
        })
    };
    let kept = Kept { scene: unanswered(THEXEM), anime: unanswered(ANIME_LISTS_PROVIDER) };
    store(core, title_id, &mappings, kept).await
}

/// The sources of the mappings among the metadata providers.
const THEXEM: &str = "thexem";
const ANIME_LISTS_PROVIDER: &str = "animelists";

/// What stays as the series has it, because its source did not answer.
#[derive(Debug, Clone, Copy, Default)]
struct Kept {
    scene: bool,
    anime: bool,
}

/// The names the scene and AniDB give a series, with the season each is for.
fn names_of(mappings: &Mappings, tvdb: i64) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut seen = HashSet::new();
    for name in &mappings.scene_names {
        if seen.insert((name.title.to_lowercase(), name.season)) {
            out.push(json!({ "title": name.title, "season": name.season, "source": name.source }));
        }
    }
    for entry in mappings.anime.iter().filter(|e| e.tvdb == Some(tvdb)) {
        let Some(name) = entry.name.as_ref().filter(|n| !n.trim().is_empty()) else { continue };
        let season = if entry.absolute { None } else { entry.tvdb_season };
        if seen.insert((name.to_lowercase(), season)) {
            out.push(json!({ "title": name, "season": season, "source": ANIME_LISTS, "anidb": entry.anidb }));
        }
    }
    out
}

/// How AniDB entries of an anime map to its TVDB seasons.
fn anime_of(mappings: &Mappings, tvdb: i64) -> Vec<Value> {
    mappings
        .anime
        .iter()
        .filter(|e| e.tvdb == Some(tvdb))
        .map(|e| {
            json!({
                "anidb": e.anidb,
                "name": e.name,
                "tvdbSeason": e.tvdb_season,
                "absolute": e.absolute,
                "episodeOffset": e.episode_offset,
                "seasons": e.mappings.iter().map(|m| json!({
                    "anidbSeason": m.anidb_season,
                    "tvdbSeason": m.tvdb_season,
                    "start": m.start,
                    "end": m.end,
                    "offset": m.offset,
                    "episodes": m.episodes.iter().map(|x| json!({ "anidb": x.anidb, "tvdb": x.others })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// Keeps what the mappings say with the series and its episodes.
pub async fn apply(core: &Core, title_id: i64, mappings: &Mappings) -> Result<bool> {
    store(core, title_id, mappings, Kept::default()).await
}

async fn store(core: &Core, title_id: i64, mappings: &Mappings, kept: Kept) -> Result<bool> {
    let writing = TITLE_DATA.lock().await;
    let detail = core.library().get_title(title_id).await?;
    let tvdb = data::tvdb_id(&detail.title).unwrap_or(0);
    let mut title_data = detail.title.data.clone();
    let mut names = names_of(mappings, tvdb);
    let old_names = title_data.get("sceneNames").and_then(Value::as_array).into_iter().flatten();
    names.extend(
        old_names
            .filter(|n| {
                if n.get("source").and_then(Value::as_str) == Some(ANIME_LISTS) {
                    kept.anime
                } else {
                    kept.scene
                }
            })
            .filter(|n| !names.contains(n))
            .cloned()
            .collect::<Vec<_>>(),
    );
    let names = Value::Array(names);
    let anime = match title_data.get("animeMappings") {
        Some(old) if kept.anime => old.clone(),
        _ => Value::Array(anime_of(mappings, tvdb)),
    };
    let numbered = if kept.scene {
        data::flag(&title_data, "useSceneNumbering")
    } else {
        !mappings.scene_numbers.is_empty()
    };
    let mut changed = false;
    if title_data.get("sceneNames") != Some(&names)
        || title_data.get("animeMappings") != Some(&anime)
        || data::flag(&title_data, "useSceneNumbering") != numbered
    {
        title_data["sceneNames"] = names;
        title_data["animeMappings"] = anime;
        title_data["useSceneNumbering"] = json!(numbered);
        core.library()
            .update_title(title_id, TitleChange { data: Some(title_data), ..Default::default() })
            .await?;
        changed = true;
    }
    drop(writing);
    if kept.scene {
        return Ok(changed);
    }
    let episodes = data::episodes(&detail);
    let numbers = scene_numbers(&episodes, &mappings.scene_numbers);
    let mut changes = Vec::new();
    for episode in &episodes {
        if data::flag(&episode.item.data, "sceneOverride") {
            continue;
        }
        let mut next = episode.item.data.clone();
        let Some(object) = next.as_object_mut() else { continue };
        for key in SCENE_KEYS {
            object.remove(key);
        }
        if let Some(found) = numbers.get(&episode.item.id) {
            if let Some(season) = found.season {
                object.insert("sceneSeasonNumber".into(), json!(season));
            }
            if let Some(number) = found.episode {
                object.insert("sceneEpisodeNumber".into(), json!(number));
            }
            if let Some(absolute) = found.absolute {
                object.insert("sceneAbsoluteNumber".into(), json!(absolute));
            }
            if found.unverified {
                object.insert("unverifiedSceneNumbering".into(), json!(true));
            }
        }
        if next != episode.item.data {
            changes.push(ItemChange { id: episode.item.id, data: Some(next), ..Default::default() });
        }
    }
    if !changes.is_empty() {
        core.library().update_items(title_id, &changes).await?;
        changed = true;
    }
    Ok(changed)
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Found {
    season: Option<i32>,
    episode: Option<i32>,
    absolute: Option<i32>,
    unverified: bool,
}

/// The scene numbers of each episode: those TheXEM maps, and for the episodes after the last
/// mapped ones the numbers that follow on (upstream's `XemService.ExtrapolateMappings`).
fn scene_numbers(episodes: &[EpisodeView<'_>], mappings: &[SceneNumber]) -> HashMap<i64, Found> {
    let mut out: HashMap<i64, Found> = HashMap::new();
    if mappings.is_empty() {
        return out;
    }
    for mapping in mappings {
        if mapping.scene_season == 0 && mapping.scene_episode == 0 && mapping.scene_absolute.unwrap_or(0) == 0
        {
            continue;
        }
        let Some(episode) =
            episodes.iter().find(|e| e.season == mapping.season && e.number == mapping.episode)
        else {
            continue;
        };
        out.insert(
            episode.item.id,
            Found {
                season: Some(mapping.scene_season),
                episode: Some(mapping.scene_episode),
                absolute: mapping.scene_absolute,
                unverified: false,
            },
        );
    }
    let any_scene = out.values().any(|f| f.episode.is_some() && f.season != Some(0));
    if !any_scene {
        return out;
    }
    let mapped_seasons: HashSet<i32> =
        episodes.iter().filter(|e| e.season != 0 && out.contains_key(&e.item.id)).map(|e| e.season).collect();
    let mut scene_episodes: HashMap<i32, HashSet<i32>> = HashMap::new();
    let mut first_tvdb: BTreeMap<i32, i32> = BTreeMap::new();
    for m in mappings {
        scene_episodes.entry(m.scene_season).or_default().insert(m.scene_episode);
        let first = first_tvdb.entry(m.season).or_insert(m.episode);
        *first = (*first).min(m.episode);
    }
    let last_scene_season = mappings.iter().map(|m| m.scene_season).max().unwrap_or(0);
    let last_tvdb_season = mappings.iter().map(|m| m.season).max().unwrap_or(0);
    let mut unverified: HashSet<i64> = HashSet::new();
    for episode in episodes.iter().filter(|e| e.season != 0 && !out.contains_key(&e.item.id)) {
        if mapped_seasons.contains(&episode.season) {
            let after_first = first_tvdb.get(&episode.season).is_some_and(|f| *f <= episode.number);
            let taken = scene_episodes.get(&episode.season).is_some_and(|s| s.contains(&episode.number));
            if after_first || taken {
                unverified.insert(episode.item.id);
            }
        } else if last_scene_season != last_tvdb_season && episode.season > last_tvdb_season {
            unverified.insert(episode.item.id);
        }
    }
    for episode in episodes.iter().filter(|e| unverified.contains(&e.item.id)) {
        let mut found = Found { unverified: true, ..Default::default() };
        if episode.season >= last_tvdb_season {
            let in_season: Vec<&SceneNumber> =
                mappings.iter().filter(|m| m.season == episode.season).collect();
            if in_season.iter().any(|m| m.episode >= episode.number) {
                out.insert(episode.item.id, found);
                continue;
            }
            if let Some(last) = in_season.iter().max_by_key(|m| m.episode) {
                let last_of_scene_season = mappings
                    .iter()
                    .filter(|m| m.scene_season == last.scene_season)
                    .max_by_key(|m| m.scene_episode);
                if last_of_scene_season.is_some_and(|m| m.season != 0) {
                    let offset = episode.number - last.episode;
                    found.season = Some(last.scene_season);
                    found.episode = Some(last.scene_episode + offset);
                    found.absolute = last.scene_absolute.map(|a| a + offset);
                }
            } else if last_tvdb_season != last_scene_season {
                found.season = Some(last_scene_season + (episode.season - last_tvdb_season));
                found.episode = Some(episode.number);
            }
        }
        out.insert(episode.item.id, found);
    }
    out
}

/// Sets the scene numbers of an episode by hand, or takes them back to what the scene says.
pub async fn set_override(
    core: &Core,
    title_id: i64,
    episode_id: i64,
    numbers: &SceneOverride,
) -> Result<()> {
    let detail = core.library().get_title(title_id).await?;
    if detail.title.media_type != MEDIA_TYPE {
        return Err(Error::invalid("that title is not a series"));
    }
    let episode = detail
        .items
        .iter()
        .find(|i| i.id == episode_id && i.kind == "episode")
        .ok_or_else(|| Error::not_found(format!("episode {episode_id} of series {title_id}")))?;
    for value in [numbers.scene_season_number, numbers.scene_episode_number, numbers.scene_absolute_number]
        .into_iter()
        .flatten()
    {
        if value < 0 {
            return Err(Error::invalid("scene numbers are not negative"));
        }
    }
    let mut next = episode.data.clone();
    let Some(object) = next.as_object_mut() else {
        return Err(Error::Internal("the data of an episode is not an object".into()));
    };
    let clear = numbers == &SceneOverride::default();
    for key in SCENE_KEYS {
        object.remove(key);
    }
    object.remove("sceneOverride");
    if !clear {
        object.insert("sceneOverride".into(), json!(true));
        if let Some(season) = numbers.scene_season_number {
            object.insert("sceneSeasonNumber".into(), json!(season));
        }
        if let Some(number) = numbers.scene_episode_number {
            object.insert("sceneEpisodeNumber".into(), json!(number));
        }
        if let Some(absolute) = numbers.scene_absolute_number {
            object.insert("sceneAbsoluteNumber".into(), json!(absolute));
        }
    }
    core.library()
        .update_items(title_id, &[ItemChange { id: episode_id, data: Some(next), ..Default::default() }])
        .await?;
    if clear && let Err(error) = update_title(core, title_id).await {
        tracing::debug!(%error, "the scene numbering of a series could not be read again");
    }
    Ok(())
}

/// Whether a series is numbered by the scene: TheXEM maps it, or a person set numbers.
pub fn uses_scene_numbering(detail: &mediarr_core::media::library::TitleDetail) -> bool {
    data::flag(&detail.title.data, "useSceneNumbering")
        || detail.items.iter().any(|i| data::flag(&i.data, "sceneOverride"))
}

/// The scene names of a series.
pub fn names(title: &mediarr_core::media::library::Title) -> Vec<SceneName> {
    title
        .data
        .get("sceneNames")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|n| {
                    Some(SceneName {
                        title: n.get("title")?.as_str()?.to_string(),
                        season: n.get("season").and_then(Value::as_i64).and_then(|s| i32::try_from(s).ok()),
                        source: n.get("source").and_then(Value::as_str).unwrap_or("scene").to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// An AniDB entry of an anime as kept with the series.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimeMapping {
    pub name: Option<String>,
    pub tvdb_season: Option<i32>,
    pub absolute: bool,
    pub episode_offset: i32,
}

/// The AniDB entries kept with a series.
pub fn anime_mappings(title: &mediarr_core::media::library::Title) -> Vec<AnimeMapping> {
    title
        .data
        .get("animeMappings")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|m| AnimeMapping {
                    name: m.get("name").and_then(Value::as_str).map(str::to_string),
                    tvdb_season: m
                        .get("tvdbSeason")
                        .and_then(Value::as_i64)
                        .and_then(|s| i32::try_from(s).ok()),
                    absolute: m.get("absolute").and_then(Value::as_bool).unwrap_or(false),
                    episode_offset: m
                        .get("episodeOffset")
                        .and_then(Value::as_i64)
                        .and_then(|s| i32::try_from(s).ok())
                        .unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default()
}
