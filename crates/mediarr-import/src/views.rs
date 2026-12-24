//! What the library still wants (missing, cutoff unmet) and what comes out when, for every
//! media type, read from its descriptor: titles without items are wanted as a whole, titles
//! with items by the items releases are searched for.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use mediarr_core::commands::CommandContext;
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Item, Title, Version};
use mediarr_core::paging::{Page, Paging};
use mediarr_core::{Error, Result};
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::FileFormats;
use mediarr_releases::decision::{DecisionSettings, MinimumAvailability, MovieAvailability, Upgradable};
use mediarr_releases::profiles::QualityProfile;
use mediarr_releases::quality::{ProperDownloadType, QualityModel, StoredQuality};
use mediarr_releases::search::{ReleaseSearch, SearchRequest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::pipeline::Pipeline;
use crate::rows::{self, Dates, Holding, Node};

/// Something the library wants: a whole title's version, or an item of it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = WantedEntry)]
pub struct WantedEntry {
    pub title: Title,
    pub version_id: i64,
    pub version_name: String,
    #[schema(required = true)]
    pub item: Option<Item>,
    /// The files there are (for cutoff unmet).
    pub files: Vec<MediaFile>,
    /// It is far enough along its release to be looked for.
    pub available: bool,
    /// The date it came out or comes out, `yyyy-MM-dd`.
    #[schema(required = true)]
    pub release_date: Option<String>,
}

/// Which wanted entries to list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct WantedQuery {
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
    pub media_type: String,
    /// Only monitored ones (the default), or only unmonitored ones.
    pub monitored: bool,
    /// `title` or `releaseDate`.
    pub sort_key: String,
    pub ascending: bool,
}

impl Default for WantedQuery {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 20,
            media_type: String::new(),
            monitored: true,
            sort_key: "releaseDate".into(),
            ascending: false,
        }
    }
}

/// Something coming out, for the calendar.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CalendarEntry)]
pub struct CalendarEntry {
    pub media_type: String,
    pub title_id: i64,
    pub title_name: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    /// The kind of date: `inCinemas`, `airDate`...
    pub date_key: String,
    pub date_label: String,
    /// `yyyy-MM-dd`, or a whole time when the source gives one.
    pub date: String,
    #[schema(required = true)]
    pub item: Option<Item>,
    pub monitored: bool,
    pub has_file: bool,
    #[schema(required = true)]
    pub overview: Option<String>,
    /// The poster of the title, when one is known.
    #[schema(required = true)]
    pub poster: Option<String>,
    pub tags: Vec<i64>,
}

/// Which calendar entries to list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct CalendarQuery {
    /// First day, `yyyy-MM-dd`; today when left out.
    #[param(value_type = String, required = false)]
    pub start: Option<String>,
    /// Last day, `yyyy-MM-dd`; a week after the first when left out.
    #[param(value_type = String, required = false)]
    pub end: Option<String>,
    /// Only this media type.
    #[param(value_type = String, required = false)]
    pub media_type: Option<String>,
    /// Also what is not monitored.
    pub unmonitored: bool,
    /// Only titles with one of these tags (comma-separated ids).
    #[param(value_type = String, required = false)]
    pub tags: Option<String>,
    /// For the iCalendar feed without `start`: how many days back it reaches; 7 when left out.
    #[param(value_type = u64, required = false)]
    pub past_days: Option<u64>,
    /// For the iCalendar feed without `end`: how many days ahead it reaches; 28 when left out.
    #[param(value_type = u64, required = false)]
    pub future_days: Option<u64>,
}

fn date_of(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let raw = value?.as_str()?.trim();
    if let Ok(full) = DateTime::parse_from_rfc3339(raw) {
        return Some(full.with_timezone(&Utc));
    }
    NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(|d| d.and_utc())
}

fn day(value: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d")
        .map_err(|_| Error::invalid(format!("{value:?} is not a date (yyyy-MM-dd)")))
}

