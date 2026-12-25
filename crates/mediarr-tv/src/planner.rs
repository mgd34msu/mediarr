//! How releases of series are found and matched (upstream Sonarr's `ReleaseSearchService`,
//! `SceneMappingService` and `ParsingService.GetEpisodes`): the searches for an episode, a
//! season, a whole series, daily and anime episodes, and the episodes a release holds, by
//! scene numbering, air date, absolute number and the anime-lists.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use chrono::Utc;
use mediarr_core::media::library::{Title, TitleDetail};
use mediarr_indexers::search::{SearchQuery, SearchType};
use mediarr_releases::ReleaseKind;
use mediarr_releases::decision::{SceneMappingInfo, SearchScope};
use mediarr_releases::parser::clean_title_for;
use mediarr_releases::parser::model::{ParsedEpisode, ParsedRelease};
use mediarr_releases::search::SearchPlanner;
use regex::Regex;

use crate::data::{self, EpisodeView, SeriesType};
use crate::scene;

/// The most single episodes of anime or specials asked for one by one while a person waits
/// for the list of releases, and as many searches again by the scene's names; each episode has
/// a search button of its own for the rest.
const MOST_SINGLE_SEARCHES_WHILE_WAITING: usize = 25;

#[derive(Debug, Default, Clone, Copy)]
pub struct SeriesPlanner;

fn clean(name: &str) -> String {
    clean_title_for(ReleaseKind::Episode, name)
}

/// Whether a name is one of the series'.
pub fn is_name_of(title: &Title, name: &str) -> bool {
    let wanted = clean(name);
    !wanted.is_empty() && data::names_of(title).iter().any(|n| clean(n) == wanted)
}

/// A season a release counts its episodes in.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Season {
    number: i32,
    /// Added to the release's episode numbers: the anime-lists also know names for a later
    /// part of a season, which count from 1 again.
    offset: i32,
    /// Whether the scene's numbers are meant, where it has numbered the episodes, or TVDB's.
    by_scene: bool,
}

impl Season {
    /// The start of the series: counting from here and counting absolutely are the same.
    fn is_start(self) -> bool {
        self.number == 1 && self.offset == 0
    }

    fn holds(self, e: &EpisodeView<'_>) -> bool {
        search_season(e, self.by_scene) == self.number
    }

    /// The episode a release's number stands for in this season.
    fn episode<'a, 'b>(self, episodes: &'b [EpisodeView<'a>], number: i32) -> Option<&'b EpisodeView<'a>> {
        let at = |number: i32| {
            episodes.iter().find(|e| self.holds(e) && search_number(e, self.by_scene) == number)
        };
        // Some releases of a later part go on counting where the part before it ended.
        at(number + self.offset)
            .or_else(|| (self.offset > 0 && number > self.offset).then(|| at(number)).flatten())
    }
}

/// What each list that knows a name of the series uses it for, TheXEM before the anime-lists:
/// one season, or none for a name of the whole series.
fn listed_seasons(title: &Title, name: &str) -> Vec<Option<Season>> {
    let wanted = clean(name);
    let of_scene = scene::names(title)
        .into_iter()
        .filter(|n| n.source != scene::ANIME_LISTS)
        .map(|n| (n.title, n.season, 0))
        .collect::<Vec<_>>();
    let of_anime = scene::anime_mappings(title)
        .into_iter()
        .filter_map(|m| Some((m.name?, m.tvdb_season.filter(|_| !m.absolute), m.episode_offset)))
        .collect::<Vec<_>>();
    [(of_scene, true), (of_anime, false)]
        .into_iter()
        .filter_map(|(names, by_scene)| {
            let uses: Vec<(Option<i32>, i32)> = names
                .into_iter()
                .filter(|(name, ..)| clean(name) == wanted)
                .map(|(_, season, offset)| (season.filter(|s| *s >= 0), offset))
                .collect();
            let first = uses.first()?.0;
            if uses.iter().any(|(season, _)| season.is_none()) {
                return Some(None);
            }
            // Names of several seasons may differ in their punctuation only ("K-On!" and
            // "K-On!!"), which releases leave out: such a name is the first season's.
            let number = if uses.iter().any(|(season, _)| *season == Some(1)) {
                1
            } else if uses.iter().all(|(season, _)| *season == first) {
                first?
            } else {
                return Some(None);
            };
            let offset = uses.iter().filter(|(season, _)| *season == Some(number)).map(|(_, o)| *o).min()?;
            Some(Some(Season { number, offset, by_scene }))
        })
        .collect()
}

