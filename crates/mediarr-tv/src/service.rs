//! Series in the library: adding them from their metadata, the monitoring options, refreshing
//! them with their seasons and episodes, deleting them, the series editor, the season pass
//! and taking in folders already on disk (upstream Sonarr's `AddSeriesService`,
//! `EpisodeMonitoredService`, `RefreshSeriesService`, `RefreshEpisodeService`,
//! `SeriesService`, `SeriesEditorController`, `SeasonPassController` and the import of
//! existing series).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use chrono::{DateTime, Duration, Utc};
use mediarr_core::announce::{Body, DeleteReason};
use mediarr_core::commands::{CommandContext, Priority, Trigger};
use mediarr_core::media::library::{
    AddFromSource, ItemChange, NewItem, NewTitle, NewVersion, Title, TitleAdder, TitleChange, TitleDetail,
    VersionChange,
};
use mediarr_core::root_folders::{RootFolder, UnmappedFolder};
use mediarr_core::{Core, Error, Result};
use mediarr_import::{Pipeline, Work};
use mediarr_metadata::Gateway;
use mediarr_metadata::fetch::Mode;
use mediarr_metadata::gateway::Title as Found;
use mediarr_metadata::model::{Episode, Freshness, Hit, Series};
use mediarr_metadata::provider::{Query, Scope};
use mediarr_releases::naming::build_folder_name;
use mediarr_releases::service::Releases;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinSet;
use utoipa::ToSchema;

use crate::data::{self, SeriesType};
use crate::{MEDIA_TYPE, TITLE_DATA, commands};

/// What to monitor of a series (upstream's `MonitorTypes`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesMonitorType)]
pub enum MonitorType {
    #[default]
    All,
    Future,
    Missing,
    Existing,
    Recent,
    Pilot,
    FirstSeason,
    LastSeason,
    MonitorSpecials,
    UnmonitorSpecials,
    None,
    /// Leave the episodes as they are.
    Skip,
}

impl MonitorType {
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_value(Value::String(text.to_string())).ok().or(match text {
            "latestSeason" => Some(MonitorType::LastSeason),
            "unknown" => Some(MonitorType::Skip),
            _ => None,
        })
    }

    pub fn of(options: &Value) -> Self {
        options.get("monitor").and_then(Value::as_str).and_then(Self::parse).unwrap_or_default()
    }
}

/// What becomes of seasons that appear later (upstream's `NewItemMonitorTypes`).
pub fn monitors_new_seasons(version_data: &Value) -> bool {
    version_data.get("monitorNewItems").and_then(Value::as_str) != Some("none")
}

/// Whether two names of versions are one, as the library compares them.
fn same_name(a: &str, b: &str) -> bool {
    mediarr_core::text::id_key(a) == mediarr_core::text::id_key(b)
}

/// How to delete series.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
#[schema(as = SeriesDeleteOptions)]
pub struct DeleteOptions {
    /// Delete the series' folders too (into the recycle bin when one is set).
    pub delete_files: bool,
    /// Keep import lists from adding the series again.
    pub add_import_exclusion: bool,
}

/// Many series changed at once (upstream's series editor).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = SeriesEditorChange)]
pub struct EditorChange {
    pub title_ids: Vec<i64>,
    #[schema(required = false)]
    pub monitored: Option<bool>,
    /// `all` or `none`.
    #[schema(required = false)]
    pub monitor_new_items: Option<String>,
    #[schema(required = false)]
    pub profile_id: Option<i64>,
    #[schema(required = false)]
    pub series_type: Option<SeriesType>,
    #[schema(required = false)]
    pub season_folder: Option<bool>,
    /// Moves the versions the change is for to this root folder. Each keeps its place below it.
    #[schema(required = false)]
    pub root_folder_id: Option<i64>,
    /// With a new root folder: move the files along. The command `BulkMoveSeries` does that once the
    /// rest is saved, and each version has its new folder when its files are there.
    pub move_files: bool,
    #[schema(required = false)]
    pub tags: Option<Vec<i64>>,
    /// `add`, `remove` or `replace` (the default).
    #[schema(required = false)]
    pub apply_tags: Option<String>,
    /// The version, by its name, that the quality profile, the monitored state, the choices for
    /// seasons and the root folder are for. Without a name they are for the default version of
    /// each series, except that turning monitoring off reaches every version.
    #[schema(required = false)]
    pub version: Option<String>,
    /// Makes those changes to every version.
    #[schema(required = false)]
    pub all_versions: bool,
}

/// What became of a bulk change.
#[derive(Debug, Default)]
pub struct Edited {
    /// The series that were changed, as they are now.
    pub titles: Vec<Title>,
    /// The names of those that could not be changed, each with the reason.
    pub failed: Vec<(String, Error)>,
}

/// What a bulk change does to one series.
struct Planned {
    title_id: i64,
    versions: Vec<(i64, VersionChange)>,
    series_type: Option<SeriesType>,
    tags: Option<Vec<i64>>,
    /// The versions whose files are to move, as the command that moves them names them.
    to_move: Vec<Value>,
}

/// How far a bulk change is.
#[derive(Default)]
struct Progress {
    changed: Vec<i64>,
    failed: Vec<(String, Error)>,
    to_move: Vec<Value>,
}

impl Progress {
    /// Notes what became of one series. An error is given back, and ends the whole change, when it
    /// is not the trouble of this one alone, as a folder that another title uses is, or files
    /// that are being moved.
    fn keep(&mut self, name: &str, saved: Result<Planned>) -> Result<()> {
        match saved {
            Ok(planned) => {
                self.changed.push(planned.title_id);
                self.to_move.extend(planned.to_move);
            }
            Err(error @ (Error::Invalid(_) | Error::Conflict(_) | Error::NotFound(_))) => {
                self.failed.push((name.to_string(), error));
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }
}

/// One season's monitoring in the season pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeasonPassSeason {
    pub season_number: i32,
    pub monitored: bool,
}

/// One series in the season pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeasonPassSeries {
    pub title_id: i64,
    /// The version the change is for; every version of the series when left out.
    #[serde(default)]
    pub version_id: Option<i64>,
    #[serde(default)]
    pub monitored: Option<bool>,
    #[serde(default)]
    pub seasons: Vec<SeasonPassSeason>,
}

/// The season pass: seasons monitored for many series at once, or a monitoring option
/// applied to them (upstream's `SeasonPassResource`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeasonPass {
    pub series: Vec<SeasonPassSeries>,
    #[serde(default)]
    pub monitor: Option<MonitorType>,
}

/// A folder of a root folder that no series of the library uses, with what the metadata
/// providers think it is.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesImportCandidate)]
pub struct ImportCandidate {
    pub name: String,
    pub path: String,
    /// The series that fit the folder's name, the likeliest first.
    pub matches: Vec<Hit>,
    /// A series of the library already uses the first match's id.
    #[schema(required = true)]
    pub existing_title_id: Option<i64>,
}

/// One folder to take in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = SeriesImportExisting)]
pub struct ImportExisting {
    pub root_folder_id: i64,
    /// The folder's name inside the root folder.
    pub folder: String,
    /// `tvdb`, `tmdb` or `tvmaze`.
    #[serde(default = "tvdb")]
    pub source: String,
    pub id: String,
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default = "yes")]
    pub monitored: bool,
    #[serde(default)]
    pub monitor: MonitorType,
    #[serde(default)]
    pub series_type: SeriesType,
    #[serde(default = "yes")]
    pub season_folder: bool,
    /// `all` or `none`.
    #[serde(default)]
    pub monitor_new_items: Option<String>,
    #[serde(default)]
    pub search_for_cutoff_unmet_episodes: bool,
    #[serde(default)]
    pub tags: Vec<i64>,
    /// Look for missing episodes right after.
    #[serde(default)]
    pub search: bool,
}

fn yes() -> bool {
    true
}

fn tvdb() -> String {
    "tvdb".into()
}

/// What changed of a series' episodes in a refresh (upstream's `EpisodeInfoRefreshedEvent`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesEpisodeRefresh)]
pub struct EpisodeRefresh {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

static FOLDER_IDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\[{(]\s*(tvdb|tmdb|imdb|tvmaze)(?:id)?\s*[-=:]\s*(tt\d+|\d+)\s*[\]})]")
        .expect("a fixed pattern")
});
static FOLDER_YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\((\d{4})\)").expect("a fixed pattern"));

/// What a series folder's name says: ids written into it, the title and the year.
fn read_folder(name: &str) -> (Vec<(String, String)>, String, Option<i32>) {
    let ids: Vec<(String, String)> = FOLDER_IDS
        .captures_iter(name)
        .filter_map(|c| Some((c.get(1)?.as_str().to_ascii_lowercase(), c.get(2)?.as_str().to_string())))
        .collect();
    let year = FOLDER_YEAR.captures(name).and_then(|c| c.get(1)).and_then(|y| y.as_str().parse().ok());
    let term = FOLDER_YEAR.replace_all(&FOLDER_IDS.replace_all(name, ""), "").replace(['.', '_'], " ");
    (ids, term.split_whitespace().collect::<Vec<_>>().join(" "), year)
}

/// Series of a bulk change read from the library at a time.
const CHANGED_AT_ONCE: usize = 200;