/// The dates of a film in the version's eyes, for the same question the release search asks.
fn movie_availability(title: &Title, version: &Version) -> MovieAvailability {
    let date = |key: &str| date_of(title.data.get(key));
    MovieAvailability {
        minimum: match version.data.get("minimumAvailability").and_then(Value::as_str) {
            Some("announced") => MinimumAvailability::Announced,
            Some("inCinemas") => MinimumAvailability::InCinemas,
            _ => MinimumAvailability::Released,
        },
        in_cinemas: date("inCinemas"),
        physical_release: date("physicalRelease"),
        digital_release: date("digitalRelease"),
    }
}

/// Whether every version that asks for something has it. What no version asks for is there when
/// any file of it is.
fn has_all(asking: &[i64], files: Option<&Vec<Holding>>, holds: impl Fn(&Holding) -> bool) -> bool {
    let held_by = |version: Option<i64>| {
        files.is_some_and(|f| f.iter().any(|f| version.is_none_or(|v| f.version_id == v) && holds(f)))
    };
    if asking.is_empty() { held_by(None) } else { asking.iter().all(|version| held_by(Some(*version))) }
}

/// Adds a line of an iCalendar file. One longer than 75 bytes is continued on lines that start
/// with a space, cut between characters.
fn push_line(out: &mut String, line: &str) {
    let mut used = 0;
    for letter in line.chars() {
        if used + letter.len_utf8() > 75 {
            out.push_str("\r\n ");
            used = 1;
        }
        out.push(letter);
        used += letter.len_utf8();
    }
    out.push_str("\r\n");
}

/// A text as an iCalendar file takes it.
fn escape_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace(['\n', '\r'], "\\n")
}

/// The item kind releases are searched for, for a kind of release.
fn searched_item(kind: ReleaseKind) -> Option<&'static str> {
    match kind {
        ReleaseKind::Movie => None,
        ReleaseKind::Episode => Some("episode"),
        ReleaseKind::Music => Some("album"),
    }
}

/// The moment an episode with these data is broadcast, where the data say it. Midnight UTC of
/// the air day says no more than the day.
fn broadcast(data: &Value) -> Option<DateTime<Utc>> {
    let moment = date_of(data.get("airDateUtc"))?;
    let day_alone = date_of(data.get("airDate"))
        .is_some_and(|day| day.date_naive() == moment.date_naive() && moment.time() == NaiveTime::MIN);
    (!day_alone).then_some(moment)
}

/// How long an episode with these data runs.
fn runtime(data: &Value) -> Option<Duration> {
    data.get("runtime").and_then(Value::as_i64).filter(|m| (1..=24 * 60).contains(m)).map(Duration::minutes)
}

/// The day an item comes out on, as its network or label counts it, and from when it is out. An
/// episode is out once its broadcast has ended or, where its time is not known, once its day is
/// over.
fn item_dates(data: &Value) -> Dates {
    let moment = broadcast(data);
    if let Some(day) = date_of(data.get("airDate")) {
        let day_over = day + Duration::days(1) - Duration::seconds(1);
        let out = moment.map_or(day_over, |start| start + runtime(data).unwrap_or_default());
        return Some((day.date_naive(), out));
    }
    if let Some(start) = moment {
        return Some((start.date_naive(), start + runtime(data).unwrap_or_default()));
    }
    date_of(data.get("releaseDate")).map(|released| (released.date_naive(), released))
}

fn title_release(title: &Title) -> Option<DateTime<Utc>> {
    ["digitalRelease", "physicalRelease", "inCinemas", "releaseDate", "firstAired"]
        .iter()
        .find_map(|k| date_of(title.data.get(*k)))
}

/// The items below each item of a title, by where they are in the list of its items.
fn children_of(items: &[Node]) -> HashMap<i64, Vec<usize>> {
    let mut children: HashMap<i64, Vec<usize>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        if let Some(parent) = item.parent_id {
            children.entry(parent).or_default().push(index);
        }
    }
    children
}

