//! Television. A series consists of seasons, and a season of episodes; specials are season 0.
//!
//! The core knows this media type only through [`MediaModule`]; everything specific to it
//! lives in this crate.

pub mod commands;
pub mod data;
pub mod import;
pub mod planner;
pub mod scene;
pub mod service;
pub mod settings;
pub mod stats;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Core;
use mediarr_core::extension::Extension;
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::media::{
    DataField, DataKind, ItemKind, MediaModule, MediaTypeDescriptor, SettingField, SettingsSection, SortKey,
};
use mediarr_core::scheduler::TaskDefinition;

/// Identifier stored with every title of this media type.
pub const MEDIA_TYPE: &str = "series";

/// Held while the stored data of a series is read and written back: the data is stored whole,
/// so two who change it at once would otherwise each drop what the other added.
static TITLE_DATA: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Debug, Default, Clone, Copy)]
pub struct Tv;

impl MediaModule for Tv {
    /// The metadata gateway serves series from the providers it knows for them, in their usual
    /// order unless the user set another.
    /// Searches for this media type are made in the indexers' TV categories (5000 and
    /// those below it).
    fn declarations(&self) -> mediarr_core::Declarations {
        mediarr_core::Declarations::new()
            .with(mediarr_metadata::Needs::of(mediarr_metadata::Kind::Series))
            .with(mediarr_indexers::service::IndexerUse { categories: vec![5000], setting: "tvCategories" })
            .with(mediarr_importlists::ImportListUse { kind: mediarr_importlists::ListKind::Series })
            .with(mediarr_releases::ReleasesUse::of(mediarr_releases::ReleaseKind::Episode))
            .with(mediarr_metafiles::MetadataFilesUse { kind: mediarr_metafiles::MetadataKind::Series })
            .with(mediarr_notifications::NotificationUse {
                label: "Series",
                env_prefix: "Sonarr",
                env_title: "Series",
                date_variables: &["First_Aired"],
                plex_section: "show",
                emby_item: "Series",
                kodi: Some(mediarr_notifications::KodiLibrary {
                    method: "VideoLibrary.GetTvShows",
                    list: "tvshows",
                    identifier: "imdbnumber",
                    source: "tvdb",
                }),
                trakt_list: Some("shows"),
                notifiarr_app: "sonarr",
                links: &[
                    mediarr_notifications::LinkTemplate {
                        id: "tvdb",
                        label: "TVDb",
                        source: "tvdb",
                        url: "http://www.thetvdb.com/?tab=series&id={}",
                    },
                    mediarr_notifications::LinkTemplate {
                        id: "imdb",
                        label: "IMDb",
                        source: "imdb",
                        url: "https://www.imdb.com/title/{}",
                    },
                    mediarr_notifications::LinkTemplate {
                        id: "tvmaze",
                        label: "TVMaze",
                        source: "tvmaze",
                        url: "http://www.tvmaze.com/shows/{}/_",
                    },
                    mediarr_notifications::LinkTemplate {
                        id: "trakt",
                        label: "Trakt",
                        source: "tvdb",
                        url: "http://trakt.tv/search/tvdb/{}?id_type=show",
                    },
                ],
                items: Some(mediarr_notifications::ItemNames {
                    list: "episodes",
                    env: "Episode",
                    parent_env: "Season",
                    file: "Episode",
                    added_event: "SeriesAdd",
                }),
            })
    }

    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: MEDIA_TYPE.into(),
            area: "tv".into(),
            label: "TV".into(),
            plural: "TV".into(),
            title_label: "Series".into(),
            title_plural: "Series".into(),
            icon: "tv".into(),
            icon_path: "M5 6h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z \
                        M8 21h8M9 3l3 3 3-3"
                .into(),
            item_kinds: vec![
                ItemKind::new("season", "Season", "Seasons", true),
                ItemKind::new("episode", "Episode", "Episodes", true).fields(vec![
                    DataField::new("airDate", "Air date", DataKind::Date).in_list().sortable(),
                    DataField::new("runtime", "Runtime (minutes)", DataKind::Integer),
                    DataField::new("absoluteNumber", "Absolute number", DataKind::Integer),
                ]),
            ],
            default_version_name: "Standard".into(),
            title_fields: vec![
                DataField::new("network", "Network", DataKind::Text).in_list().sortable(),
                DataField::new("status", "Status", DataKind::Text).in_list().sortable().choices(&[
                    ("continuing", "Continuing"),
                    ("ended", "Ended"),
                    ("upcoming", "Upcoming"),
                    ("deleted", "Deleted"),
                ]),
                DataField::new("firstAired", "First aired", DataKind::Date).sortable(),
                DataField::new("runtime", "Runtime (minutes)", DataKind::Integer),
                DataField::new("seriesType", "Series type", DataKind::Text).in_list().sortable().choices(&[
                    ("standard", "Standard"),
                    ("daily", "Daily"),
                    ("anime", "Anime"),
                ]),
                DataField::new("certification", "Certification", DataKind::Text),
            ],
            // What upstream keeps per series and per instance
            // (reference/sonarr/src/NzbDrone.Core/Tv/Series.cs, `SeasonFolder` and
            // `MonitorNewItems`; the choices are `NewItemMonitorTypes` in MonitoringOptions.cs).
            version_fields: vec![
                SettingField::boolean(
                    "seasonFolder",
                    "Season folders",
                    "Whether the episodes of this version are kept in a folder per season.",
                    true,
                ),
                SettingField::one_of(
                    "monitorNewItems",
                    "New seasons",
                    "Whether seasons that appear later are monitored in this version.",
                    &[("all", "All new seasons"), ("none", "None")],
                    "all",
                ),
            ],
            settings: vec![SettingsSection {
                key: settings::TvSettings::KEY.into(),
                label: "Series".into(),
                fields: vec![SettingField::one_of(
                    "episodeTitleRequired",
                    "Episode title required",
                    "Hold an import until the episode's title is known when the naming format uses it.",
                    &[
                        ("always", "Always"),
                        ("bulkSeasonReleases", "Only for bulk season releases"),
                        ("never", "Never"),
                    ],
                    "bulkSeasonReleases",
                )],
            }],
            sort_keys: vec![
                SortKey::new("name", "Name"),
                SortKey::new("added", "Added"),
                SortKey::new("year", "Year"),
                SortKey::new("data.network", "Network"),
                SortKey::new("data.firstAired", "First aired"),
                SortKey::new("data.status", "Status"),
                SortKey::new("data.seriesType", "Series type"),
            ],
            calendar: vec![mediarr_core::media::CalendarDate::of_item("episode", "airDate", "Airs")],
            api: "series".into(),
            id_schemes: vec!["tvdb".into(), "tmdb".into(), "tvmaze".into(), "imdb".into()],
            // Upstream's `MonitorTypes` as the add series form offers them.
            add_options: vec![
                SettingField::one_of(
                    "monitor",
                    "Monitor",
                    "Which episodes are monitored once the series is added.",
                    &[
                        ("all", "All episodes"),
                        ("future", "Future episodes"),
                        ("missing", "Missing episodes"),
                        ("existing", "Existing episodes"),
                        ("recent", "Recent episodes"),
                        ("pilot", "Pilot episode"),
                        ("firstSeason", "First season"),
                        ("lastSeason", "Last season"),
                        ("monitorSpecials", "Monitor specials"),
                        ("unmonitorSpecials", "Unmonitor specials"),
                        ("none", "None"),
                    ],
                    "all",
                ),
                SettingField::boolean(
                    "searchForCutoffUnmetEpisodes",
                    "Search for cutoff unmet episodes",
                    "Once added, look for better releases of the episodes whose files are below the profile's cutoff.",
                    false,
                ),
            ],
            title_settings: vec![SettingField::one_of(
                "seriesType",
                "Series type",
                "How the series numbers its episodes, which decides how releases are searched for, matched and named.",
                &[("standard", "Standard"), ("daily", "Daily"), ("anime", "Anime")],
                "standard",
            )],
        }
    }

    fn register_settings(&self, settings: &mediarr_core::settings::SettingsStore) {
        settings.register::<settings::TvSettings>();
    }

    fn check_item_data(&self, kind: &str, data: &serde_json::Value) -> Result<(), String> {
        if kind != "episode" {
            return Ok(());
        }
        match data.get("absoluteNumber").and_then(serde_json::Value::as_i64) {
            Some(number) if number < 1 => {
                Err(format!("an episode's absolute number counts from 1; {number} is not one"))
            }
            _ => Ok(()),
        }
    }
}