/// How long after it aired an episode the providers list only then is still searched for
/// (upstream's `EpisodeRefreshedService`).
const LATE_DAYS: i64 = 14;

/// Folders looked up side by side; the providers' rate limits hold them back further.
const LOOKUPS_AT_ONCE: usize = 8;

/// The series a folder's name fits, the likeliest first. It fails when no provider could be asked,
/// which says nothing about the folder.
async fn series_named(gateway: &Gateway, folder: &str) -> Result<Vec<Hit>> {
    let (ids, term, year) = read_folder(folder);
    let found = match ids.first() {
        Some((scheme, id)) => gateway.lookup(MEDIA_TYPE, scheme, id).await,
        None => {
            gateway
                .search(MEDIA_TYPE, &Query { term, year, scope: Scope::Title, artist: None, limit: 10 })
                .await
        }
    };
    match found {
        Ok((matches, _)) => Ok(matches),
        // Nobody knows the id in the name, or the name has no word to search for.
        Err(mediarr_metadata::Error::NotFound(_) | mediarr_metadata::Error::Invalid(_)) => Ok(Vec::new()),
        Err(error) => {
            tracing::debug!(%folder, %error, "no series could be looked up for a folder");
            Err(error.into())
        }
    }
}

/// The series in an answer of the metadata service.
fn series_of(answer: mediarr_metadata::Result<(Found, Freshness)>) -> Result<(Series, Freshness)> {
    match answer? {
        (Found::Series(series), freshness) => Ok((*series, freshness)),
        _ => Err(Error::Internal("the metadata service answered with something that is not a series".into())),
    }
}

/// The place of a provider in the order they are asked in; the last for one that is not asked.
fn place_in(order: &[String], provider: &str) -> usize {
    order.iter().position(|p| p == provider).unwrap_or(usize::MAX)
}

/// Why a refresh changed nothing: it would have brought another provider's numbers.
fn kept_as_it_is(reason: &str) -> String {
    format!("the series stays as it is, with the episodes it has: {reason}")
}

/// What a bulk change does to a series as it is now.
fn plan(title: &Title, change: &EditorChange, root: Option<&RootFolder>) -> Planned {
    let mut versions = Vec::new();
    let mut to_move = Vec::new();
    let default = title.versions.iter().min_by_key(|v| v.position).map(|v| v.id);
    for version in &title.versions {
        // Each version has settings of its own, which a change for another one of the
        // versions must not overwrite.
        let chosen = change.all_versions
            || match &change.version {
                Some(name) => same_name(&version.name, name),
                None => default == Some(version.id),
            };
        if !chosen {
            if change.version.is_none() && change.monitored == Some(false) {
                let off = VersionChange { monitored: Some(false), ..Default::default() };
                versions.push((version.id, off));
            }
            continue;
        }
        let mut data = json!({});
        if let Some(new_items) = &change.monitor_new_items {
            data["monitorNewItems"] = json!(new_items);
        }
        if let Some(folders) = change.season_folder {
            data["seasonFolder"] = json!(folders);
        }
        let mut version_change = VersionChange {
            monitored: change.monitored,
            profile_id: change.profile_id,
            data: data.as_object().is_some_and(|o| !o.is_empty()).then_some(data),
            ..Default::default()
        };
        if let Some(root) = root
            && version.root_folder_id != Some(root.id)
        {
            if change.move_files {
                to_move.push(json!({ "seriesId": title.id, "versionId": version.id }));
            } else {
                version_change.root_folder_id = Some(root.id);
            }
        }
        if version_change != VersionChange::default() {
            versions.push((version.id, version_change));
        }
    }
    let tags = change.tags.as_ref().map(|tags| {
        let mut current = title.tags.clone();
        match change.apply_tags.as_deref() {
            Some("add") => current.extend(tags.iter().copied()),
            Some("remove") => current.retain(|t| !tags.contains(t)),
            _ => current = tags.clone(),
        }
        current.sort_unstable();
        current.dedup();
        current
    });
    Planned {
        title_id: title.id,
        versions,
        series_type: change.series_type.filter(|wanted| SeriesType::of(title) != *wanted),
        tags,
        to_move,
    }
}

/// What the library knows of series besides the core.
#[derive(Debug, Clone)]
pub struct SeriesService {
    core: Core,
}

impl SeriesService {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    fn gateway(&self) -> Result<Arc<Gateway>> {
        self.core
            .service::<Gateway>()
            .ok_or_else(|| Error::Internal("the metadata service is not running".into()))
    }

    fn pipeline(&self) -> Option<Arc<Pipeline>> {
        self.core.service::<Pipeline>()
    }

    /// A series in full from the metadata providers, TVDB first and TMDB and TVmaze after it
    /// unless the user set another order.
    pub async fn fetch(&self, source: &str, id: &str, mode: Mode) -> Result<Series> {
        Ok(series_of(self.gateway()?.title(MEDIA_TYPE, source, id, mode).await)?.0)
    }

    /// A series of the library, read from its providers again, with what each of them answered.
    ///
    /// Its seasons and episodes come from the provider that numbers them already, because each
    /// numbers them its own way, or from TheTVDB, which may take over from any other.
    /// `Error::NotFound` means that the provider that numbers them has no such series any more.
    /// When that provider does not answer this fails, whatever the others know, and the series
    /// is to stay as it is.
    pub async fn fetch_again(&self, detail: &TitleDetail) -> Result<(Series, Freshness)> {
        let gateway = self.gateway()?;
        let title = &detail.title;
        let mut known: Vec<(String, String)> =
            data::tvdb_id(title).map(|id| (data::TVDB.to_string(), id.to_string())).into_iter().collect();
        for scheme in ["tmdb", "tvmaze", "imdb"] {
            known.extend(title.links.get(scheme).map(|id| (scheme.to_string(), id.clone())));
        }
        known.extend(title.foreign_id.split_once(':').map(|(s, i)| (s.to_string(), i.to_string())));
        let numbered_by = data::numbered_by(title);
        // Asked for by the identifier of the provider that numbers it: only then can that one say
        // that the series is gone, and the identifier of another may lead it to another series.
        let own = known.iter().find(|(scheme, _)| numbered_by.as_ref() == Some(scheme));
        let Some(first @ (source, id)) = own.or(known.first()) else {
            return Err(Error::invalid("the series has no id to refresh it by"));
        };
        let order = self.order();
        let is_asked = |provider: &str| place_in(&order, provider) != usize::MAX;
        let present = match numbered_by.as_deref() {
            Some(present) if is_asked(present) => present,
            Some(data::TVDB) => data::TVDB,
            // Nobody numbers it, or one that is no longer among the sources. The others may not
            // know that one's identifier, so theirs are used, and TheTVDB may take over from any.
            _ => {
                if let Some(found) = self.asked_at_tvdb(title).await {
                    return Ok(found);
                }
                let others = || known.iter().filter(|(scheme, _)| numbered_by.as_ref() != Some(scheme));
                let theirs = others().find(|(scheme, _)| scheme != data::TVDB && is_asked(scheme));
                let (source, id) = theirs.or_else(|| others().next()).unwrap_or(first);
                return series_of(gateway.title(MEDIA_TYPE, source, id, Mode::Refresh).await);
            }
        };
        if present == data::TVDB
            && let Some(reason) = self.left_out(data::TVDB)
        {
            return Err(Error::conflict(kept_as_it_is(&reason)));
        }
        let tvdb_first = place_in(&order, data::TVDB) < place_in(&order, present);
        if tvdb_first && let Some(found) = self.asked_at_tvdb(title).await {
            return Ok(found);
        }
        match series_of(gateway.title_from(MEDIA_TYPE, present, source, id, Mode::Refresh).await) {
            Ok(found) if found.0.episodes.is_empty() => {
                // Those of another provider stand in for the episodes this one does not list yet.
                let filled = series_of(gateway.title(MEDIA_TYPE, source, id, Mode::Normal).await);
                Ok(filled.ok().filter(|(s, _)| s.sources.first() == found.0.sources.first()).unwrap_or(found))
            }
            Err(Error::NotFound(what)) => {
                let taken_over =
                    if tvdb_first || present == data::TVDB { None } else { self.asked_at_tvdb(title).await };
                taken_over.ok_or(Error::NotFound(what))
            }
            Err(Error::Unavailable(why)) => Err(Error::unavailable(kept_as_it_is(&why))),
            answer => answer,
        }
    }

    /// The series as TheTVDB has it, by the identifier the library knows it by there, when that
    /// provider can be asked and lists its episodes.
    async fn asked_at_tvdb(&self, title: &Title) -> Option<(Series, Freshness)> {
        if self.out_of_reach(data::TVDB).is_some() {
            return None;
        }
        let id = data::tvdb_id(title)?.to_string();
        let gateway = self.gateway().ok()?;
        let found = gateway.title_from(MEDIA_TYPE, data::TVDB, data::TVDB, &id, Mode::Refresh).await;
        series_of(found).ok().filter(|(series, _)| !series.episodes.is_empty())
    }

    /// The metadata providers of series in their order.
    fn order(&self) -> Vec<String> {
        let gateway = self.gateway().ok();
        gateway.and_then(|g| g.settings().sources.remove(MEDIA_TYPE)).map(|o| o.lookup).unwrap_or_default()
    }