/// The items below `item` that files hold for a version: every descendant, except that
/// below a kind of which one child is the wanted one (an album's releases) only the wanted
/// child is followed. `all` gives every descendant whatever is wanted.
fn leaves_below(
    items: &[Node],
    children: &HashMap<i64, Vec<usize>>,
    exclusive: &[String],
    item: &Node,
    version_id: i64,
    all: bool,
) -> Vec<i64> {
    let Some(below) = children.get(&item.id) else { return vec![item.id] };
    let below = below.iter().filter_map(|index| items.get(*index));
    let followed: Vec<&Node> = match below.clone().next() {
        Some(first) if !all && exclusive.contains(&first.kind) => {
            below.filter(|child| child.monitored_in.contains(&version_id)).take(1).collect()
        }
        _ => below.collect(),
    };
    followed
        .into_iter()
        .flat_map(|child| leaves_below(items, children, exclusive, child, version_id, all))
        .collect()
}

/// One wanted thing, with only what sorting it and searching for it take.
#[derive(Debug)]
struct Want {
    /// Where its title is in the list of titles.
    title: usize,
    version_id: i64,
    item: Option<i64>,
    parent: Option<i64>,
    /// The files there are of it.
    files: Vec<i64>,
    date: Option<NaiveDate>,
    available: bool,
}

/// What is wanted of one title that has items: those of `item_kind`.
struct WantedItems<'a> {
    item_kind: &'a str,
    exclusive: &'a [String],
    unmet: &'a HashSet<i64>,
    cutoff: bool,
    monitored: bool,
    now: DateTime<Utc>,
}

impl WantedItems<'_> {
    fn of(&self, index: usize, title: &Title, items: &[Node], files: &[Holding], out: &mut Vec<Want>) {
        let children = children_of(items);
        for version in &title.versions {
            // Which files of the version hold which item.
            let mut held: HashMap<i64, Vec<usize>> = HashMap::new();
            for (at, file) in files.iter().enumerate().filter(|(_, f)| f.version_id == version.id) {
                for item in &file.item_ids {
                    held.entry(*item).or_default().push(at);
                }
            }
            for item in items.iter().filter(|i| i.kind == self.item_kind) {
                let monitored = version.monitored && item.monitored_in.contains(&version.id);
                if monitored != self.monitored {
                    continue;
                }
                // An item files hold itself (an episode), or through the items below it (an
                // album's tracks).
                let leaves = |all| leaves_below(items, &children, self.exclusive, item, version.id, all);
                let any_below = leaves(true);
                let wanted_below = leaves(false);
                let mut holding: Vec<usize> = std::iter::once(&item.id)
                    .chain(&any_below)
                    .filter_map(|id| held.get(id))
                    .flatten()
                    .copied()
                    .collect();
                holding.sort_unstable();
                holding.dedup();
                let holding: Vec<i64> =
                    holding.into_iter().filter_map(|at| files.get(at)).map(|file| file.id).collect();
                let incomplete = wanted_below.iter().any(|leaf| !held.contains_key(leaf));
                let wanted = if self.cutoff {
                    holding.iter().any(|id| self.unmet.contains(id))
                } else {
                    holding.is_empty() || (wanted_below != [item.id] && incomplete)
                };
                let available = item.dates.is_some_and(|(_, from)| from <= self.now);
                if !wanted || (!self.cutoff && !available) {
                    continue;
                }
                out.push(Want {
                    title: index,
                    version_id: version.id,
                    item: Some(item.id),
                    parent: item.parent_id,
                    files: holding,
                    date: item.dates.map(|(day, _)| day),
                    available,
                });
            }
        }
    }
}

/// The files that fall short of the cutoff of their version's profile, by their quality or by
/// the score of their custom formats; with `monitored`, only those of monitored versions. Takes a
/// moment for a large library.
fn files_short_of_cutoff(
    kind: ReleaseKind,
    titles: &[Title],
    files: &HashMap<i64, Vec<MediaFile>>,
    profiles: &[QualityProfile],
    formats: &FileFormats,
    propers: ProperDownloadType,
    monitored: bool,
) -> HashSet<i64> {
    let default = profiles.iter().min_by_key(|profile| profile.id);
    let mut out = HashSet::new();
    for title in titles {
        for file in files.get(&title.id).into_iter().flatten() {
            // What is asked for is monitored in a version that is.
            let version = title.versions.iter().find(|version| version.id == file.version_id);
            let Some(version) = version.filter(|version| version.monitored || !monitored) else { continue };
            let own = version.profile_id.and_then(|id| profiles.iter().find(|profile| profile.id == id));
            let Some(profile) = own.or(default).filter(|profile| profile.upgrade_allowed) else { continue };
            let quality = serde_json::from_value::<StoredQuality>(file.quality.clone())
                .map(|quality| quality.resolve(kind))
                .unwrap_or_else(|_| QualityModel::unknown(kind));
            let upgradable = Upgradable::new(kind, profile, propers);
            // Which formats a file matches takes longest to tell, so it is asked last.
            if upgradable.quality_cutoff_not_met(&quality, None)
                || upgradable.custom_format_cutoff_not_met(profile.format_score(&formats.ids(file, title)))
            {
                out.insert(file.id);
            }
        }
    }
    out
}

