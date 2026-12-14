//! How releases of series are found and matched (upstream Sonarr's `ReleaseSearchService`,
//! `SceneMappingService` and `ParsingService.GetEpisodes`): the searches for an episode, a
//! season, a whole series, daily and anime episodes, and the episodes a release holds, by
//! scene numbering, air date, absolute number and the anime-lists.

use std::collections::BTreeMap;

use chrono::Utc;
use mediarr_core::media::library::{Title, TitleDetail};
use mediarr_indexers::search::{SearchQuery, SearchType};
use mediarr_releases::ReleaseKind;
use mediarr_releases::decision::{SceneMappingInfo, SearchScope};
use mediarr_releases::parser::clean_title_for;
use mediarr_releases::parser::model::{ParsedEpisode, ParsedRelease};
use mediarr_releases::search::SearchPlanner;

use crate::data::{self, EpisodeView, SeriesType};
use crate::scene;

/// The most single episodes searched one by one in a search for a whole season of anime or
/// of specials.
const MOST_SINGLE_SEARCHES: usize = 25;

#[derive(Debug, Default, Clone, Copy)]
pub struct SeriesPlanner;

fn clean(name: &str) -> String {
    clean_title_for(ReleaseKind::Episode, name)
}

/// The season a release name is for when the name it gives the series is one the scene uses
/// for one season only (upstream's season-specific scene mappings). `Some(None)` for a name
/// of the whole series; `None` when the name is not one of the series' at all.
pub fn named_season(title: &Title, series_title: &str) -> Option<Option<i32>> {
    let wanted = clean(series_title);
    if wanted.is_empty() {
        return None;
    }
    let mut whole = false;
    for (name, season) in data::scene_names(title) {
        if clean(&name) == wanted {
            match season {
                Some(season) if season >= 0 => return Some(Some(season)),
                _ => whole = true,
            }
        }
    }
    if whole || data::names_of(title).iter().any(|n| clean(n) == wanted) {
        return Some(None);
    }
    None
}

/// Whether a release names the series: by its TVDB id or by any of its names.
pub fn is_of_series(title: &Title, parsed: &ParsedEpisode, release_tvdb: i64) -> bool {
    if release_tvdb > 0 && data::tvdb_id(title) == Some(release_tvdb) {
        return true;
    }
    named_season(title, &parsed.series_title).is_some()
        || parsed.series_title_info.all_titles.iter().any(|t| named_season(title, t).is_some())
}