    pub(crate) fn provider_name(&self, id: &str) -> String {
        let status = self.gateway().ok().and_then(|gateway| gateway.provider(id).ok());
        status.map_or_else(|| id.to_string(), |status| status.name)
    }

    /// Why a provider is not asked for series at all, if it is not: it has no key, or the user
    /// took it off the sources.
    fn left_out(&self, provider: &str) -> Option<String> {
        let status = self.gateway().ok()?.provider(provider).ok()?;
        if !self.order().iter().any(|p| p == provider) {
            Some(format!("{} is not among the sources of series", status.name))
        } else {
            (!status.configured).then(|| format!("{} needs a key, and none is set", status.name))
        }
    }

    /// Why a provider cannot answer until the user does something, if so.
    pub(crate) fn out_of_reach(&self, provider: &str) -> Option<String> {
        self.left_out(provider).or_else(|| {
            let status = self.gateway().ok()?.provider(provider).ok()?;
            status.key_rejected.then(|| format!("{} refused the key that is set", status.name))
        })
    }

    /// Refuses seasons and episodes of another provider than the one the library has them from
    /// when they would push out episodes: with those go their files and what is monitored.
    /// TheTVDB may take over from any other and none from it, since releases are numbered as it
    /// does. Among the others, one that is asked before the present one may when it has every
    /// episode of the library.
    fn check_numbering(&self, detail: &TitleDetail, series: &Series) -> Result<()> {
        let (Some(present), Some(first)) = (data::numbered_by(&detail.title), series.sources.first()) else {
            return Ok(());
        };
        if *first == present || first == data::TVDB {
            return Ok(());
        }
        let order = self.order();
        let has_all = || {
            let places: HashSet<(i32, i32)> = series.episodes.iter().map(|e| (e.season, e.number)).collect();
            data::episodes(detail).iter().all(|e| places.contains(&(e.season, e.number)))
        };
        if present != data::TVDB && place_in(&order, first) < place_in(&order, &present) && has_all() {
            return Ok(());
        }
        let reason = format!(
            "{} numbers them, and the answer came from {}",
            self.provider_name(&present),
            self.provider_name(first)
        );
        Err(Error::conflict(kept_as_it_is(&reason)))
    }

    /// The title as it is stored now, without its episodes.
    async fn stored(&self, title_id: i64) -> Result<Title> {
        let found = self.core.library().titles(&[title_id]).await?.pop();
        found.ok_or_else(|| Error::not_found(format!("title {title_id}")))
    }

    /// The series of the library, in full.
    pub async fn detail(&self, title_id: i64) -> Result<TitleDetail> {
        let detail = self.core.library().get_title(title_id).await?;
        if detail.title.media_type != MEDIA_TYPE {
            return Err(Error::invalid(format!("title {title_id} is not a series")));
        }
        Ok(detail)
    }

    /// The folder name the naming settings give a series.
    async fn folder_name(&self, series: &Series, series_type: SeriesType) -> Result<String> {
        let releases = self
            .core
            .service::<Releases>()
            .ok_or_else(|| Error::Internal("the release pipeline is not running".into()))?;
        let config = releases.naming(MEDIA_TYPE).await?;
        let mut data = data::title_data(series);
        data["seriesType"] = json!(series_type.as_str());
        let title = Title {
            id: 0,
            media_type: MEDIA_TYPE.into(),
            foreign_id: data::foreign_id(series).unwrap_or_default(),
            name: series.title.clone(),
            sort_name: series.title.to_lowercase(),
            year: series.year,
            overview: None,
            data,
            added_at: Utc::now(),
            updated_at: Utc::now(),
            tags: Vec::new(),
            links: data::links_of(series),
            versions: Vec::new(),
        };
        build_folder_name(mediarr_releases::ReleaseKind::Episode, &config, &data::naming_title(&title))
            .map_err(|e| Error::invalid(format!("the folder name could not be built: {e}")))
    }