impl Pipeline {
    /// Everything of a media type that is wanted, or of the titles in `only`, and the titles
    /// it is part of. It comes in the order of the titles and their items.
    async fn wants(
        &self,
        media_type: &str,
        cutoff: bool,
        monitored: bool,
        only: Option<&[i64]>,
    ) -> Result<(Vec<Title>, Vec<Want>)> {
        let kind = self.handler(media_type)?.kind();
        let decision = self.core().settings().get::<DecisionSettings>();
        let now = Utc::now();
        let library = self.core().library();
        let mut titles = match only {
            Some(ids) => library.titles(ids).await?,
            None => library.all_titles(media_type).await?,
        };
        titles.retain(|title| title.media_type == media_type);
        let titles = Arc::new(titles);
        let ids: Vec<i64> = titles.iter().map(|t| t.id).collect();
        let db = self.core().db();
        // Only the cutoff asks what a file is like; otherwise what it holds will do.
        let mut unmet = HashSet::new();
        let files: HashMap<i64, Vec<Holding>> = if cutoff {
            let files = Arc::new(self.core().files().of_titles(&ids).await?);
            let profiles = self.releases().quality_profiles(media_type).await?;
            let formats = FileFormats::load(self.core(), media_type).await?;
            let (titles, shared) = (titles.clone(), files.clone());
            let propers = decision.download_propers_and_repacks;
            unmet = tokio::task::spawn_blocking(move || {
                files_short_of_cutoff(kind, &titles, &shared, &profiles, &formats, propers, monitored)
            })
            .await
            .map_err(|error| Error::Internal(error.to_string()))?;
            let holding =
                |f: &MediaFile| Holding { id: f.id, version_id: f.version_id, item_ids: f.item_ids.clone() };
            files.iter().map(|(title, files)| (*title, files.iter().map(holding).collect())).collect()
        } else {
            rows::holdings(db, &ids).await?
        };
        let mut out = Vec::new();
        match searched_item(kind) {
            None => {
                for (index, title) in titles.iter().enumerate() {
                    let title_files = files.get(&title.id).map(Vec::as_slice).unwrap_or_default();
                    for version in title.versions.iter().filter(|v| v.monitored == monitored) {
                        let of_version: Vec<i64> =
                            title_files.iter().filter(|f| f.version_id == version.id).map(|f| f.id).collect();
                        let wanted = if cutoff {
                            of_version.iter().any(|id| unmet.contains(id))
                        } else {
                            of_version.is_empty()
                        };
                        if !wanted {
                            continue;
                        }
                        let available = match kind {
                            ReleaseKind::Movie => movie_availability(title, version)
                                .is_available(now, decision.availability_delay),
                            _ => true,
                        };
                        out.push(Want {
                            title: index,
                            version_id: version.id,
                            item: None,
                            parent: None,
                            files: of_version,
                            date: title_release(title).map(|d| d.date_naive()),
                            available,
                        });
                    }
                }
            }
            Some(item_kind) => {
                let exclusive: Vec<String> = library
                    .registry()
                    .get(media_type)
                    .map(|d| d.item_kinds.iter().filter(|k| k.exclusive).map(|k| k.id.clone()).collect())
                    .unwrap_or_default();
                // The items of a title that can have nothing wanted are not read.
                let may_want = |title: &Title| {
                    if cutoff {
                        files.get(&title.id).is_some_and(|f| f.iter().any(|f| unmet.contains(&f.id)))
                    } else {
                        !monitored || title.versions.iter().any(|v| v.monitored)
                    }
                };
                let asked: Vec<(usize, &Title)> =
                    titles.iter().enumerate().filter(|(_, title)| may_want(title)).collect();
                let items_of =
                    WantedItems { item_kind, exclusive: &exclusive, unmet: &unmet, cutoff, monitored, now };
                // Episodes have nothing below them, so the seasons need not be read.
                let only_kind = (kind == ReleaseKind::Episode).then_some(item_kind);
                for chunk in asked.chunks(rows::AT_A_TIME) {
                    let chunk_titles: Vec<&Title> = chunk.iter().map(|(_, title)| *title).collect();
                    let items = rows::nodes(db, &chunk_titles, only_kind, item_dates).await?;
                    for (index, title) in chunk {
                        let Some(items) = items.get(&title.id) else { continue };
                        let title_files = files.get(&title.id).map(Vec::as_slice).unwrap_or_default();
                        items_of.of(*index, title, items, title_files, &mut out);
                    }
                }
            }
        }
        let titles = Arc::unwrap_or_clone(titles);
        Ok((titles, out))
    }