/// The episodes a parsed release holds, and where the numbering it was read by came from;
/// an error saying why none were found.
pub fn episodes_of(
    detail: &TitleDetail,
    parsed: &ParsedEpisode,
) -> Result<(Vec<i64>, Option<SceneMappingInfo>), String> {
    let title = &detail.title;
    let episodes = data::episodes(detail);
    let series_type = SeriesType::of(title);
    let scene = scene::uses_scene_numbering(detail);
    let season_named = named_season(title, &parsed.series_title).flatten();
    let info = |origin: &str| Some(SceneMappingInfo { origin: origin.into(), comment: None });

    // Daily episodes, by their air date.
    if let Some(air) = parsed.air_date.as_deref() {
        let mut found: Vec<&EpisodeView<'_>> =
            episodes.iter().filter(|e| e.air_date().as_deref() == Some(air)).collect();
        if let Some(part) = parsed.daily_part
            && found.len() > 1
        {
            found.sort_by_key(|e| e.number);
            let index = usize::try_from(part - 1).unwrap_or(0);
            found = found.get(index).map(|e| vec![*e]).unwrap_or_default();
        }
        return match found.as_slice() {
            [] => Err(format!("No episode aired on {air}")),
            some => Ok((some.iter().map(|e| e.item.id).collect(), None)),
        };
    }

    // A whole season.
    if parsed.full_season {
        let season = season_named.unwrap_or(parsed.season_number);
        let by_scene: Vec<i64> = if scene {
            episodes.iter().filter(|e| e.scene_season() == Some(season)).map(|e| e.item.id).collect()
        } else {
            Vec::new()
        };
        if !by_scene.is_empty() {
            return Ok((by_scene, info("scene")));
        }
        let found: Vec<i64> = episodes.iter().filter(|e| e.season == season).map(|e| e.item.id).collect();
        if found.is_empty() {
            return Err(format!("Season {season} is not of {}", title.name));
        }
        return Ok((found, if scene { info("tvdb") } else { None }));
    }

    // Anime and others numbered from the first episode on.
    if !parsed.absolute_episode_numbers.is_empty()
        && (series_type == SeriesType::Anime || parsed.episode_numbers.is_empty())
    {
        let mut found = Vec::new();
        let mut origin = None;
        for absolute in &parsed.absolute_episode_numbers {
            // A name the anime-lists give one season counts from that season's start.
            if let Some(season) = season_named
                && let Some(offset) = scene::anime_mappings(title)
                    .iter()
                    .find(|m| m.tvdb_season == Some(season) && !m.absolute)
                    .map(|m| m.episode_offset)
                && let Some(e) = episodes.iter().find(|e| e.season == season && e.number == absolute + offset)
            {
                found.push(e.item.id);
                origin = Some("scene");
                continue;
            }
            let by_scene =
                scene.then(|| episodes.iter().find(|e| e.scene_absolute() == Some(*absolute))).flatten();
            if let Some(e) = by_scene {
                found.push(e.item.id);
                origin = Some("scene");
                continue;
            }
            if let Some(e) = episodes.iter().find(|e| e.absolute() == Some(*absolute)) {
                found.push(e.item.id);
                origin.get_or_insert("tvdb");
            }
        }
        if !found.is_empty() {
            found.dedup();
            return Ok((found, origin.filter(|_| scene).and_then(info)));
        }
        if parsed.episode_numbers.is_empty() {
            return Err(format!(
                "No episode of {} has the absolute number {}",
                title.name,
                parsed.absolute_episode_numbers.iter().map(i32::to_string).collect::<Vec<_>>().join(", ")
            ));
        }
    }

    // Season and episode numbers: the scene's first when the series is numbered by it.
    if !parsed.episode_numbers.is_empty() {
        let season = season_named.unwrap_or(parsed.season_number);
        if scene {
            let found: Vec<i64> = parsed
                .episode_numbers
                .iter()
                .filter_map(|n| {
                    episodes
                        .iter()
                        .find(|e| e.scene_season() == Some(season) && e.scene_episode() == Some(*n))
                        .map(|e| e.item.id)
                })
                .collect();
            if !found.is_empty() {
                return Ok((found, info("scene")));
            }
        }
        let found: Vec<i64> = parsed
            .episode_numbers
            .iter()
            .filter_map(|n| episodes.iter().find(|e| e.season == season && e.number == *n).map(|e| e.item.id))
            .collect();
        if !found.is_empty() {
            return Ok((found, if scene { info("tvdb") } else { None }));
        }
        return Err(format!(
            "{} has no episode S{season:02}E{}",
            title.name,
            parsed.episode_numbers.iter().map(|n| format!("{n:02}")).collect::<Vec<_>>().join("E")
        ));
    }

    // A special named by its title.
    if parsed.is_possible_special_episode()
        && let Some(tokens) = parsed.release_tokens.as_deref()
    {
        let tokens = clean(tokens);
        if let Some(e) = episodes.iter().filter(|e| e.season == 0).find(|e| {
            let name = clean(&e.item.name);
            !name.is_empty() && tokens.contains(&name)
        }) {
            return Ok((vec![e.item.id], None));
        }
    }
    Err(format!("Unable to identify episodes of {} in the release", title.name))
}

/// The number the scene gives an episode's season, else its own.
fn search_season(e: &EpisodeView<'_>, scene: bool) -> i32 {
    if scene { e.scene_season().unwrap_or(e.season) } else { e.season }
}

fn search_number(e: &EpisodeView<'_>, scene: bool) -> i32 {
    if scene { e.scene_episode().unwrap_or(e.number) } else { e.number }
}

fn search_absolute(e: &EpisodeView<'_>, scene: bool) -> Option<i32> {
    if scene { e.scene_absolute().or_else(|| e.absolute()) } else { e.absolute() }
}

/// What every search for the series asks the indexers.
fn base(detail: &TitleDetail, interactive: bool) -> SearchQuery {
    let title = &detail.title;
    let link = |key: &str| title.links.get(key).and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0);
    SearchQuery {
        kind: SearchType::Tv,
        term: Some(title.name.clone()),
        tvdb_id: data::tvdb_id(title),
        tmdb_id: link("tmdb"),
        tvmaze_id: link("tvmaze"),
        imdb_id: title.links.get("imdb").cloned().or_else(|| data::text(&title.data, "imdbId")),
        interactive,
        ..Default::default()
    }
}