    /// The title of the library a series is already in, by any of its ids.
    async fn existing(&self, series: &Series) -> Result<Option<i64>> {
        for scheme in ["tvdb", "tmdb", "tvmaze", "imdb"] {
            if let Some(id) = series.ids.get(scheme).filter(|v| !v.is_empty() && v.as_str() != "0")
                && let Some(found) = self.core.library().find_by_link(MEDIA_TYPE, scheme, id).await?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// Adds a series from its metadata, with its seasons and episodes, monitored as the
    /// options say.
    pub async fn add_series(&self, request: AddFromSource) -> Result<TitleDetail> {
        self.core.events().allow_change()?;
        if request.media_type != MEDIA_TYPE {
            return Err(Error::invalid(format!("this adds series, not {}", request.media_type)));
        }
        let series = self.fetch(&request.source, &request.id, Mode::Normal).await?;
        if let Some(existing) = self.existing(&series).await? {
            return Err(Error::Conflict(format!(
                "{} is already in the library (title {existing})",
                series.title
            )));
        }
        let options = if request.options.is_object() { request.options.clone() } else { json!({}) };
        let series_type = options
            .get("seriesType")
            .and_then(Value::as_str)
            .and_then(SeriesType::parse)
            .or_else(|| {
                request.version_data.get("seriesType").and_then(Value::as_str).and_then(SeriesType::parse)
            })
            .unwrap_or_default();
        let monitor = MonitorType::of(&options);
        // A name the program makes itself may be another title's; a second one of that name is
        // told apart by its year. The folder stays reserved until the title is recorded.
        let mut reserved = None;
        let folder = match &request.folder {
            Some(folder) if !folder.trim().is_empty() => folder.trim().to_string(),
            _ => {
                let wanted = self.folder_name(&series, series_type).await?;
                let year = series.year.map(|year| year.to_string());
                let free =
                    self.core.library().free_folder(request.root_folder_id, &wanted, year.as_deref()).await?;
                let name = free.name();
                reserved = Some(free);
                name
            }
        };
        let descriptor = self.core.library().registry().require(MEDIA_TYPE)?.clone();
        let mut version_data = json!({});
        if let Some(object) = request.version_data.as_object() {
            for (key, value) in object {
                if descriptor.version_fields.iter().any(|f| &f.key == key) {
                    version_data[key] = value.clone();
                }
            }
        }
        for key in ["seasonFolder", "monitorNewItems"] {
            if version_data.get(key).is_none()
                && let Some(value) = options.get(key)
            {
                version_data[key] = value.clone();
            }
        }
        let mut title_data = data::title_data(&series);
        title_data["seriesType"] = json!(series_type.as_str());
        title_data[data::LAST_SYNC] = data::synced_now();
        if let Some(method) = options.get("addMethod").and_then(Value::as_str) {
            title_data["addMethod"] = json!(method);
        }
        // The dates a refresh would give: without them a finished series whose episodes have
        // none would count as not aired until the next refresh, which may be a month away.
        let anime = series_type == SeriesType::Anime;
        let mut dated = series.clone();
        dated.episodes = data::distinct_episodes(&series, anime);
        adjust_air_times(&series, data::status_of(&series), &mut dated.episodes);
        let new = NewTitle {
            media_type: MEDIA_TYPE.into(),
            foreign_id: data::foreign_id(&series)
                .unwrap_or_else(|| format!("{}:{}", request.source, request.id)),
            name: series.title.clone(),
            sort_name: None,
            year: series.year,
            overview: series.overview.clone(),
            data: title_data,
            items: data::new_items(&dated, anime),
            versions: vec![NewVersion {
                name: request.version_name.clone().unwrap_or_else(|| descriptor.default_version_name.clone()),
                root_folder_id: request.root_folder_id,
                folder: Some(folder),
                profile_id: request.profile_id,
                monitored: request.monitored,
                data: version_data,
                tags: Vec::new(),
                detached_path: None,
            }],
            tags: request.tags.clone(),
            links: data::links_of(&series),
        };
        let detail = self.core.library().add_title(new).await?;
        drop(reserved);
        let title_id = detail.title.id;
        tracing::info!(series = %series.title, title_id, "added a series");
        // Which episodes are missing or there already is known once the folder was read; until
        // then nothing is monitored for those two, so that nothing is searched for meanwhile.
        let by_files = matches!(monitor, MonitorType::Missing | MonitorType::Existing);
        let version_id = detail.title.versions.first().map(|v| v.id);
        if let Some(version_id) = version_id {
            let at_first = if by_files { MonitorType::None } else { monitor };
            self.apply_monitoring(title_id, version_id, at_first).await?;
        }
        if let Err(error) = crate::scene::update_title(&self.core, title_id).await {
            tracing::debug!(%error, "the scene mappings of an added series could not be read");
        }
        let detail = self.core.library().get_title(title_id).await?;
        let version = detail.title.versions.first();
        let info = mediarr_import::announce::title_info(&self.core, &detail.title, version).await;
        self.core.events().announce(Body::TitleAdded { title: info });
        if let Err(error) = self.core.apply_auto_tags(&[title_id]).await {
            tracing::debug!(%error, "auto tags could not be applied to an added series");
        }
        // The folder may already hold episodes.
        if let Some(pipeline) = self.pipeline()
            && let Err(error) = pipeline.rescan_title(title_id).await
        {
            tracing::debug!(%error, "the folder of an added series could not be scanned");
        }
        if let Some(version_id) = version_id {
            if by_files {
                self.apply_monitoring(title_id, version_id, monitor).await?;
            }
            self.monitor_listed_seasons(title_id, version_id, &options).await?;
        }
        let missing = request.search
            || options.get("searchForMissingEpisodes").and_then(Value::as_bool).unwrap_or(false);
        let cutoff = options.get("searchForCutoffUnmetEpisodes").and_then(Value::as_bool).unwrap_or(false);
        // Both together are every monitored season, searched once (upstream's
        // `SeriesScannedHandler`).
        let search = match (missing, cutoff) {
            (true, true) => Some(commands::SERIES_SEARCH),
            (true, false) => Some(commands::MISSING_EPISODE_SEARCH),
            (false, true) => Some(commands::CUTOFF_UNMET_EPISODE_SEARCH),
            (false, false) => None,
        };
        if request.monitored
            && let Some(name) = search
        {
            self.core
                .commands()
                .push(name, json!({ "seriesId": title_id }), Priority::Normal, Trigger::System)
                .await?;
        }
        self.core.library().get_title(title_id).await
    }

    /// Seasons a list says are monitored or not (another Sonarr's, with season monitoring
    /// synced): those are monitored as it says, with their episodes.
    async fn monitor_listed_seasons(&self, title_id: i64, version_id: i64, options: &Value) -> Result<()> {
        let Some(parts) = options.get("monitoredParts").and_then(Value::as_array) else { return Ok(()) };
        let detail = self.detail(title_id).await?;
        let seasons = data::seasons(&detail);
        for part in parts {
            let (Some(number), Some(monitored)) =
                (part.get("number").and_then(Value::as_i64), part.get("monitored").and_then(Value::as_bool))
            else {
                continue;
            };
            if let Some(season) = seasons.iter().find(|s| s.number == Some(number as i32)) {
                self.core.library().set_items_monitored(version_id, &[season.id], monitored, true).await?;
            }
        }
        Ok(())
    }

    /// The episodes that have a file in a version.
    async fn with_files(&self, version_id: i64) -> Result<HashSet<i64>> {
        Ok(self.core.files().of_version(version_id).await?.into_iter().flat_map(|f| f.item_ids).collect())
    }

    /// Sets which seasons and episodes are monitored in a version (upstream's
    /// `EpisodeMonitoredService.SetEpisodeMonitoredStatus`).
    pub async fn apply_monitoring(&self, title_id: i64, version_id: i64, monitor: MonitorType) -> Result<()> {
        if monitor == MonitorType::Skip {
            return Ok(());
        }
        let detail = self.detail(title_id).await?;
        let has_file = self.with_files(version_id).await?;
        let now = Utc::now();
        let episodes = data::episodes(&detail);
        let seasons = data::seasons(&detail);
        let first_season = seasons.iter().filter_map(|s| s.number).filter(|n| *n > 0).min().unwrap_or(0);
        let last_season = seasons.iter().filter_map(|s| s.number).max().unwrap_or(0);
        let mut on: Vec<i64> = Vec::new();
        let mut off: Vec<i64> = Vec::new();
        let specials_only = matches!(monitor, MonitorType::MonitorSpecials | MonitorType::UnmonitorSpecials);
        for episode in &episodes {
            let air = episode.air_date_utc();
            let wanted = match monitor {
                MonitorType::All => episode.season > 0,
                MonitorType::Future => episode.season > 0 && air.is_none_or(|a| a >= now),
                MonitorType::Missing => episode.season > 0 && !has_file.contains(&episode.item.id),
                MonitorType::Existing => episode.season > 0 && has_file.contains(&episode.item.id),
                MonitorType::Pilot => {
                    episode.season > 0 && episode.season == first_season && episode.number == 1
                }
                MonitorType::FirstSeason => episode.season > 0 && episode.season == first_season,
                MonitorType::LastSeason => episode.season > 0 && episode.season == last_season,
                MonitorType::Recent => {
                    episode.season > 0
                        && air.is_none_or(|a| (a < now && now - a <= Duration::days(90)) || a > now)
                }
                MonitorType::MonitorSpecials | MonitorType::UnmonitorSpecials => {
                    if episode.season != 0 {
                        continue;
                    }
                    monitor == MonitorType::MonitorSpecials
                }
                MonitorType::None | MonitorType::Skip => false,
            };
            if wanted { on.push(episode.item.id) } else { off.push(episode.item.id) }
        }
        // The seasons, as upstream decides them once the episodes are set.
        let status = data::text(&detail.title.data, "status").unwrap_or_default();
        let monitored_seasons: HashSet<i32> = episodes
            .iter()
            .filter(|e| {
                if on.contains(&e.item.id) {
                    return true;
                }
                // Episodes left alone keep their state.
                specials_only && e.season != 0 && e.monitored_in(version_id)
            })
            .map(|e| e.season)
            .collect();
        for season in &seasons {
            let number = season.number.unwrap_or(0);
            if specials_only && number != 0 {
                continue;
            }
            let monitored = if number > 0
                && number == last_season
                && (monitor == MonitorType::All
                    || (monitor == MonitorType::Future
                        && matches!(status.as_str(), "continuing" | "upcoming")))
            {
                true
            } else if number == first_season && monitor == MonitorType::Pilot {
                false
            } else {
                monitored_seasons.contains(&number)
            };
            if monitored { on.push(season.id) } else { off.push(season.id) }
        }
        let library = self.core.library();
        if !on.is_empty() {
            library.set_items_monitored(version_id, &on, true, false).await?;
        }
        if !off.is_empty() {
            library.set_items_monitored(version_id, &off, false, false).await?;
        }
        Ok(())
    }

    /// Reads a series from its providers again, with its seasons and episodes, and looks at
    /// its files (upstream's `RefreshSeriesService` and `RefreshEpisodeService`).
    pub async fn refresh(&self, title_id: i64, trigger: Trigger) -> Result<Title> {
        let detail = self.detail(title_id).await?;
        let listed_now = match self.read_again(&detail).await {
            Ok(listed_now) => listed_now,
            Err(error) => {
                self.look_at_files_anyway(&detail.title, trigger).await;
                return Err(error);
            }
        };
        self.look_at_files(title_id, trigger).await?;
        if let Err(error) = self.search_late(title_id, &listed_now).await {
            tracing::warn!(%error, "the new episodes of a series could not be searched for");
        }
        Ok(self.core.library().get_title(title_id).await?.title)
    }

    /// What follows a refresh: the folder gets the name the settings give it and is scanned
    /// when they say so, and the automatic tags are set.
    async fn look_at_files(&self, title_id: i64, trigger: Trigger) -> Result<()> {
        let settings = self.core.settings().get::<mediarr_core::media_settings::MediaManagementSettings>();
        use mediarr_core::media_settings::RescanAfterRefresh;
        let rescan = match settings.rescan_after_refresh {
            RescanAfterRefresh::Always => true,
            RescanAfterRefresh::AfterManual => trigger == Trigger::Manual,
            RescanAfterRefresh::Never => false,
        };
        if let Some(pipeline) = self.pipeline()
            && let Err(error) = pipeline.follow_folder_names(title_id).await
        {
            tracing::warn!(%error, "the folder of a refreshed series could not be renamed");
        }
        if rescan && let Some(pipeline) = self.pipeline() {
            match pipeline.rescan_title(title_id).await {
                // The files are being worked on; the series itself is up to date.
                Err(Error::Conflict(why)) => {
                    tracing::warn!(title_id, %why, "a refreshed series was not scanned")
                }
                scanned => {
                    scanned?;
                }
            }
        } else if let Err(error) = self.core.apply_auto_tags(&[title_id]).await {
            tracing::debug!(%error, "auto tags could not be applied to a refreshed series");
        }
        Ok(())
    }

    /// [`SeriesService::look_at_files`] for a series whose metadata was not read. No other
    /// regular task looks at its folder, and a source may be without its key for good.
    async fn look_at_files_anyway(&self, title: &Title, trigger: Trigger) {
        if let Err(error) = self.look_at_files(title.id, trigger).await {
            tracing::warn!(series = %title.name, %error, "a series that was not refreshed was not scanned either");
        }
    }

    /// Reads the metadata of a series again and stores it. Gives the episodes to search for
    /// now, see [`SeriesService::bring_episodes`].
    async fn read_again(&self, detail: &TitleDetail) -> Result<Vec<i64>> {
        let title = &detail.title;
        let title_id = title.id;
        let (series, freshness) = match self.fetch_again(detail).await {
            Ok(found) => found,
            Err(Error::NotFound(what)) => {
                // A copy that answers in its place may lack the series; the provider itself has
                // not said so.
                let numbered_by = data::numbered_by(title);
                if let Some(reason) = numbered_by.as_deref().and_then(|provider| self.out_of_reach(provider))
                {
                    return Err(Error::conflict(kept_as_it_is(&reason)));
                }
                self.mark_deleted(title_id).await?;
                return Err(Error::NotFound(what));
            }
            Err(other) => return Err(other),
        };
        self.check_numbering(detail, &series)?;
        let writing = TITLE_DATA.lock().await;
        // Read again: what was stored while the metadata was fetched, such as another series
        // type, is kept.
        let current = self.stored(title_id).await?;
        let series_type = SeriesType::of(&current);
        let mut new_data = data::title_data(&series);
        new_data[data::LAST_SYNC] = data::synced_now();
        // Keep what is the library's own and not the provider's.
        if let (Some(object), Some(old)) = (new_data.as_object_mut(), current.data.as_object()) {
            for (key, value) in old {
                if !object.contains_key(key) {
                    object.insert(key.clone(), value.clone());
                }
            }
        }
        let mut links = data::links_of(&series);
        if !data::all_answered(&freshness) {
            data::keep_identifiers(&mut links, &current.links, &mut new_data, &current.data);
        }
        let change = TitleChange {
            name: Some(series.title.clone()),
            sort_name: None,
            year: Some(series.year),
            overview: Some(series.overview.clone()),
            data: Some(new_data),
            links: Some(links),
        };
        self.core.library().update_title(title_id, change).await?;
        drop(writing);
        let (outcome, listed_now) = self.bring_episodes(title_id, &series, series_type).await?;
        tracing::info!(
            series = %series.title,
            added = outcome.added,
            updated = outcome.updated,
            removed = outcome.removed,
            "refreshed a series"
        );
        if let Err(error) = crate::scene::update_title(&self.core, title_id).await {
            tracing::debug!(%error, "the scene mappings of a refreshed series could not be read");
        }
        Ok(listed_now)
    }

    /// Marks a series its provider no longer has as deleted, as upstream does.
    async fn mark_deleted(&self, title_id: i64) -> Result<()> {
        let _writing = TITLE_DATA.lock().await;
        let mut data = self.stored(title_id).await?.data;
        if data::text(&data, "status").as_deref() != Some("deleted") {
            data["status"] = json!("deleted");
            let change = TitleChange { data: Some(data), ..Default::default() };
            self.core.library().update_title(title_id, change).await?;
        }
        Ok(())
    }

    /// Brings the seasons and episodes of a series in line with the provider: new ones added,
    /// known ones updated (an episode the provider moved keeps its files), those gone removed.
    pub async fn refresh_episodes(
        &self,
        title_id: i64,
        series: &Series,
        series_type: SeriesType,
    ) -> Result<EpisodeRefresh> {
        Ok(self.bring_episodes(title_id, series, series_type).await?.0)
    }

    /// [`SeriesService::refresh_episodes`], also naming the episodes that releases can be
    /// looked for only from now on: the added ones of a series that had episodes before, and
    /// anime episodes that got their absolute number.
    async fn bring_episodes(
        &self,
        title_id: i64,
        series: &Series,
        series_type: SeriesType,
    ) -> Result<(EpisodeRefresh, Vec<i64>)> {
        let library = self.core.library();
        let detail = self.detail(title_id).await?;
        self.check_numbering(&detail, series)?;
        let had_episodes = detail.items.iter().any(|i| i.kind == "episode");
        // When a provider lists no episodes, those of the next one fill in for them, with that
        // one's numbers. The library then keeps those it has from the provider itself; and an
        // empty list never empties the library.
        let has_own = series.sources.first().is_some_and(|first| {
            let own = format!("{first}:");
            detail.items.iter().any(|i| {
                i.kind == "episode" && i.foreign_id.as_deref().is_some_and(|id| id.starts_with(&own))
            })
        });
        let lists_own = series
            .sources
            .first()
            .is_some_and(|first| series.episodes.iter().any(|e| e.ids.contains_key(first)));
        if had_episodes && (series.episodes.is_empty() || (has_own && !lists_own)) {
            return Ok((EpisodeRefresh::default(), Vec::new()));
        }
        let status = data::status_of(series);
        let mut remote = data::distinct_episodes(series, series_type == SeriesType::Anime);
        adjust_air_times(series, status, &mut remote);
        let mut outcome = EpisodeRefresh::default();
        let mut listed_now = Vec::new();

        // Seasons: new ones added, known ones updated.
        let mut season_ids: BTreeMap<i32, i64> =
            data::seasons(&detail).iter().map(|s| (s.number.unwrap_or(0), s.id)).collect();
        let mut wanted_seasons: Vec<i32> = series.seasons.iter().map(|s| s.number).collect();
        wanted_seasons.extend(remote.iter().map(|e| e.season));
        wanted_seasons.retain(|n| *n >= 0);
        wanted_seasons.sort_unstable();
        wanted_seasons.dedup();
        let mut season_changes = Vec::new();
        let mut new_seasons = Vec::new();
        for number in &wanted_seasons {
            let season = series.seasons.iter().find(|s| s.number == *number);
            match season_ids.get(number) {
                Some(id) => season_changes.push(ItemChange {
                    id: *id,
                    data: Some(data::season_data(season, series)),
                    ..Default::default()
                }),
                None => new_seasons.push(NewItem {
                    kind: "season".into(),
                    number: Some(*number),
                    name: data::season_name(*number),
                    foreign_id: None,
                    data: data::season_data(season, series),
                    children: Vec::new(),
                }),
            }
        }
        library.update_items(title_id, &season_changes).await?;
        if !new_seasons.is_empty() {
            let numbers: Vec<i32> = new_seasons.iter().filter_map(|s| s.number).collect();
            let ids = library.add_items(title_id, None, new_seasons).await?;
            // New seasons follow each version's choice for them; specials never start monitored.
            // Whether the version itself is monitored does not count: nothing of an unmonitored
            // one is searched for, and once monitored again it must not have lost a season.
            for version in &detail.title.versions {
                let off: Vec<i64> = numbers
                    .iter()
                    .zip(&ids)
                    .filter(|(n, _)| **n == 0 || !monitors_new_seasons(&version.data))
                    .map(|(_, id)| *id)
                    .collect();
                let on: Vec<i64> = numbers
                    .iter()
                    .zip(&ids)
                    .filter(|(n, _)| **n != 0 && monitors_new_seasons(&version.data))
                    .map(|(_, id)| *id)
                    .collect();
                if !off.is_empty() {
                    library.set_items_monitored(version.id, &off, false, false).await?;
                }
                if !on.is_empty() {
                    library.set_items_monitored(version.id, &on, true, false).await?;
                }
            }
            for (number, id) in numbers.iter().zip(ids) {
                season_ids.insert(*number, id);
            }
        }

        // Episodes: matched by their id at the provider, else by their place.
        let detail = self.detail(title_id).await?;
        let existing = data::episodes(&detail);
        let by_foreign: HashMap<String, usize> = existing
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.item.foreign_id.as_ref().map(|f| (f.to_lowercase(), i)))
            .collect();
        let by_place: HashMap<(i32, i32), usize> =
            existing.iter().enumerate().map(|(i, e)| ((e.season, e.number), i)).collect();
        let mut taken: HashSet<usize> = HashSet::new();
        let mut changes: Vec<ItemChange> = Vec::new();
        let mut added: BTreeMap<i32, Vec<&Episode>> = BTreeMap::new();
        for episode in &remote {
            let foreign = data::episode_foreign_id(episode);
            let found = foreign
                .as_ref()
                .and_then(|f| by_foreign.get(&f.to_lowercase()))
                .copied()
                .filter(|i| !taken.contains(i))
                .or_else(|| {
                    by_place.get(&(episode.season, episode.number)).copied().filter(|i| !taken.contains(i))
                });
            let Some(index) = found else {
                added.entry(episode.season).or_default().push(episode);
                continue;
            };
            taken.insert(index);
            let current = &existing[index];
            let mut new_data = data::episode_data(episode, series);
            // What the library adds to an episode stays: its scene numbering.
            if let (Some(object), Some(old)) = (new_data.as_object_mut(), current.item.data.as_object()) {
                for (key, value) in old {
                    if !object.contains_key(key) {
                        object.insert(key.clone(), value.clone());
                    }
                }
            }
            let parent = season_ids.get(&episode.season).copied();
            if series_type == SeriesType::Anime
                && current.absolute().is_none()
                && episode.absolute_number.is_some_and(|n| n > 0)
            {
                listed_now.push(current.item.id);
            }
            changes.push(ItemChange {
                id: current.item.id,
                parent_id: parent.filter(|p| Some(*p) != current.item.parent_id),
                number: (current.number != episode.number).then_some(Some(episode.number)),
                name: Some(
                    episode.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "TBA".into()),
                ),
                foreign_id: (current.item.foreign_id != foreign).then(|| foreign.clone()),
                data: Some(new_data),
            });
        }
        let gone: Vec<i64> =
            existing.iter().enumerate().filter(|(i, _)| !taken.contains(i)).map(|(_, e)| e.item.id).collect();
        // Episodes that are gone go first: their places may be taken by others.
        if !gone.is_empty() {
            self.unlink_files(&detail, &gone).await?;
            library.remove_items(title_id, &gone).await?;
            outcome.removed = gone.len();
        }
        outcome.updated = changes.len();
        library.update_items(title_id, &changes).await?;
        let now = Utc::now();
        for (season, episodes) in added {
            let Some(parent) = season_ids.get(&season).copied() else { continue };
            let new: Vec<NewItem> = episodes.iter().map(|e| data::new_episode(e, series)).collect();
            let ids = library.add_items(title_id, Some(parent), new).await?;
            outcome.added += ids.len();
            if had_episodes {
                listed_now.extend(&ids);
            }
            let detail = self.detail(title_id).await?;
            let season_item = detail.items.iter().find(|i| i.id == parent);
            for version in &detail.title.versions {
                // Upstream's GetMonitoredStatus: as the season is, but a season's episode 0
                // (other than season 1's) never; and old episodes appearing for a series that
                // had none are not monitored, to keep from grabbing a back catalogue.
                let season_on = season_item.is_some_and(|s| s.monitored_in.contains(&version.id));
                let mut on = Vec::new();
                let mut off = Vec::new();
                for (episode, id) in episodes.iter().zip(&ids) {
                    let old = !had_episodes
                        && episode.air_date.is_some_and(|d| {
                            d.and_hms_opt(0, 0, 0).is_some_and(|d| d.and_utc() < now - Duration::days(1))
                        });
                    let monitored = season_on && !(episode.number == 0 && episode.season != 1) && !old;
                    if monitored { on.push(*id) } else { off.push(*id) }
                }
                if !on.is_empty() {
                    library.set_items_monitored(version.id, &on, true, false).await?;
                }
                if !off.is_empty() {
                    library.set_items_monitored(version.id, &off, false, false).await?;
                }
            }
        }
        // Seasons the provider no longer has and that hold nothing any more.
        let detail = self.detail(title_id).await?;
        let empty: Vec<i64> = data::seasons(&detail)
            .iter()
            .filter(|s| !wanted_seasons.contains(&s.number.unwrap_or(0)))
            .filter(|s| !detail.items.iter().any(|i| i.parent_id == Some(s.id)))
            .map(|s| s.id)
            .collect();
        library.remove_items(title_id, &empty).await?;
        Ok((outcome, listed_now))
    }