    /// The entries for some of what is wanted, with the titles, items and files they name.
    async fn entries(&self, titles: &[Title], wants: &[Want]) -> Result<Vec<WantedEntry>> {
        let mut title_ids: Vec<i64> =
            wants.iter().filter_map(|w| titles.get(w.title)).map(|t| t.id).collect();
        title_ids.sort_unstable();
        title_ids.dedup();
        let files = self.core().files().of_titles(&title_ids).await?;
        let item_ids: Vec<i64> = wants.iter().filter_map(|w| w.item).collect();
        let items = rows::items(self.core().db(), &item_ids).await?;
        let mut out = Vec::new();
        for want in wants {
            let Some(title) = titles.get(want.title) else { continue };
            let Some(version) = title.versions.iter().find(|v| v.id == want.version_id) else { continue };
            // An item that two versions want is in the list twice.
            let item = match want.item {
                Some(id) => match items.get(&id) {
                    Some(item) => Some(item.clone()),
                    // It left the library while the list was made.
                    None => continue,
                },
                None => None,
            };
            let files = files
                .get(&title.id)
                .into_iter()
                .flatten()
                .filter(|file| want.files.contains(&file.id))
                .cloned()
                .collect();
            out.push(WantedEntry {
                title: title.clone(),
                version_id: version.id,
                version_name: version.name.clone(),
                item,
                files,
                available: want.available,
                release_date: want.date.map(|d| d.format("%Y-%m-%d").to_string()),
            });
        }
        Ok(out)
    }

    async fn wanted(&self, query: &WantedQuery, cutoff: bool) -> Result<Page<WantedEntry>> {
        let paging = Paging::new(query.page, query.page_size)?;
        let (titles, mut wants) = self.wants(&query.media_type, cutoff, query.monitored, None).await?;
        match query.sort_key.as_str() {
            "title" => wants.sort_by_key(|w| titles.get(w.title).map(|t| t.sort_name.as_str())),
            _ => wants.sort_by_key(|w| w.date),
        }
        if !query.ascending {
            wants.reverse();
        }
        let total = wants.len() as u64;
        let from = usize::try_from(paging.offset()).unwrap_or(usize::MAX).min(wants.len());
        let size = usize::try_from(paging.page_size()).unwrap_or(usize::MAX);
        let to = from.saturating_add(size).min(wants.len());
        let records = self.entries(&titles, wants.get(from..to).unwrap_or_default()).await?;
        Ok(paging.page_of(total, records))
    }

    /// Monitored titles or items without files.
    pub async fn missing(&self, query: &WantedQuery) -> Result<Page<WantedEntry>> {
        self.wanted(query, false).await
    }

    /// Titles or items whose files fall short of their profile's cutoff.
    pub async fn cutoff_unmet(&self, query: &WantedQuery) -> Result<Page<WantedEntry>> {
        self.wanted(query, true).await
    }

    /// Searches for every available wanted entry (upstream's `MissingMoviesSearch` and
    /// `CutoffUnmetMoviesSearch`). Says how many releases were grabbed.
    pub async fn search_wanted(&self, media_type: &str, cutoff: bool, user_invoked: bool) -> Result<String> {
        self.search_wanted_of(media_type, cutoff, user_invoked, None).await
    }