use mediarr_core::settings::Section as _;

/// What series need of the services the extensions bring: adding from TVDB, TMDB or TVmaze,
/// the import pipeline, the searches, the scene mappings, the commands and their schedule.
/// Attached after the metadata, release and import extensions.
#[derive(Debug, Default, Clone, Copy)]
pub struct TvExtension;

pub fn extension() -> Arc<dyn Extension> {
    Arc::new(TvExtension)
}

#[async_trait::async_trait]
impl Extension for TvExtension {
    fn name(&self) -> &'static str {
        "tv"
    }

    fn migrations(&self) -> Vec<Box<dyn mediarr_db::sea_orm_migration::MigrationTrait>> {
        Vec::new()
    }

    async fn attach(&self, core: &Core) -> mediarr_core::Result<()> {
        if core.library().registry().get(MEDIA_TYPE).is_none() {
            return Ok(());
        }
        let series = Arc::new(service::SeriesService::new(core.clone()));
        core.library().set_adder(MEDIA_TYPE, series.clone());
        if let Some(pipeline) = core.service::<mediarr_import::Pipeline>() {
            pipeline.register(MEDIA_TYPE, Arc::new(import::SeriesImport::new(core.clone())));
        }
        if let Some(search) = core.service::<mediarr_releases::search::ReleaseSearch>() {
            search.set_planner(MEDIA_TYPE, Arc::new(planner::SeriesPlanner));
        }
        for command in commands::all(core, &series) {
            core.commands().register(command)?;
        }
        // Upstream refreshes series every 12 hours and its scene mappings every 3.
        core.scheduler().register(
            TaskDefinition::every(commands::REFRESH_SERIES, Duration::from_secs(12 * 3600))
                .min(Duration::from_secs(6 * 3600)),
        )?;
        core.scheduler().register(
            TaskDefinition::every(commands::UPDATE_SCENE_MAPPING, Duration::from_secs(3 * 3600))
                .min(Duration::from_secs(3600)),
        )?;
        core.health().register(Arc::new(RemovedSeriesCheck(series.clone())));
        core.health().register(Arc::new(SeriesNumberingCheck(series.clone())));
        core.provide(series);
        Ok(())
    }
}