    /// Searches for those of `episodes` that aired lately, are monitored and have no file:
    /// their releases have gone through the RSS feeds while the library did not know them.
    async fn search_late(&self, title_id: i64, episodes: &[i64]) -> Result<()> {
        if episodes.is_empty() {
            return Ok(());
        }
        let detail = self.detail(title_id).await?;
        let mut has_file = HashMap::new();
        for version in detail.title.versions.iter().filter(|v| v.monitored) {
            has_file.insert(version.id, self.with_files(version.id).await?);
        }
        let now = Utc::now();
        let wanted: Vec<i64> = data::episodes(&detail)
            .iter()
            .filter(|e| episodes.contains(&e.item.id))
            .filter(|e| e.air_date_utc().is_some_and(|d| d <= now && d > now - Duration::days(LATE_DAYS)))
            .filter(|e| {
                has_file
                    .iter()
                    .any(|(version, files)| e.monitored_in(*version) && !files.contains(&e.item.id))
            })
            .map(|e| e.item.id)
            .collect();
        if !wanted.is_empty() {
            self.core
                .commands()
                .push(
                    commands::EPISODE_SEARCH,
                    json!({ "episodeIds": wanted }),
                    Priority::Normal,
                    Trigger::System,
                )
                .await?;
        }
        Ok(())
    }