    /// Looks for what is wanted of some titles only, or of all when `titles` is `None`. Items
    /// that share a parent in one version, such as the episodes of a season, are searched for
    /// together, so a season pack can be found for them.
    pub async fn search_wanted_of(
        &self,
        media_type: &str,
        cutoff: bool,
        user_invoked: bool,
        titles: Option<&[i64]>,
    ) -> Result<String> {
        self.search_wants(media_type, cutoff, user_invoked, titles, None).await
    }

    /// As [`Pipeline::search_wanted_of`] for a command, which says how far it is and stops
    /// between two searches once it is cancelled or the program ends.
    pub async fn search_wanted_in(
        &self,
        command: &CommandContext,
        media_type: &str,
        cutoff: bool,
        user_invoked: bool,
        titles: Option<&[i64]>,
    ) -> Result<String> {
        self.search_wants(media_type, cutoff, user_invoked, titles, Some(command)).await
    }

    async fn search_wants(
        &self,
        media_type: &str,
        cutoff: bool,
        user_invoked: bool,
        titles: Option<&[i64]>,
        command: Option<&CommandContext>,
    ) -> Result<String> {
        let search = self
            .core()
            .service::<ReleaseSearch>()
            .ok_or_else(|| Error::Internal("the release search is not running".into()))?;
        let (found, mut wants) = self.wants(media_type, cutoff, true, titles).await?;
        // The newest first.
        wants.sort_by_key(|w| w.date);
        wants.reverse();
        let source = if user_invoked {
            mediarr_releases::decision::DecisionSource::UserInvokedSearch
        } else {
            mediarr_releases::decision::DecisionSource::Search
        };
        let mut requests: Vec<(String, SearchRequest)> = Vec::new();
        let mut grouped: std::collections::HashMap<(i64, i64, i64), usize> = std::collections::HashMap::new();
        for want in wants.iter().filter(|w| w.available) {
            let Some(title) = found.get(want.title) else { continue };
            if let Some(parent) = want.parent
                && let Some(index) = grouped.get(&(title.id, want.version_id, parent))
            {
                requests[*index].1.item_ids.extend(want.item);
                continue;
            }
            if let Some(parent) = want.parent {
                grouped.insert((title.id, want.version_id, parent), requests.len());
            }
            requests.push((
                title.name.clone(),
                SearchRequest {
                    title_id: title.id,
                    version_id: Some(want.version_id),
                    item_ids: want.item.into_iter().collect(),
                    protocol: None,
                },
            ));
        }
        let mut searched = 0;
        let mut grabbed = 0;
        // Those that could not be searched for, and why the first of them could not. When no
        // indexer answers it is all of them, for one reason.
        let mut failed = 0;
        let mut why = None;
        for (name, request) in &requests {
            if let Some(command) = command {
                if command.is_cancelled() {
                    break;
                }
                if searched % 10 == 0 {
                    command.progress(format!("{searched} of {} searched for", requests.len())).await;
                }
            }
            let stop = || command.is_some_and(CommandContext::is_cancelled);
            match search.automatic_until(request, source, &stop).await {
                Ok(Some(result)) => grabbed += result.grabbed.len(),
                Ok(None) => break,
                Err(error) => {
                    tracing::debug!(title = %name, %error, "a wanted title could not be searched for");
                    failed += 1;
                    why.get_or_insert_with(|| format!("{name}: {error}"));
                }
            }
            searched += 1;
        }
        let done = format!("Searched for {}, grabbed {grabbed}", searched - failed);
        let Some(why) = why else { return Ok(done) };
        let message = format!("{done}. Not searched for: {failed}, first {why}");
        tracing::warn!("{message}");
        if failed == searched { Err(Error::conflict(message)) } else { Ok(message) }
    }