static SEASON_AT_END: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\W_](?:s(?:eason)?[\W_]?(\d{1,2})|(\d{1,2})(?:st|nd|rd|th)[\W_]season)[\W_]*$")
        .expect("a fixed pattern")
});

/// The season a name ends with, as in `Title S2`, `Title Season 2` and `Title 2nd Season`.
fn season_in_name(name: &str) -> Option<i32> {
    let found = SEASON_AT_END.captures(name)?;
    found.get(1).or_else(|| found.get(2))?.as_str().parse().ok()
}

static YEAR_AT_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.+?)[\s._(\[-]+((?:19|20)\d\d)[\s._)\]]*$").expect("a fixed pattern"));

/// A name that ends with a year, as `Title (2022)`: without the year, and the year.
fn split_year(name: &str) -> Option<(&str, i32)> {
    let found = YEAR_AT_END.captures(name)?;
    Some((found.get(1)?.as_str(), found.get(2)?.as_str().parse().ok()?))
}

/// Whether a name is the series' own: its title, in the user's language or the original one,
/// or a name of the whole series followed by the year of the series. The latter is how Sonarr
/// names the files of a series of 2022, while the anime-lists give that same name to a later
/// part or a film of that year.
fn is_own_name(title: &Title, name: &str) -> bool {
    let original = data::text(&title.data, "originalTitle").map(|name| clean(&name));
    let is_title = |name: &str| {
        let wanted = clean(name);
        clean(&title.name) == wanted || original.as_ref() == Some(&wanted)
    };
    let is_whole = |name: &str| {
        is_name_of(title, name) && listed_seasons(title, name).into_iter().flatten().all(Season::is_start)
    };
    is_title(name)
        || split_year(name)
            .is_some_and(|(name, year)| title.year == Some(year) && (is_title(name) || is_whole(name)))
}

/// The seasons a release may count its episodes in when that is not simply the season it
/// states, the likeliest first. Empty when the season it states is meant, or when it counts
/// from the start of the series.
fn counted_seasons(title: &Title, parsed: &ParsedEpisode) -> Vec<Season> {
    let name = &parsed.series_title;
    let own_name = is_own_name(title, name);
    let states_season = parsed.full_season || !parsed.episode_numbers.is_empty();
    // The season a release states is the one it is of. Only "season 1" may be a later one: a
    // release under a name of that season alone counts from 1 again (upstream's
    // `MapSeasonNumber`).
    if states_season && (parsed.season_number != 1 || own_name) {
        return Vec::new();
    }
    if !states_season && parsed.season_number > 1 {
        return vec![Season { number: parsed.season_number, offset: 0, by_scene: true }];
    }
    let mut listed = listed_seasons(title, name);
    let short = split_year(name).map(|(name, _)| name);
    if own_name {
        // What else a list has under the series' own name is a film or a later part, which
        // the name alone cannot mean.
        listed.extend(short.map(|name| listed_seasons(title, name)).unwrap_or_default());
        listed.retain(|used| used.is_none_or(Season::is_start));
    }
    // A later part of season 1 may count from 1 again too, under a name of its own as "Black
    // Lagoon: The Second Barrage". A year alone does not say so: that is season 1 as stated.
    let is_later = |season: Season| season.number != 1 || (season.offset > 0 && short.is_none());
    if states_season && !matches!(listed.first(), Some(Some(season)) if is_later(*season)) {
        return Vec::new();
    }
    if listed.is_empty()
        && !own_name
        && let Some(number) = season_in_name(name)
    {
        return vec![Season { number, offset: 0, by_scene: true }];
    }
    let mut seasons: Vec<Season> = listed.into_iter().flatten().collect();
    if seasons.first().is_some_and(|s| !s.is_start()) {
        seasons.retain(|s| !s.is_start());
    }
    seasons
}

/// The last episode of a part of a season: the anime-lists have the next part start after it.
fn part_end(title: &Title, part: Season) -> Option<i32> {
    scene::anime_mappings(title)
        .iter()
        .filter(|m| !part.by_scene && m.tvdb_season == Some(part.number))
        .map(|m| m.episode_offset)
        .filter(|offset| *offset > part.offset)
        .min()
}