    /// Takes episodes that are about to go out of the files that hold them; a file left with
    /// none is no longer the library's (upstream's `NoLinkedEpisodes`), though it stays on disk.
    async fn unlink_files(&self, detail: &TitleDetail, gone: &[i64]) -> Result<()> {
        let files = self.core.files().of_title(detail.title.id).await?;
        for file in files.into_iter().filter(|f| f.item_ids.iter().any(|i| gone.contains(i))) {
            let left: Vec<i64> = file.item_ids.iter().copied().filter(|i| !gone.contains(i)).collect();
            if left.is_empty() {
                let version = detail.title.versions.iter().find(|v| v.id == file.version_id);
                let title = mediarr_import::announce::title_info(&self.core, &detail.title, version).await;
                let info = mediarr_import::announce::file_info(&file, &[], None);
                let items = mediarr_import::announce::item_infos(&detail.items, &file.item_ids);
                self.core.files().remove(file.id).await?;
                self.core.events().announce(Body::FileDelete {
                    title,
                    items,
                    file: info,
                    reason: DeleteReason::NoLinkedEpisodes,
                });
            } else {
                let mut new = mediarr_core::files::MediaFiles::as_new(&file);
                new.item_ids = left;
                self.core.files().update(file.id, new).await?;
            }
        }
        Ok(())
    }

    /// Refreshes the series that are due (upstream's `ShouldRefreshSeries`); all of them when
    /// `force` is set.
    pub async fn refresh_due(&self, force: bool, ctx: &CommandContext) -> Result<String> {
        let now = Utc::now();
        let mut refreshed = 0;
        let mut failed = 0;
        let mut kept = 0;
        let mut kept_because = String::new();
        let mut tvdb_tried = false;
        let mut stopped = String::new();
        let titles = self.core.library().all_titles(MEDIA_TYPE).await?;
        for (index, title) in titles.iter().enumerate() {
            if ctx.is_cancelled() {
                stopped = format!(", stopped after {index} of {}", titles.len());
                break;
            }
            if index > 0 && index.is_multiple_of(10) {
                ctx.progress(format!("Refreshing series, {index} of {} looked at", titles.len())).await;
            }
            if !force && !self.should_refresh(title, now).await {
                continue;
            }
            if data::numbered_by(title).as_deref() == Some(data::TVDB) {
                // A key that was refused is tried again with one series, not with every one.
                let reason =
                    if tvdb_tried { self.out_of_reach(data::TVDB) } else { self.left_out(data::TVDB) };
                if let Some(reason) = reason {
                    kept += 1;
                    kept_because = reason;
                    self.look_at_files_anyway(title, ctx.trigger).await;
                    continue;
                }
                tvdb_tried = true;
            }
            match self.refresh(title.id, ctx.trigger).await {
                Ok(_) => refreshed += 1,
                Err(error) => {
                    failed += 1;
                    tracing::warn!(series = %title.name, %error, "a series could not be refreshed");
                }
            }
        }
        let mut message = format!("Refreshed {refreshed} series");
        if failed > 0 {
            message.push_str(&format!(", {failed} failed"));
        }
        if kept > 0 {
            tracing::warn!(count = kept, reason = %kept_because, "series stay as they are: another source may number them differently");
            message.push_str(&format!(", {kept} left as they are ({kept_because})"));
        }
        message.push_str(&stopped);
        Ok(message)
    }

    async fn should_refresh(&self, title: &Title, now: DateTime<Utc>) -> bool {
        let synced = data::moment(&title.data, data::LAST_SYNC).unwrap_or(title.added_at);
        if synced < now - Duration::days(30) {
            return true;
        }
        let Ok(detail) = self.core.library().get_title(title.id).await else { return false };
        let episodes = data::episodes(&detail);
        if episodes.iter().any(|e| e.season > 0 && e.has_aired(now) && e.item.name == "TBA") {
            return true;
        }
        if synced >= now - Duration::hours(6) {
            return false;
        }
        if data::text(&title.data, "status").as_deref() != Some("ended") {
            return true;
        }
        episodes
            .iter()
            .filter_map(|e| e.air_date_utc())
            .max()
            .is_some_and(|last| last > now - Duration::days(30))
    }

    /// Deletes a series from the library.
    pub async fn delete(&self, title_id: i64, options: &DeleteOptions) -> Result<()> {
        self.core.events().allow_change()?;
        let (service, options) = (self.clone(), options.clone());
        // A task of its own: moving a large folder into the recycle bin takes long, and a
        // browser that gives up must not leave the series half deleted.
        let deleted = tokio::spawn(async move {
            let whole = service.delete_now(title_id, &options);
            match service.pipeline() {
                // Nothing is imported into the folder between its removal and the title's.
                Some(pipeline) => pipeline.for_title(title_id, Work::Deleting, whole).await,
                None => whole.await,
            }
        });
        deleted.await.map_err(|e| Error::Internal(e.to_string()))?
    }

    async fn delete_now(&self, title_id: i64, options: &DeleteOptions) -> Result<()> {
        let detail = self.detail(title_id).await?;
        let info =
            mediarr_import::announce::title_info(&self.core, &detail.title, detail.title.versions.first())
                .await;
        let mut size = 0;
        for version in &detail.title.versions {
            size += self.core.files().of_version(version.id).await?.iter().map(|f| f.size).sum::<i64>();
        }
        if options.delete_files {
            let pipeline = self
                .pipeline()
                .ok_or_else(|| Error::Internal("the import pipeline is not running".into()))?;
            pipeline.delete_title_folders(title_id).await?;
        }
        if options.add_import_exclusion
            && let Some(lists) = self.core.service::<mediarr_importlists::ImportLists>()
        {
            lists
                .add_exclusion(MEDIA_TYPE, &detail.title.links, &detail.title.name, detail.title.year)
                .await?;
        }
        self.core.library().delete_title(title_id).await?;
        self.core.events().announce(Body::TitleDelete {
            title: info,
            deleted_files: options.delete_files,
            size,
        });
        tracing::info!(series = %detail.title.name, files = options.delete_files, "deleted a series");
        Ok(())
    }

