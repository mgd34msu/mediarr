//! The series' part of the import pipeline (upstream Sonarr's `EpisodeImport`): which series
//! and episodes a file holds (single and multi-episode files, season packs, daily and anime
//! episodes), the season folder it goes into, how it is named, and the import decisions only
//! episodes have.

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use mediarr_core::Core;
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Title, TitleDetail, Version};
use mediarr_core::media_settings::{FileDate, MediaManagementSettings};
use mediarr_import::MediaImport;
use mediarr_import::local::{LocalFile, Rejection};
use mediarr_releases::ReleaseKind;
use mediarr_releases::naming::{
    NamingConfig, NamingFile, NamingSubject, NamingTitle, build_season_folder,
    requires_absolute_episode_number, requires_episode_title,
};
use mediarr_releases::parser::model::{ParsedEpisode, ParsedRelease};
use serde_json::Value;

use crate::data::{self, SeriesType};
use crate::planner::{episodes_of, is_name_of};
use crate::settings::{EpisodeTitleRequired, TvSettings};

#[derive(Debug, Clone)]
pub struct SeriesImport {
    core: Core,
}

impl SeriesImport {
    pub fn new(core: Core) -> Self {
        Self { core }
    }
}

/// Whether a parse says which episodes, not only which season.
fn names_episodes(episode: &ParsedEpisode) -> bool {
    !episode.full_season
        && (!episode.episode_numbers.is_empty()
            || !episode.absolute_episode_numbers.is_empty()
            || episode.air_date.is_some()
            || episode.is_possible_special_episode())
}

impl MediaImport for SeriesImport {
    fn kind(&self) -> ReleaseKind {
        ReleaseKind::Episode
    }