    /// What comes out between two days.
    pub async fn calendar(&self, query: &CalendarQuery) -> Result<Vec<CalendarEntry>> {
        let start = match &query.start {
            Some(s) => day(s)?,
            None => Utc::now().date_naive(),
        };
        let end = match &query.end {
            Some(e) => day(e)?,
            None => start + Duration::days(7),
        };
        if end < start {
            return Err(Error::invalid("the last day comes before the first"));
        }
        if (end - start).num_days() > 366 {
            return Err(Error::invalid("a calendar covers at most a year"));
        }
        let tags: Vec<i64> = query
            .tags
            .as_deref()
            .map(|t| t.split(',').filter_map(|v| v.trim().parse().ok()).collect())
            .unwrap_or_default();
        let in_range = |d: DateTime<Utc>| {
            let day = d.date_naive();
            day >= start && day <= end
        };
        // Dates are picked by their day in the database, a day wider on each side: one that
        // is given with its time and zone can fall on another day.
        let from = (start - Duration::days(1)).format("%Y-%m-%d").to_string();
        let to = (end + Duration::days(2)).format("%Y-%m-%d").to_string();
        let db = self.core().db();
        let library = self.core().library();
        let mut out = Vec::new();
        for descriptor in library.registry().descriptors() {
            if query.media_type.as_ref().is_some_and(|m| *m != descriptor.id)
                || descriptor.calendar.is_empty()
            {
                continue;
            }
            let title_keys: Vec<&str> = descriptor
                .calendar
                .iter()
                .filter(|c| c.item_kind.is_none())
                .map(|c| c.key.as_str())
                .collect();
            let mut ids = rows::titles_dated(db, &descriptor.id, &title_keys, &from, &to).await?;
            // The items with each kind of date, per title.
            let mut dated = Vec::new();
            let mut item_ids = Vec::new();
            for date in &descriptor.calendar {
                let Some(kind) = &date.item_kind else { continue };
                let mut of_title: HashMap<i64, Vec<i64>> = HashMap::new();
                for (item, title) in
                    rows::items_dated(db, &descriptor.id, kind, &date.key, &from, &to).await?
                {
                    of_title.entry(title).or_default().push(item);
                    item_ids.push(item);
                    ids.push(title);
                }
                dated.push((date, of_title));
            }
            ids.sort_unstable();
            ids.dedup();
            let mut titles = library.titles(&ids).await?;
            titles.retain(|title| tags.is_empty() || title.tags.iter().any(|t| tags.contains(t)));
            if titles.is_empty() {
                continue;
            }
            let title_ids: Vec<i64> = titles.iter().map(|t| t.id).collect();
            let files = rows::holdings(db, &title_ids).await?;
            let items = rows::items(db, &item_ids).await?;
            let below = rows::below(db, &item_ids).await?;
            for title in &titles {
                let on: Vec<i64> = title.versions.iter().filter(|v| v.monitored).map(|v| v.id).collect();
                let monitored = !on.is_empty();
                let title_files = files.get(&title.id);
                let poster = crate::announce::images_of(&title.data)
                    .into_iter()
                    .find(|i| i.kind == "poster")
                    .map(|i| i.url);
                for date in descriptor.calendar.iter().filter(|c| c.item_kind.is_none()) {
                    let Some(when) = date_of(title.data.get(&date.key)) else { continue };
                    if !in_range(when) || (!monitored && !query.unmonitored) {
                        continue;
                    }
                    out.push(CalendarEntry {
                        media_type: descriptor.id.clone(),
                        title_id: title.id,
                        title_name: title.name.clone(),
                        year: title.year,
                        date_key: date.key.clone(),
                        date_label: date.label.clone(),
                        date: title
                            .data
                            .get(&date.key)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        item: None,
                        monitored,
                        has_file: has_all(&on, title_files, |_| true),
                        overview: title.overview.clone(),
                        poster: poster.clone(),
                        tags: title.tags.clone(),
                    });
                }
                for (date, of_title) in &dated {
                    let ids = of_title.get(&title.id).into_iter().flatten();
                    for item in ids.filter_map(|id| items.get(id)) {
                        let Some(when) = date_of(item.data.get(&date.key)) else { continue };
                        // Of the versions that are on, those that monitor the item.
                        let asking: Vec<i64> =
                            on.iter().copied().filter(|v| item.monitored_in.contains(v)).collect();
                        let item_monitored = !asking.is_empty();
                        if !in_range(when) || (!item_monitored && !query.unmonitored) {
                            continue;
                        }
                        let below = below.get(&item.id).map(Vec::as_slice).unwrap_or_default();
                        out.push(CalendarEntry {
                            media_type: descriptor.id.clone(),
                            title_id: title.id,
                            title_name: title.name.clone(),
                            year: title.year,
                            date_key: date.key.clone(),
                            date_label: date.label.clone(),
                            date: item
                                .data
                                .get(&date.key)
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                            item: Some(item.clone()),
                            monitored: item_monitored,
                            has_file: has_all(&asking, title_files, |f| {
                                f.item_ids.iter().any(|i| *i == item.id || below.contains(i))
                            }),
                            overview: title.overview.clone(),
                            poster: poster.clone(),
                            tags: title.tags.clone(),
                        });
                    }
                }
            }
        }
        out.sort_by(|a, b| a.date.cmp(&b.date).then(a.title_name.cmp(&b.title_name)));
        Ok(out)
    }