    /// Changes the library's own data of a series: its type.
    pub async fn set_series_type(&self, title_id: i64, series_type: SeriesType) -> Result<()> {
        let _writing = TITLE_DATA.lock().await;
        let title = self.stored(title_id).await?;
        if title.media_type != MEDIA_TYPE {
            return Err(Error::invalid(format!("title {title_id} is not a series")));
        }
        if SeriesType::of(&title) == series_type {
            return Ok(());
        }
        let mut data = title.data;
        data["seriesType"] = json!(series_type.as_str());
        self.core
            .library()
            .update_title(title_id, TitleChange { data: Some(data), ..Default::default() })
            .await?;
        Ok(())
    }

    /// Refuses a version name that none of the titles has: it was mistyped.
    pub async fn check_version(&self, title_ids: &[i64], name: &str) -> Result<()> {
        let titles = self.core.library().titles(title_ids).await?;
        if titles.iter().flat_map(|t| &t.versions).any(|v| same_name(&v.name, name)) {
            return Ok(());
        }
        Err(Error::invalid(format!("no series of the selection has a version named {name}")))
    }

    /// Changes many series at once. Everything that can be refused is refused before the first
    /// series is changed; one that cannot be changed then does not keep the others from it, and is
    /// named in the answer.
    pub async fn edit_many(&self, change: EditorChange) -> Result<Edited> {
        self.core.events().allow_change()?;
        let root = self.check_change(&change).await?;
        if let Some(name) = &change.version {
            self.check_version(&change.title_ids, name).await?;
        }
        self.change_all(&change, root).await
    }

    /// [`SeriesService::edit_many`], which fails when one of the series could not be changed. The
    /// others are changed all the same.
    ///
    /// Asked for one title at a time, a title without the version keeps its versions as they
    /// are; whoever asks that way checks the name once, with [`SeriesService::check_version`].
    pub async fn edit(&self, change: EditorChange) -> Result<Vec<Title>> {
        self.core.events().allow_change()?;
        let root = self.check_change(&change).await?;
        if let Some(name) = &change.version
            && change.title_ids.len() > 1
        {
            self.check_version(&change.title_ids, name).await?;
        }
        let Edited { titles, mut failed } = self.change_all(&change, root).await?;
        if failed.is_empty() {
            return Ok(titles);
        }
        if failed.len() == 1 && titles.is_empty() {
            return Err(failed.remove(0).1);
        }
        const NAMED: usize = 10;
        let mut reasons: Vec<String> =
            failed.iter().take(NAMED).map(|(name, error)| format!("{name}: {error}")).collect();
        if failed.len() > NAMED {
            reasons.push(format!("and {} more", failed.len() - NAMED));
        }
        Err(Error::Conflict(format!(
            "Changed {} of {} series. Not changed: {}",
            titles.len(),
            titles.len() + failed.len(),
            reasons.join("; ")
        )))
    }

    async fn change_all(&self, change: &EditorChange, root: Option<RootFolder>) -> Result<Edited> {
        let mut progress = Progress::default();
        let saved = self.save_all(change, root.as_ref(), &mut progress).await;
        // Moving the files may take hours, longer than anybody waits for an answer: a command
        // does that once everything else is saved. When an error ended the change half way,
        // those that were changed before it are still to move.
        if let Some(root) = root.filter(|_| !progress.to_move.is_empty()) {
            let body =
                json!({ "destinationRootFolder": root.path, "moveFiles": true, "series": progress.to_move });
            self.core
                .commands()
                .push(commands::BULK_MOVE_SERIES, body, Priority::Normal, Trigger::Manual)
                .await?;
        }
        saved?;
        let titles = self.core.library().titles(&progress.changed).await?;
        Ok(Edited { titles, failed: progress.failed })
    }

    /// Saves a bulk change, a few hundred series at a time: a write for each would take minutes
    /// for a large library.
    async fn save_all(
        &self,
        change: &EditorChange,
        root: Option<&RootFolder>,
        progress: &mut Progress,
    ) -> Result<()> {
        // A new folder recorded without moving the files must not come between an import's
        // choice of the folder and its record of the file, so each series then waits for its turn.
        let turns = self.pipeline().filter(|_| root.is_some() && !change.move_files);
        // One that is named twice is changed, and counted, once.
        let mut seen = HashSet::new();
        let title_ids: Vec<i64> = change.title_ids.iter().copied().filter(|id| seen.insert(*id)).collect();
        for ids in title_ids.chunks(CHANGED_AT_ONCE) {
            // Read shortly before they are changed: tags are added to and taken from what a
            // title has at that moment.
            let titles = self.core.library().titles(ids).await?;
            if let Some(pipeline) = &turns {
                for title in &titles {
                    let in_turn = async {
                        let planned = plan(&self.stored(title.id).await?, change, root);
                        self.save(std::slice::from_ref(&planned)).await?;
                        Ok(planned)
                    };
                    let saved = pipeline.for_title(title.id, Work::Changing, in_turn).await;
                    progress.keep(&title.name, saved)?;
                }
                continue;
            }
            let planned: Vec<Planned> = titles.iter().map(|title| plan(title, change, root)).collect();
            let all_saved = match self.save(&planned).await {
                Ok(()) => true,
                // One that is refused takes the others of its write back with it. Saved one by
                // one, only that one is left out.
                Err(Error::Invalid(_) | Error::Conflict(_) | Error::NotFound(_)) => false,
                Err(error) => return Err(error),
            };
            for (title, planned) in titles.iter().zip(planned) {
                let saved = if all_saved { Ok(()) } else { self.save(std::slice::from_ref(&planned)).await };
                progress.keep(&title.name, saved.map(|()| planned))?;
            }
        }
        Ok(())
    }

    /// Saves what is planned for several series in as few writes as possible.
    async fn save(&self, planned: &[Planned]) -> Result<()> {
        let library = self.core.library();
        let versions: Vec<_> = planned.iter().flat_map(|one| one.versions.iter().cloned()).collect();
        library.update_versions(&versions).await?;
        for one in planned {
            if let Some(series_type) = one.series_type {
                self.set_series_type(one.title_id, series_type).await?;
            }
        }
        let tags: Vec<_> = planned.iter().filter_map(|one| Some((one.title_id, one.tags.clone()?))).collect();
        library.set_tags_of_many(&tags).await
    }

    /// Refuses a change that asks for something that does not exist, a title included, or makes
    /// no sense, and gives the root folder it names.
    async fn check_change(&self, change: &EditorChange) -> Result<Option<RootFolder>> {
        if let Some(new_items) = &change.monitor_new_items
            && !matches!(new_items.as_str(), "all" | "none")
        {
            return Err(Error::invalid(format!("{new_items:?} is not a choice for new seasons (all, none)")));
        }
        if change.version.is_some() && change.all_versions {
            return Err(Error::invalid("name one version or choose all of them, not both"));
        }
        if let Some(tags) = &change.tags {
            match change.apply_tags.as_deref().unwrap_or("replace") {
                "add" | "replace" => {
                    let known = self.core.tags().list().await?;
                    if let Some(id) = tags.iter().find(|id| !known.iter().any(|t| t.id == **id)) {
                        return Err(Error::invalid(format!("tag {id} does not exist")));
                    }
                }
                "remove" => {}
                other => {
                    return Err(Error::invalid(format!(
                        "{other:?} is not a way to apply tags (add, remove, replace)"
                    )));
                }
            }
        }
        if let Some(id) = change.profile_id
            && let Some(releases) = self.core.service::<Releases>()
            && releases.quality_profile(id).await?.media_type != MEDIA_TYPE
        {
            return Err(Error::invalid("that quality profile is not for series"));
        }
        let found = self.core.library().titles(&change.title_ids).await?;
        let known: HashSet<i64> = found.iter().filter(|t| t.media_type == MEDIA_TYPE).map(|t| t.id).collect();
        if let Some(id) = change.title_ids.iter().find(|id| !known.contains(id)) {
            return Err(if found.iter().any(|t| t.id == *id) {
                Error::invalid(format!("title {id} is not a series"))
            } else {
                Error::not_found(format!("title {id}"))
            });
        }
        let Some(id) = change.root_folder_id else { return Ok(None) };
        let folder = self.core.root_folders().get_without_unmapped(id).await?;
        if folder.media_type != MEDIA_TYPE {
            return Err(Error::invalid("that root folder is not for series"));
        }
        Ok(Some(folder))
    }

    /// The season pass: seasons monitored or not in many series at once, or a monitoring
    /// option applied to them.
    pub async fn season_pass(&self, pass: SeasonPass) -> Result<Vec<Title>> {
        self.core.events().allow_change()?;
        let library = self.core.library();
        let mut out = Vec::new();
        for entry in &pass.series {
            let detail = self.detail(entry.title_id).await?;
            let versions: Vec<i64> = detail
                .title
                .versions
                .iter()
                .filter(|v| entry.version_id.is_none_or(|id| id == v.id))
                .map(|v| v.id)
                .collect();
            if versions.is_empty() {
                return Err(Error::invalid(format!(
                    "version {:?} is not of series {}",
                    entry.version_id, entry.title_id
                )));
            }
            for version_id in &versions {
                if let Some(monitored) = entry.monitored {
                    library
                        .update_version(
                            *version_id,
                            VersionChange { monitored: Some(monitored), ..Default::default() },
                        )
                        .await?;
                }
                for season in &entry.seasons {
                    let Some(item) =
                        data::seasons(&detail).into_iter().find(|s| s.number == Some(season.season_number))
                    else {
                        return Err(Error::invalid(format!(
                            "{} has no season {}",
                            detail.title.name, season.season_number
                        )));
                    };
                    library.set_items_monitored(*version_id, &[item.id], season.monitored, true).await?;
                }
                if let Some(monitor) = pass.monitor {
                    self.apply_monitoring(entry.title_id, *version_id, monitor).await?;
                }
            }
            out.push(library.get_title(entry.title_id).await?.title);
        }
        Ok(out)
    }

