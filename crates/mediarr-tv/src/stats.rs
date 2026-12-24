//! The figures a series shows (upstream Sonarr's `SeriesStatistics` and
//! `SeasonStatistics`): how many episodes there are, how many are wanted and how many have a
//! file, the room the files take, and when the next and the last episode air.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use mediarr_core::Result;
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::TitleDetail;
use serde::Serialize;
use utoipa::ToSchema;

use crate::data::{self, EpisodeView};

/// The figures of one season in one version.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeasonStatistics {
    pub season_number: i32,
    pub season_id: i64,
    pub monitored: bool,
    /// Episodes that are monitored and have aired, and those that have a file.
    pub episode_count: usize,
    pub episode_file_count: usize,
    /// Every episode of the season.
    pub total_episode_count: usize,
    pub size_on_disk: i64,
    pub percent_of_episodes: f64,
    #[schema(required = true)]
    pub next_airing: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub previous_airing: Option<DateTime<Utc>>,
    pub release_groups: Vec<String>,
}

/// The figures of a series in one version.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeriesStatistics {
    pub title_id: i64,
    pub version_id: i64,
    pub season_count: usize,
    pub episode_count: usize,
    pub episode_file_count: usize,
    pub total_episode_count: usize,
    pub size_on_disk: i64,
    pub percent_of_episodes: f64,
    #[schema(required = true)]
    pub next_airing: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub previous_airing: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub last_aired: Option<DateTime<Utc>>,
    pub release_groups: Vec<String>,
    pub seasons: Vec<SeasonStatistics>,
}

#[derive(Default)]
struct Tally {
    wanted: usize,
    with_file: usize,
    total: usize,
    size: i64,
    next: Option<DateTime<Utc>>,
    previous: Option<DateTime<Utc>>,
    last: Option<DateTime<Utc>>,
    groups: Vec<String>,
}

impl Tally {
    fn add(
        &mut self,
        episode: &EpisodeView<'_>,
        version_id: i64,
        file: Option<&MediaFile>,
        now: DateTime<Utc>,
    ) {
        self.total += 1;
        let monitored = episode.monitored_in(version_id);
        let air = episode.air_date_utc();
        if file.is_some() || (monitored && episode.has_aired(now)) {
            self.wanted += 1;
        }
        if file.is_some() {
            self.with_file += 1;
        }
        if let Some(air) = air {
            if monitored && air >= now && self.next.is_none_or(|n| air < n) {
                self.next = Some(air);
            }
            if monitored && air < now && self.previous.is_none_or(|p| air > p) {
                self.previous = Some(air);
            }
            if self.last.is_none_or(|l| air > l) {
                self.last = Some(air);
            }
        }
        if let Some(group) = file.and_then(|f| f.release_group.clone())
            && !self.groups.contains(&group)
        {
            self.groups.push(group);
        }
    }

    fn percent(&self) -> f64 {
        if self.wanted == 0 { 0.0 } else { self.with_file as f64 / self.wanted as f64 * 100.0 }
    }
}

/// The figures of each version of a series, from its episodes and the files of its versions.
pub fn of_title(detail: &TitleDetail, files: &[MediaFile]) -> Vec<SeriesStatistics> {
    let now = Utc::now();
    let episodes = data::episodes(detail);
    let seasons = data::seasons(detail);
    let season_of: HashMap<i64, i64> =
        episodes.iter().filter_map(|e| Some((e.item.id, e.item.parent_id?))).collect();
    let mut out = Vec::new();
    for version in &detail.title.versions {
        let version_files: Vec<&MediaFile> = files.iter().filter(|f| f.version_id == version.id).collect();
        let mut by_item: HashMap<i64, &MediaFile> = HashMap::new();
        for file in &version_files {
            for item in &file.item_ids {
                by_item.insert(*item, file);
            }
        }
        let mut series = Tally::default();
        let mut per_season: BTreeMap<i64, Tally> = BTreeMap::new();
        for episode in &episodes {
            let file = by_item.get(&episode.item.id).copied();
            if episode.season > 0 {
                series.add(episode, version.id, file, now);
            }
            if let Some(parent) = episode.item.parent_id {
                per_season.entry(parent).or_default().add(episode, version.id, file, now);
            }
        }
        series.size = version_files.iter().map(|f| f.size).sum();
        let mut season_stats = Vec::new();
        for season in &seasons {
            let mut tally = per_season.remove(&season.id).unwrap_or_default();
            tally.size = version_files
                .iter()
                .filter(|f| f.item_ids.iter().any(|i| season_of.get(i) == Some(&season.id)))
                .map(|f| f.size)
                .sum();
            season_stats.push(SeasonStatistics {
                season_number: season.number.unwrap_or(0),
                season_id: season.id,
                monitored: season.monitored_in.contains(&version.id),
                episode_count: tally.wanted,
                episode_file_count: tally.with_file,
                total_episode_count: tally.total,
                size_on_disk: tally.size,
                percent_of_episodes: tally.percent(),
                next_airing: tally.next,
                previous_airing: tally.previous,
                release_groups: tally.groups.clone(),
            });
        }
        out.push(SeriesStatistics {
            title_id: detail.title.id,
            version_id: version.id,
            season_count: seasons.iter().filter(|s| s.number.unwrap_or(0) > 0).count(),
            episode_count: series.wanted,
            episode_file_count: series.with_file,
            total_episode_count: series.total,
            size_on_disk: series.size,
            percent_of_episodes: series.percent(),
            next_airing: series.next,
            previous_airing: series.previous,
            last_aired: series.last,
            release_groups: series.groups.clone(),
            seasons: season_stats,
        });
    }
    out
}

/// The figures of a series of the library.
pub async fn of(core: &mediarr_core::Core, title_id: i64) -> Result<Vec<SeriesStatistics>> {
    let detail = core.library().get_title(title_id).await?;
    let files = core.files().of_title(title_id).await?;
    Ok(of_title(&detail, &files))
}

/// Series whose items and files are read together: with their episodes they take room.
const READ_TOGETHER: usize = 100;

/// The figures of several series of the library, in the order asked for; those that are gone
/// are left out.
pub async fn of_many(core: &mediarr_core::Core, title_ids: &[i64]) -> Result<Vec<SeriesStatistics>> {
    let mut out = Vec::new();
    for ids in title_ids.chunks(READ_TOGETHER) {
        let mut files = core.files().of_titles(ids).await?;
        for detail in core.library().details(ids).await? {
            out.extend(of_title(&detail, &files.remove(&detail.title.id).unwrap_or_default()));
        }
    }
    Ok(out)
}