/// The names the scene uses for one season of the series only: they are searched by name.
fn season_names(title: &Title, season: i32) -> Vec<String> {
    let mut out: Vec<String> = data::scene_names(title)
        .into_iter()
        .filter(|(name, s)| *s == Some(season) && clean(name) != clean(&title.name))
        .map(|(name, _)| name)
        .collect();
    out.sort();
    out.dedup();
    out
}

impl SeriesPlanner {
    fn episode_query(
        &self,
        detail: &TitleDetail,
        e: &EpisodeView<'_>,
        interactive: bool,
    ) -> Vec<SearchQuery> {
        let title = &detail.title;
        let scene = scene::uses_scene_numbering(detail);
        let series_type = SeriesType::of(title);
        let mut out = Vec::new();
        match series_type {
            SeriesType::Daily if e.season > 0 => {
                if let Some(air) = e.air_date().filter(|a| a.len() >= 10) {
                    let mut q = base(detail, interactive);
                    q.season = air[..4].parse().ok();
                    q.episode = Some(format!("{}/{}", &air[5..7], &air[8..10]));
                    out.push(q);
                    return out;
                }
            }
            SeriesType::Anime if e.season > 0 => {
                if let Some(absolute) = search_absolute(e, scene) {
                    // Anime is searched by name and absolute number, the ids would hide it.
                    let mut names = vec![title.name.clone()];
                    names.extend(season_names(title, search_season(e, scene)));
                    for name in names {
                        out.push(SearchQuery {
                            kind: SearchType::Tv,
                            term: Some(format!("{name} {absolute:02}")),
                            interactive,
                            anime: true,
                            ..Default::default()
                        });
                    }
                }
            }
            _ => {}
        }
        if e.season == 0 {
            // Specials are searched by their title as well (upstream's SpecialEpisodeSearch).
            if !e.item.name.trim().is_empty() && e.item.name != "TBA" {
                out.push(SearchQuery {
                    kind: SearchType::Tv,
                    term: Some(format!("{} {}", title.name, e.item.name)),
                    interactive,
                    ..Default::default()
                });
            }
        }
        let mut q = base(detail, interactive);
        q.season = Some(search_season(e, scene));
        q.episode = Some(search_number(e, scene).to_string());
        q.anime = series_type == SeriesType::Anime;
        out.push(q);
        out
    }

    fn season_queries(
        &self,
        detail: &TitleDetail,
        season: i32,
        members: &[&EpisodeView<'_>],
        interactive: bool,
    ) -> Vec<SearchQuery> {
        let title = &detail.title;
        let series_type = SeriesType::of(title);
        // One episode is searched as that episode (upstream).
        if let [single] = members {
            return self.episode_query(detail, single, interactive);
        }
        // Specials and daily seasons have no season packs to look for.
        if season == 0 || series_type == SeriesType::Daily {
            return members
                .iter()
                .take(MOST_SINGLE_SEARCHES)
                .flat_map(|e| self.episode_query(detail, e, interactive))
                .collect();
        }
        let anime = series_type == SeriesType::Anime;
        let mut out = Vec::new();
        let mut q = base(detail, interactive);
        q.season = Some(season);
        q.anime = anime;
        out.push(q);
        for name in season_names(title, season) {
            out.push(SearchQuery {
                kind: SearchType::Tv,
                term: Some(name),
                interactive,
                anime,
                ..Default::default()
            });
        }
        if series_type == SeriesType::Anime {
            // Anime batches are rare; the episodes are searched one by one too.
            out.extend(
                members
                    .iter()
                    .take(MOST_SINGLE_SEARCHES)
                    .flat_map(|e| self.episode_query(detail, e, interactive)),
            );
        }
        out
    }
}

impl SearchPlanner for SeriesPlanner {
    fn release_names(&self, title: &Title) -> Vec<String> {
        data::scene_names(title).into_iter().map(|(name, _)| name).collect()
    }