/// Whether a film among the specials has this name with a word before it, as "Gekijouban Kimetsu no
/// Yaiba: Mugen Ressha Hen", which releases of the film leave out.
fn is_film_too(title: &Title, name: &str) -> bool {
    let name = clean(name);
    scene::anime_mappings(title)
        .iter()
        .filter(|m| m.tvdb_season == Some(0))
        .any(|m| m.name.as_deref().is_some_and(|film| clean(film).ends_with(&name)))
}

/// Whether a release names the series: by its TVDB id, by any of its names, or by one of them
/// and the year of the series, as "Show 2009" for the "Show" of that year.
pub fn is_of_series(title: &Title, parsed: &ParsedEpisode, release_tvdb: i64) -> bool {
    if release_tvdb > 0 && data::tvdb_id(title) == Some(release_tvdb) {
        return true;
    }
    if is_name_of(title, &parsed.series_title) {
        return true;
    }
    // These are without the year the release states, which tells namesakes apart.
    let info = &parsed.series_title_info;
    info.year.is_none_or(|year| title.year == Some(year))
        && (is_name_of(title, &info.title_without_year)
            || info.all_titles.iter().any(|name| is_name_of(title, name)))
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
    let counted = counted_seasons(title, parsed);
    let info = |origin: &str| Some(SceneMappingInfo { origin: origin.into(), comment: None });
    let origin_of =
        |season: Season| if scene { info(if season.by_scene { "scene" } else { "tvdb" }) } else { None };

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
        for season in &counted {
            let end = part_end(title, *season).filter(|_| parsed.is_season_title).unwrap_or(i32::MAX);
            let held = |number: i32| number > season.offset && number <= end;
            let found: Vec<i64> = episodes
                .iter()
                .filter(|e| season.holds(e) && held(search_number(e, season.by_scene)))
                .map(|e| e.item.id)
                .collect();
            if !found.is_empty() {
                return Ok((found, origin_of(*season)));
            }
        }
        if let Some(season) = counted.first() {
            return Err(format!("Season {} is not of {}", season.number, title.name));
        }
        let season = parsed.season_number;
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
        && (parsed.episode_numbers.is_empty() || (series_type == SeriesType::Anime && counted.is_empty()))
    {
        // An absolute number that leads out of the season the release is of is not absolute.
        let within = |e: &EpisodeView<'_>| {
            counted.first().is_none_or(|s| s.is_start()) || counted.iter().any(|s| s.holds(e))
        };
        let mut found = Vec::new();
        let mut origin = None;
        for absolute in &parsed.absolute_episode_numbers {
            // A name used for one season counts from that season's start.
            if let Some(e) = counted.iter().find_map(|season| season.episode(&episodes, *absolute)) {
                found.push(e.item.id);
                origin = Some("scene");
                continue;
            }
            let by_scene = scene
                .then(|| episodes.iter().find(|e| e.scene_absolute() == Some(*absolute) && within(e)))
                .flatten();
            if let Some(e) = by_scene {
                found.push(e.item.id);
                origin = Some("scene");
                continue;
            }
            if let Some(e) = episodes.iter().find(|e| e.absolute() == Some(*absolute) && within(e)) {
                found.push(e.item.id);
                origin.get_or_insert("tvdb");
            }
        }
        if !found.is_empty() {
            found.dedup();
            return Ok((found, origin.filter(|_| scene).and_then(info)));
        }
        if parsed.episode_numbers.is_empty() {
            let numbers =
                parsed.absolute_episode_numbers.iter().map(i32::to_string).collect::<Vec<_>>().join(", ");
            return Err(match counted.first().filter(|s| !s.is_start()) {
                Some(season) => {
                    format!("Season {} of {} has no episode {numbers}", season.number, title.name)
                }
                None => format!("No episode of {} has the absolute number {numbers}", title.name),
            });
        }
    }

    // Season and episode numbers: the scene's first when the series is numbered by it.
    if !parsed.episode_numbers.is_empty() {
        let missing = |season: i32| {
            format!(
                "{} has no episode S{season:02}E{}",
                title.name,
                parsed.episode_numbers.iter().map(|n| format!("{n:02}")).collect::<Vec<_>>().join("E")
            )
        };
        for season in &counted {
            let found: Vec<i64> = parsed
                .episode_numbers
                .iter()
                .filter_map(|n| season.episode(&episodes, *n).map(|e| e.item.id))
                .collect();
            if !found.is_empty() {
                return Ok((found, origin_of(*season)));
            }
        }
        if let Some(season) = counted.first() {
            return Err(missing(season.number));
        }
        let season = parsed.season_number;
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
        return Err(missing(season));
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

/// The names the scene uses for the series beside its title: with a season those for that
/// season only, without one those for the whole series. Names that differ in their punctuation
/// only count once, as indexers look for the words.
fn scene_names(title: &Title, season: Option<i32>) -> Vec<String> {
    let mut seen = HashSet::from([String::new(), clean(&title.name)]);
    data::scene_names(title)
        .into_iter()
        .filter(|(_, used_for)| used_for.filter(|s| *s >= 0) == season)
        .map(|(name, _)| name)
        .filter(|name| seen.insert(clean(name)))
        .collect()
}

impl SeriesPlanner {
    /// The searches for one episode by every name of the series.
    fn episode_query(
        &self,
        detail: &TitleDetail,
        e: &EpisodeView<'_>,
        interactive: bool,
    ) -> Vec<SearchQuery> {
        let mut out = self.episode_by(detail, e, None, interactive);
        for query in self.episode_by_scene_names(detail, e, interactive) {
            if !out.contains(&query) {
                out.push(query);
            }
        }
        out
    }

    fn episode_by_scene_names(
        &self,
        detail: &TitleDetail,
        e: &EpisodeView<'_>,
        interactive: bool,
    ) -> Vec<SearchQuery> {
        let title = &detail.title;
        let mut names = scene_names(title, None);
        let season = search_season(e, scene::uses_scene_numbering(detail));
        // What the lists name after the specials is one film or another, not the episode.
        if season > 0 {
            names.extend(scene_names(title, Some(season)));
        }
        names.iter().flat_map(|name| self.episode_by(detail, e, Some(name), interactive)).collect()
    }

    /// The searches for one episode by one name of the series: another name than its title is
    /// searched by its words alone, as the ids of the series ask for the same again.
    fn episode_by(
        &self,
        detail: &TitleDetail,
        e: &EpisodeView<'_>,
        name: Option<&str>,
        interactive: bool,
    ) -> Vec<SearchQuery> {
        let title = &detail.title;
        let scene = scene::uses_scene_numbering(detail);
        let series_type = SeriesType::of(title);
        let words = |term: String| SearchQuery {
            kind: SearchType::Tv,
            term: Some(term),
            interactive,
            ..Default::default()
        };
        let numbered = || name.map_or_else(|| base(detail, interactive), |name| words(name.to_string()));
        let name = name.unwrap_or(&title.name);
        let mut out = Vec::new();
        match series_type {
            SeriesType::Daily if e.season > 0 => {
                if let Some(air) = e.air_date().filter(|a| a.len() >= 10) {
                    let mut q = numbered();
                    q.season = air[..4].parse().ok();
                    q.episode = Some(format!("{}/{}", &air[5..7], &air[8..10]));
                    q.daily = true;
                    out.push(q);
                    return out;
                }
            }
            SeriesType::Anime if e.season > 0 => {
                if let Some(absolute) = search_absolute(e, scene) {
                    // Anime is searched by name and absolute number, the ids would hide it.
                    out.push(SearchQuery { anime: true, ..words(format!("{name} {absolute:02}")) });
                }
            }
            _ => {}
        }
        // Specials are searched by their title as well (upstream's SpecialEpisodeSearch).
        if e.season == 0 && !e.item.name.trim().is_empty() && e.item.name != "TBA" {
            out.push(words(format!("{name} {}", e.item.name)));
        }
        let mut q = numbered();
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
        if season == 0 {
            return self.single_queries(detail, members, interactive);
        }
        if series_type == SeriesType::Daily {
            return self.daily_queries(detail, members, interactive);
        }
        let anime = series_type == SeriesType::Anime;
        let mut out = Vec::new();
        let mut q = base(detail, interactive);
        q.season = Some(season);
        q.anime = anime;
        out.push(q);
        // A name for this season only says the season by itself.
        let of_season = scene_names(title, Some(season)).into_iter().map(|name| (name, None));
        let of_series = scene_names(title, None).into_iter().map(|name| (name, Some(season)));
        for (name, season) in of_season.chain(of_series) {
            out.push(SearchQuery {
                kind: SearchType::Tv,
                term: Some(name),
                season,
                interactive,
                anime,
                ..Default::default()
            });
        }
        if anime {
            // Anime batches are rare; the episodes are searched one by one too.
            out.extend(self.single_queries(detail, members, interactive));
        }
        out
    }

    /// Each episode searched by itself. A search nobody waits for asks for all that can be
    /// had: a limit would ask for the same first ones every time and never for the rest.
    fn single_queries(
        &self,
        detail: &TitleDetail,
        members: &[&EpisodeView<'_>],
        interactive: bool,
    ) -> Vec<SearchQuery> {
        let most = if interactive { MOST_SINGLE_SEARCHES_WHILE_WAITING } else { usize::MAX };
        let mut wanted: Vec<&EpisodeView<'_>> = worth_searching(members, interactive).collect();
        // What nobody monitors comes last, where the limit cuts.
        wanted.sort_by_key(|e| e.item.monitored_in.is_empty());
        let mut out: Vec<SearchQuery> =
            wanted.iter().take(most).flat_map(|e| self.episode_by(detail, e, None, interactive)).collect();
        // By the scene's names once each, by absolute number or title: with a season and
        // episode number as well it would be twice as many searches.
        out.extend(
            wanted
                .iter()
                .flat_map(|e| self.episode_by_scene_names(detail, e, interactive))
                .filter(|q| q.season.is_none())
                .take(most),
        );
        out
    }

    /// A daily season is searched a year at a time (upstream): it can have hundreds of days,
    /// and indexers answer for a year at once.
    fn daily_queries(
        &self,
        detail: &TitleDetail,
        members: &[&EpisodeView<'_>],
        interactive: bool,
    ) -> Vec<SearchQuery> {
        let mut out = Vec::new();
        let mut years: BTreeMap<i32, Vec<&EpisodeView<'_>>> = BTreeMap::new();
        for e in worth_searching(members, interactive) {
            match e.air_date().and_then(|air| air.get(..4)?.parse().ok()) {
                Some(year) => years.entry(year).or_default().push(e),
                None => out.extend(self.episode_query(detail, e, interactive)),
            }
        }
        for (year, members) in years {
            if let [single] = members.as_slice() {
                out.extend(self.episode_query(detail, single, interactive));
                continue;
            }
            let mut q = base(detail, interactive);
            q.season = Some(year);
            q.daily = true;
            out.push(q);
            for name in scene_names(&detail.title, None) {
                out.push(SearchQuery {
                    kind: SearchType::Tv,
                    term: Some(name),
                    season: Some(year),
                    interactive,
                    daily: true,
                    ..Default::default()
                });
            }
        }
        out
    }
}

/// The episodes of a season that a search of its own is worth: none that are still to come,
/// and, unless a person looks through the releases, only those some version monitors.
fn worth_searching<'a, 'b>(
    members: &'a [&'a EpisodeView<'b>],
    interactive: bool,
) -> impl Iterator<Item = &'a EpisodeView<'b>> {
    let now = Utc::now();
    members.iter().copied().filter(move |e| {
        e.air_date_utc().is_none_or(|air| air <= now) && (interactive || !e.item.monitored_in.is_empty())
    })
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
        // In the order they are asked for, which has those without a file first.
        let place: HashMap<i64, usize> = asked.iter().enumerate().map(|(at, id)| (*id, at)).collect();
        let mut chosen: Vec<&EpisodeView<'_>> =
            episodes.iter().filter(|e| place.contains_key(&e.item.id)).collect();
        chosen.sort_by_key(|e| place.get(&e.item.id));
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
        // A year that no list has with the name of the season only says when the release came out.
        let undated = (episode.is_season_title
            && listed_seasons(&detail.title, &episode.series_title).is_empty())
        .then(|| ParsedEpisode {
            series_title: episode.series_title_info.title_without_year.clone(),
            ..episode.clone()
        });
        let episode = undated.as_ref().unwrap_or(episode);
        // Without any number, only a name listed for one season tells what is in the release. The
        // specials have no title in common, and a name of the whole series or of its first season
        // leaves open how much of the series it is.
        if episode.is_season_title
            && (counted_seasons(&detail.title, episode).first().is_none_or(|season| season.number < 1)
                || is_film_too(&detail.title, &episode.series_title))
        {
            return Some(Err("Unable to parse release".into()));
        }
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