/// Upstream's `RemovedSeriesCheck`: series the provider they come from no longer knows.
struct RemovedSeriesCheck(Arc<service::SeriesService>);

#[async_trait::async_trait]
impl HealthCheck for RemovedSeriesCheck {
    fn name(&self) -> &'static str {
        "RemovedSeriesCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["title"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(removed) = removed_series(self.0.core()).await else { return Vec::new() };
        removed
            .into_iter()
            .map(|(provider, series)| HealthIssue {
                source: self.name().into(),
                level: Level::Error,
                message: format!(
                    "Series {} {} removed from {}",
                    series.join(", "),
                    if series.len() == 1 { "was" } else { "were" },
                    self.0.provider_name(&provider)
                ),
            })
            .collect()
    }
}

/// The series marked as gone, each with its TVDB id, by the metadata provider they come from.
async fn removed_series(core: &Core) -> mediarr_core::Result<BTreeMap<String, Vec<String>>> {
    let ids = data::with_status(core, "deleted").await?;
    let mut removed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for title in core.library().titles(&ids).await? {
        let provider = data::numbered_by(&title).unwrap_or_else(|| data::TVDB.to_string());
        removed.entry(provider).or_default().push(match data::tvdb_id(&title) {
            Some(tvdb) => format!("{} (tvdbid {tvdb})", title.name),
            None => title.name,
        });
    }
    Ok(removed)
}

/// Series that are not refreshed because TheTVDB, which their episodes are numbered by, does
/// not answer without the user: it has no key, or refused the one it has.
struct SeriesNumberingCheck(Arc<service::SeriesService>);

#[async_trait::async_trait]
impl HealthCheck for SeriesNumberingCheck {
    fn name(&self) -> &'static str {
        "SeriesNumberingCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec![mediarr_metadata::fetch::PROVIDER_EVENT, "settings/metadata", "title"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Some(reason) = self.0.out_of_reach(data::TVDB) else { return Vec::new() };
        let Ok(count) = data::numbered_by_tvdb(self.0.core()).await else { return Vec::new() };
        if count == 0 {
            return Vec::new();
        }
        vec![HealthIssue {
            source: self.name().into(),
            level: Level::Warning,
            message: format!(
                "{reason}. Series with the season and episode numbers of TheTVDB: {count}. They stay as they are until it answers again, because another source may number them differently. Change this in the metadata settings."
            ),
        }]
    }
}