    /// Monitors or stops monitoring episodes in a version (upstream's `PUT episode/monitor`).
    pub async fn set_episodes_monitored(
        &self,
        title_id: i64,
        version_id: Option<i64>,
        episode_ids: &[i64],
        monitored: bool,
    ) -> Result<()> {
        let detail = self.detail(title_id).await?;
        for version in detail.title.versions.iter().filter(|v| version_id.is_none_or(|id| id == v.id)) {
            self.core.library().set_items_monitored(version.id, episode_ids, monitored, true).await?;
        }
        Ok(())
    }

    /// The folders of a root folder no series uses, each with the series its name fits.
    pub async fn import_candidates(&self, root_folder_id: i64) -> Result<Vec<ImportCandidate>> {
        let folders = self.import_folders(root_folder_id).await?;
        self.look_up_folders(folders).await
    }

    /// The folders of a root folder no series uses, not yet looked up.
    pub async fn import_folders(&self, root_folder_id: i64) -> Result<Vec<UnmappedFolder>> {
        let root = self.core.root_folders().get_without_unmapped(root_folder_id).await?;
        if root.media_type != MEDIA_TYPE {
            return Err(Error::invalid("that root folder is not for series"));
        }
        let listed = self.core.root_folders().list_with(Some(MEDIA_TYPE), true).await?;
        Ok(listed
            .into_iter()
            .find(|r| r.id == root_folder_id)
            .map(|r| r.unmapped_folders)
            .unwrap_or_default())
    }

    /// Asks the providers which series the names of folders fit, several folders at a time:
    /// one after another, a large collection would keep the person waiting for many minutes.
    /// A folder no provider could be asked about has no matches. When none of the others has
    /// any either, as when only one is looked up, it fails with the reason.
    pub async fn look_up_folders(&self, folders: Vec<UnmappedFolder>) -> Result<Vec<ImportCandidate>> {
        let gateway = self.gateway()?;
        let mut links: HashMap<(String, String), i64> = HashMap::new();
        for scheme in ["tvdb", "tmdb", "tvmaze"] {
            for (id, title) in self.core.library().links_of(MEDIA_TYPE, scheme).await? {
                links.insert((scheme.to_string(), id), title);
            }
        }
        let mut waiting = folders.into_iter().enumerate();
        let mut running = JoinSet::new();
        let mut found = Vec::new();
        loop {
            while running.len() < LOOKUPS_AT_ONCE
                && let Some((place, folder)) = waiting.next()
            {
                let gateway = gateway.clone();
                running.spawn(async move {
                    let matches = series_named(&gateway, &folder.name).await;
                    (place, folder, matches)
                });
            }
            match running.join_next().await {
                Some(done) => found.push(done.map_err(|e| Error::Internal(e.to_string()))?),
                None => break,
            }
        }
        if !found.iter().any(|(.., matches)| matches!(matches, Ok(some) if !some.is_empty()))
            && let Some(failed) = found.iter().position(|(.., matches)| matches.is_err())
            && let (.., Err(error)) = found.swap_remove(failed)
        {
            return Err(error);
        }
        found.sort_by_key(|(place, ..)| *place);
        Ok(found
            .into_iter()
            .map(|(_, folder, matches)| {
                let matches = matches.unwrap_or_default();
                let existing_title_id = matches.first().and_then(|hit| {
                    hit.ids.iter().find_map(|(scheme, id)| links.get(&(scheme.clone(), id.clone())).copied())
                });
                ImportCandidate { name: folder.name, path: folder.path, matches, existing_title_id }
            })
            .collect())
    }

    /// Takes in folders already on disk as series of the library. One that fails does not stop
    /// the others; the error then says how many were added and why the rest were not.
    pub async fn import_existing(&self, folders: Vec<ImportExisting>) -> Result<Vec<TitleDetail>> {
        self.core.events().allow_change()?;
        let total = folders.len();
        let mut added = Vec::new();
        let mut failed = Vec::new();
        for (folder, result) in self.import_each(folders).await {
            match result {
                Ok(detail) => added.push(detail),
                Err(error) => failed.push((folder, error)),
            }
        }
        match failed.pop() {
            None => Ok(added),
            Some((_, error)) if total == 1 => Err(error),
            Some(last) => {
                failed.push(last);
                const NAMED: usize = 10;
                let mut reasons: Vec<String> =
                    failed.iter().take(NAMED).map(|(folder, error)| format!("{folder}: {error}")).collect();
                if failed.len() > NAMED {
                    reasons.push(format!("and {} more", failed.len() - NAMED));
                }
                Err(Error::Conflict(format!(
                    "Added {} of {total} folders. Not added: {}",
                    added.len(),
                    reasons.join("; ")
                )))
            }
        }
    }

    /// Takes in folders one after another, with what became of each, by its name.
    pub async fn import_each(&self, folders: Vec<ImportExisting>) -> Vec<(String, Result<TitleDetail>)> {
        let mut out = Vec::with_capacity(folders.len());
        for folder in folders {
            let name = folder.folder.clone();
            out.push((name, self.import_folder(folder).await));
        }
        out
    }

    async fn import_folder(&self, folder: ImportExisting) -> Result<TitleDetail> {
        let request = AddFromSource {
            media_type: MEDIA_TYPE.into(),
            source: folder.source.clone(),
            id: folder.id.clone(),
            root_folder_id: folder.root_folder_id,
            profile_id: folder.profile_id,
            monitored: folder.monitored,
            version_data: json!({
                "seasonFolder": folder.season_folder,
                "monitorNewItems": folder.monitor_new_items.clone().unwrap_or_else(|| "all".into()),
            }),
            version_name: None,
            folder: Some(folder.folder.clone()),
            tags: folder.tags.clone(),
            search: folder.search,
            options: json!({
                "monitor": folder.monitor,
                "seriesType": folder.series_type,
                "searchForCutoffUnmetEpisodes": folder.search_for_cutoff_unmet_episodes,
                "addMethod": "import",
            }),
        };
        self.add_series(request).await
    }
}

/// Upstream's `AdjustMultiEpisodeAirTime` and `AdjustDirectToDvdAirDate`: episodes that air
/// on one day follow each other by the runtime, and a finished series none of whose
/// episodes has a date gets the day it first aired. The last episode of a series that
/// ended lately is its finale when the provider did not say.
fn adjust_air_times(series: &Series, status: &str, episodes: &mut [Episode]) {
    let runtime = i64::from(series.runtime.unwrap_or(0));
    let mut groups: BTreeMap<(i32, chrono::NaiveDate), Vec<usize>> = BTreeMap::new();
    for (i, episode) in episodes.iter().enumerate() {
        if let Some(day) = episode.air_date {
            groups.entry((episode.season, day)).or_default().push(i);
        }
    }
    for ((season, _), members) in groups {
        if members.len() < 2 || (season != 0 && members.len() > 3) {
            continue;
        }
        let mut ordered = members.clone();
        ordered.sort_by_key(|i| episodes[*i].number);
        for (n, index) in ordered.into_iter().enumerate() {
            let episode = &mut episodes[index];
            // With no known time there is nothing to count the running time from.
            if let Some(start) = episode
                .air_date_utc
                .or_else(|| episode.air_date.and_then(|day| data::broadcast_moment(series, day)))
            {
                episode.air_date_utc = Some(start + Duration::minutes(runtime * n as i64));
            }
        }
    }
    if status == "ended" && episodes.iter().all(|e| e.air_date.is_none()) && series.first_aired.is_some() {
        for episode in episodes.iter_mut() {
            episode.air_date = series.first_aired;
        }
    }
    let last_season = series.seasons.iter().map(|s| s.number).max().unwrap_or(0);
    if status == "ended"
        && last_season > 0
        && !episodes.iter().any(|e| e.season == last_season && e.finale.is_some())
    {
        let count = episodes.iter().filter(|e| e.season == last_season).count();
        let now = Utc::now();
        if let Some(last) = episodes.iter_mut().filter(|e| e.season == last_season).max_by_key(|e| e.number)
            && last.number > 1
            && usize::try_from(last.number).is_ok_and(|n| n == count)
            && last
                .air_date_utc
                .or_else(|| last.air_date.and_then(|d| d.and_hms_opt(0, 0, 0)).map(|d| d.and_utc()))
                .is_some_and(|d| d > now - Duration::days(14))
        {
            last.finale = Some("series".into());
        }
    }
}

#[async_trait::async_trait]
impl TitleAdder for SeriesService {
    async fn add(&self, request: AddFromSource) -> Result<TitleDetail> {
        self.add_series(request).await
    }
}