    fn script_prefix(&self) -> &'static str {
        "Sonarr"
    }

    /// Upstream's `ParsingService.GetSeries`: by any name of the series, the scene's
    /// included. A year in the release has to be the series' own unless the name that fits
    /// spells it out: without that, a namesake of another year would take the file.
    fn find_title(&self, titles: &[Title], parsed: &ParsedRelease) -> Option<i64> {
        let episode = parsed.episode.as_ref()?;
        let year = episode.series_title_info.year;
        let mut names = vec![episode.series_title.clone()];
        names.extend(episode.series_title_info.all_titles.iter().cloned());
        names.push(episode.series_title_info.title_without_year.clone());
        for name in names.iter().filter(|n| !n.trim().is_empty()) {
            let spelled_out = year.is_none_or(|year| name.contains(&year.to_string()));
            let fitting: Vec<&Title> =
                titles.iter().filter(|t| (spelled_out || t.year == year) && is_name_of(t, name)).collect();
            match fitting.as_slice() {
                [one] => return Some(one.id),
                [] => continue,
                many => {
                    if let Some(exact) = year.and_then(|year| many.iter().find(|t| t.year == Some(year))) {
                        return Some(exact.id);
                    }
                }
            }
        }
        None
    }

    /// Upstream's `AggregateEpisodes`: the file's own name first, then its folder's and the
    /// grabbed release's, and a file numbered on its own inside a season's folder. The episodes
    /// of the folder and of the release are the file's only when no other video came with it:
    /// the extras in the folder of a batch would each be taken for all of its episodes.
    fn items_of(&self, detail: &TitleDetail, local: &LocalFile) -> Result<Vec<i64>, String> {
        let file = local.file_info.episode.as_ref();
        let folder = local.folder_info.as_ref().and_then(|f| f.episode.as_ref());
        let grab = local.grab_info.as_ref().and_then(|g| g.episode.as_ref());
        let mut last_error = None;
        let alone = |info: &&ParsedEpisode| !local.other_videos && names_episodes(info);
        let named = file.filter(|e| names_episodes(e)).into_iter();
        for info in named.chain([folder, grab].into_iter().flatten().filter(alone)) {
            match episodes_of(detail, info) {
                Ok((items, _)) if !items.is_empty() => return Ok(items),
                Ok(_) => {}
                Err(error) => last_error = Some(error),
            }
        }
        // `05.mkv` in `Series S02`: the season from the folder, the episode from the file.
        if let Some(file) = file
            && !file.episode_numbers.is_empty()
            && let Some(season) = [folder, grab].into_iter().flatten().find(|e| e.full_season)
        {
            let mut combined = file.clone();
            combined.season_number = season.season_number;
            combined.series_title = season.series_title.clone();
            combined.full_season = false;
            if let Ok((items, _)) = episodes_of(detail, &combined)
                && !items.is_empty()
            {
                return Ok(items);
            }
        }
        // A file numbered only by its place in an anime, inside the anime's folder.
        if let Some(file) = file.filter(|f| !f.absolute_episode_numbers.is_empty())
            && let Ok((items, _)) = episodes_of(detail, file)
            && !items.is_empty()
        {
            return Ok(items);
        }
        Err(last_error.unwrap_or_else(|| {
            format!("Unable to tell which episodes of {} the file holds", detail.title.name)
        }))
    }

    fn naming_title(&self, detail: &TitleDetail) -> NamingTitle {
        data::naming_title(&detail.title)
    }

    fn naming_subject(&self, detail: &TitleDetail, items: &[i64], file: NamingFile) -> NamingSubject {
        NamingSubject {
            title: data::naming_title(&detail.title),
            file,
            episodes: data::naming_episodes(detail, items),
            ..Default::default()
        }
    }

    fn runtime(&self, detail: &TitleDetail, items: &[i64]) -> Option<i64> {
        let episodes = data::episodes(detail);
        let from_episodes: i64 = episodes
            .iter()
            .filter(|e| items.contains(&e.item.id))
            .filter_map(|e| data::int(&e.item.data, "runtime"))
            .max()
            .unwrap_or(0);
        Some(from_episodes)
            .filter(|r| *r > 0)
            .or_else(|| data::int(&detail.title.data, "runtime").filter(|r| *r > 0))
    }

    /// Upstream's file date for episodes: when the first of them aired.
    /// Upstream's `ChangeFileDate`: the moment the episode aired, or, when the setting asks
    /// for the local air date, the broadcaster's day and air time read as this computer's time.
    fn release_date(&self, detail: &TitleDetail, items: &[i64]) -> Option<DateTime<Utc>> {
        let local = self.core.settings().get::<MediaManagementSettings>().file_date == FileDate::LocalAirDate;
        let air_time = data::text(&detail.title.data, "airTime")
            .and_then(|t| NaiveTime::parse_from_str(&t, "%H:%M").ok())
            .unwrap_or_default();
        data::episodes(detail)
            .iter()
            .filter(|e| items.contains(&e.item.id))
            .filter_map(|e| {
                if local && let Some(day) = e.air_date().and_then(|d| d.parse::<NaiveDate>().ok()) {
                    let there = Local.from_local_datetime(&day.and_time(air_time)).earliest();
                    return there.map(|d| d.with_timezone(&Utc));
                }
                e.air_date_utc()
            })
            .min()
    }

    /// The season's folder, when the version keeps one per season.
    fn subfolder(
        &self,
        detail: &TitleDetail,
        version: &Version,
        items: &[i64],
        config: &NamingConfig,
    ) -> Option<String> {
        let folders = version.data.get("seasonFolder").and_then(Value::as_bool).unwrap_or(true);
        if !folders {
            return None;
        }
        let season = data::episodes(detail).iter().find(|e| items.contains(&e.item.id)).map(|e| e.season)?;
        build_season_folder(config, &data::naming_title(&detail.title), season).ok()
    }

    fn reject(
        &self,
        detail: &TitleDetail,
        local: &LocalFile,
        items: &[i64],
        existing: &[&MediaFile],
        naming: Option<&NamingConfig>,
    ) -> Vec<Rejection> {
        let mut out = Vec::new();
        let file = local.file_info.episode.as_ref();
        // FullSeasonSpecification: a single file named as a whole season.
        if !local.existing_file && file.is_some_and(|f| f.full_season) {
            out.push(Rejection::permanent(
                "fullSeason",
                "Single episode file contains all episodes in seasons",
            ));
        }
        // SplitEpisodeSpecification: one episode split over files.
        if !local.existing_file && file.is_some_and(|f| f.is_split_episode) {
            out.push(Rejection::permanent("splitEpisode", "Single episode split into multiple files"));
        }
        let episodes = data::episodes(detail);
        let mine: Vec<_> = episodes.iter().filter(|e| items.contains(&e.item.id)).collect();
        // UnverifiedSceneNumberingSpecification.
        if !local.existing_file && mine.iter().any(|e| data::flag(&e.item.data, "unverifiedSceneNumbering")) {
            out.push(Rejection::permanent(
                "unverifiedSceneMapping",
                "This show has individual episode mappings on TheXEM but the mapping for this episode has not been confirmed yet by their administrators. TheXEM needs manual input.",
            ));
        }
        // SameEpisodesImportSpecification: a file already holding more episodes than this one.
        if existing.iter().any(|f| {
            f.item_ids.iter().any(|i| !items.contains(i)) && f.item_ids.iter().any(|i| items.contains(i))
        }) {
            out.push(Rejection::permanent(
                "existingFileHasMoreEpisodes",
                "Episode file on disk contains more episodes than this file contains",
            ));
        }
        if local.existing_file {
            return out;
        }
        let Some(config) = naming else { return out };
        let series_type = SeriesType::of(&detail.title);
        let naming = data::naming_episodes(detail, items);
        let now = Utc::now();
        let recent =
            |e: &&&data::EpisodeView<'_>| e.air_date_utc().is_some_and(|a| a > now - Duration::days(1));
        // EpisodeTitleSpecification: wait for the title the name needs.
        let settings = self.core.settings().get::<TvSettings>();
        if settings.episode_title_required != EpisodeTitleRequired::Never
            && requires_episode_title(config, series_type.naming(), &naming)
        {
            let bulk =
                local.folder_info.as_ref().and_then(|f| f.episode.as_ref()).is_some_and(|f| f.full_season);
            let applies = settings.episode_title_required == EpisodeTitleRequired::Always || bulk;
            if applies
                && mine.iter().filter(recent).any(|e| e.item.name.trim().is_empty() || e.item.name == "TBA")
            {
                out.push(Rejection::temporary(
                    "episodeTitleMissing",
                    "Episode title is required but unknown for an episode that aired in the last day",
                ));
            }
        }
        // AbsoluteEpisodeNumberSpecification: anime named by absolute number needs it.
        if series_type == SeriesType::Anime
            && requires_absolute_episode_number(config)
            && mine.iter().filter(recent).any(|e| e.absolute().is_none())
        {
            out.push(Rejection::temporary(
                "missingAbsoluteEpisodeNumber",
                "Episode does not have an absolute episode number and recently aired",
            ));
        }
        out
    }
}