    fn expand(&self, detail: &TitleDetail, version_id: i64, asked: &[i64]) -> Option<Vec<i64>> {
        let episodes = data::episodes(detail);
        if asked.is_empty() {
            // The whole series: its monitored episodes that have aired (upstream's
            // SeriesSearchService searches the monitored seasons for them).
            let now = Utc::now();
            let season_on: Vec<i64> = data::seasons(detail)
                .iter()
                .filter(|s| s.monitored_in.contains(&version_id))
                .map(|s| s.id)
                .collect();
            let wanted: Vec<i64> = episodes
                .iter()
                .filter(|e| e.monitored_in(version_id) && e.has_aired(now))
                .filter(|e| e.item.parent_id.is_none_or(|p| season_on.contains(&p)))
                .map(|e| e.item.id)
                .collect();
            return Some(wanted);
        }
        let mut out = Vec::new();
        for id in asked {
            match detail.items.iter().find(|i| i.id == *id) {
                Some(item) if item.kind == "season" => {
                    out.extend(
                        episodes.iter().filter(|e| e.item.parent_id == Some(item.id)).map(|e| e.item.id),
                    );
                }
                Some(_) => out.push(*id),
                None => {}
            }
        }
        out.dedup();
        Some(out)
    }

    fn scope(&self, detail: &TitleDetail, asked: &[i64]) -> Option<SearchScope> {
        let scene = scene::uses_scene_numbering(detail);
        let series_type = SeriesType::of(&detail.title);
        let episodes = data::episodes(detail);
        let chosen: Vec<&EpisodeView<'_>> = episodes.iter().filter(|e| asked.contains(&e.item.id)).collect();
        let seasons: std::collections::BTreeSet<i32> =
            chosen.iter().map(|e| search_season(e, scene)).collect();
        Some(match (chosen.as_slice(), seasons.len()) {
            ([], _) => SearchScope::Title,
            // Daily episodes are found by their date, which no scope says.
            (_, _) if series_type == SeriesType::Daily => SearchScope::Title,
            ([_], _) if series_type == SeriesType::Anime => {
                SearchScope::AnimeEpisode { is_season_search: false }
            }
            ([e], _) if e.season > 0 => SearchScope::Episode {
                season_number: search_season(e, scene),
                episode_number: search_number(e, scene),
            },
            (_, 1) if series_type == SeriesType::Anime => {
                SearchScope::AnimeEpisode { is_season_search: true }
            }
            (_, 1) => SearchScope::Season { season_number: seasons.into_iter().next().unwrap_or(0) },
            _ => SearchScope::Title,
        })
    }

    fn queries(
        &self,
        detail: &TitleDetail,
        _scope: &SearchScope,
        asked: &[i64],
        interactive: bool,
    ) -> Option<Vec<SearchQuery>> {
        let scene = scene::uses_scene_numbering(detail);
        let episodes = data::episodes(detail);
        let chosen: Vec<&EpisodeView<'_>> = episodes.iter().filter(|e| asked.contains(&e.item.id)).collect();
        if chosen.is_empty() {
            return Some(vec![base(detail, interactive)]);
        }
        let mut by_season: BTreeMap<i32, Vec<&EpisodeView<'_>>> = BTreeMap::new();
        for e in chosen {
            by_season.entry(search_season(e, scene)).or_default().push(e);
        }
        let mut out: Vec<SearchQuery> = Vec::new();
        for (season, members) in by_season {
            for query in self.season_queries(detail, season, &members, interactive) {
                if !out.contains(&query) {
                    out.push(query);
                }
            }
        }
        Some(out)
    }

    fn map_items(
        &self,
        detail: &TitleDetail,
        _scope: &SearchScope,
        _asked: &[i64],
        parsed: &ParsedRelease,
        release: &mediarr_indexers::model::Release,
    ) -> Option<Result<(Vec<i64>, Option<SceneMappingInfo>), String>> {
        let Some(episode) = parsed.episode.as_ref() else {
            return Some(Err("Unable to parse release".into()));
        };
        if !is_of_series(&detail.title, episode, release.tvdb_id) {
            return Some(Err(format!("Unknown Series: {}", episode.series_title)));
        }
        if episode.is_multi_season {
            // The decision engine says why; the release holds every episode it can tell.
            let found: Vec<i64> =
                data::episodes(detail).iter().filter(|e| e.season > 0).map(|e| e.item.id).collect();
            return Some(Ok((found, None)));
        }
        Some(episodes_of(detail, episode))
    }
}