    /// The calendar as an iCalendar feed, for calendar applications. Without dates it reaches
    /// further than the calendar does, both ways: a subscribed calendar is looked back into and
    /// planned with (upstream's `CalendarFeedController`).
    pub async fn calendar_feed(&self, query: &CalendarQuery) -> Result<String> {
        let today = Utc::now().date_naive();
        // A calendar covers at most a year.
        let past = query.past_days.unwrap_or(7).min(366);
        let future = query.future_days.unwrap_or(28).min(366 - past);
        let from_today = |days: i64| Some((today + Duration::days(days)).format("%Y-%m-%d").to_string());
        let mut query = query.clone();
        if query.start.is_none() {
            query.start = from_today(-(past as i64));
            query.end = query.end.or_else(|| from_today(future as i64));
        }
        let entries = self.calendar(&query).await?;
        let mut out = String::new();
        for line in
            ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Mediarr//Calendar//EN", "X-WR-CALNAME:Mediarr"]
        {
            push_line(&mut out, line);
        }
        let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        for entry in entries {
            let Some(when) = date_of(Some(&Value::String(entry.date.clone()))) else { continue };
            let summary = match &entry.item {
                Some(item) => format!("{} - {}", entry.title_name, item.name),
                None => format!("{} ({})", entry.title_name, entry.date_label),
            };
            push_line(&mut out, "BEGIN:VEVENT");
            push_line(
                &mut out,
                &format!(
                    "UID:mediarr-{}-{}-{}",
                    entry.title_id,
                    entry.item.as_ref().map(|i| i.id).unwrap_or(0),
                    entry.date_key
                ),
            );
            push_line(&mut out, &format!("DTSTAMP:{stamp}"));
            // An episode whose time is known is an appointment at that time, so that it is on the
            // right day wherever the calendar is read. Everything else takes a whole day.
            let timed = entry
                .item
                .as_ref()
                .filter(|_| entry.date_key == "airDate")
                .and_then(|item| broadcast(&item.data).map(|start| (start, runtime(&item.data))));
            if let Some((start, length)) = timed {
                let end = start + length.unwrap_or_else(|| Duration::minutes(30));
                push_line(&mut out, &format!("DTSTART:{}", start.format("%Y%m%dT%H%M%SZ")));
                push_line(&mut out, &format!("DTEND:{}", end.format("%Y%m%dT%H%M%SZ")));
            } else {
                push_line(&mut out, &format!("DTSTART;VALUE=DATE:{}", when.format("%Y%m%d")));
                push_line(
                    &mut out,
                    &format!("DTEND;VALUE=DATE:{}", (when + Duration::days(1)).format("%Y%m%d")),
                );
            }
            push_line(&mut out, &format!("SUMMARY:{}", escape_text(&summary)));
            if let Some(overview) = &entry.overview {
                push_line(&mut out, &format!("DESCRIPTION:{}", escape_text(overview)));
            }
            push_line(
                &mut out,
                &format!("STATUS:{}", if entry.has_file { "CONFIRMED" } else { "TENTATIVE" }),
            );
            push_line(&mut out, "END:VEVENT");
        }
        push_line(&mut out, "END:VCALENDAR");
        Ok(out)
    }
}
