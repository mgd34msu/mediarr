//! What the library still wants (missing, cutoff unmet) and what comes out when, for every
//! media type, read from its descriptor: titles without items are wanted as a whole, titles
//! with items by the items releases are searched for.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use mediarr_core::commands::CommandContext;
use mediarr_core::entity::media_file;
use mediarr_core::files::{MediaFile, join_path};
use mediarr_core::media::library::{Item, Title};
use mediarr_core::paging::{Page, Paging};
use mediarr_core::{Error, Result};
use mediarr_db::Db;
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::{FileFormats, KnownFile};
use mediarr_releases::decision::{DecisionSettings, MinimumAvailability, MovieAvailability, Upgradable};
use mediarr_releases::language::Language;
use mediarr_releases::parser::model::EpisodeReleaseType;
use mediarr_releases::profiles::QualityProfile;
use mediarr_releases::quality::{ProperDownloadType, QualityModel, StoredQuality};
use mediarr_releases::search::{ReleaseSearch, SearchRequest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::pipeline::Pipeline;
use crate::rows::{self, Below, Dates, Described, Holding, Origin, Part, Tracked};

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

/// The dates of a film in the eyes of one of its versions, from the data of both, for the same
/// question the release search asks.
fn movie_availability(film: &Value, version: &Value) -> MovieAvailability {
    let date = |key: &str| date_of(film.get(key));
    MovieAvailability {
        minimum: match version.get("minimumAvailability").and_then(Value::as_str) {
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

/// When a title with these data came out.
fn title_release(data: &Value) -> Option<DateTime<Utc>> {
    ["digitalRelease", "physicalRelease", "inCinemas", "releaseDate", "firstAired"]
        .iter()
        .find_map(|k| date_of(data.get(*k)))
}

/// The items below `item` that files hold for a version: every descendant, except that
/// below a kind of which one child is the wanted one (an album's releases) only the wanted
/// child is followed. `all` gives every descendant whatever is wanted.
fn leaves_below(below: &Below, item: i64, version_id: i64, all: bool) -> Vec<i64> {
    let Some(children) = below.children.get(&item) else { return vec![item] };
    let one_of_them = !all && children.first().is_some_and(|(_, exclusive)| *exclusive);
    children
        .iter()
        .map(|(child, _)| *child)
        .filter(|child| !one_of_them || below.monitored.contains(&(version_id, *child)))
        .take(if one_of_them { 1 } else { usize::MAX })
        .flat_map(|child| leaves_below(below, child, version_id, all))
        .collect()
}

/// One wanted thing, with only what sorting it and searching for it take.
#[derive(Debug)]
struct Want {
    /// Where its version is in the list of versions.
    version: usize,
    item: Option<i64>,
    parent: Option<i64>,
    /// The files there are of it.
    files: Vec<i64>,
    date: Option<NaiveDate>,
    available: bool,
}

/// Which of the items `parts` of one version are wanted, each with the files there are of it: with
/// `short`, those of which one of these files is, or else those without all of their files.
fn wanted_parts(
    version_id: i64,
    parts: &[Part],
    files: &[Holding],
    below: &Below,
    short: Option<&HashSet<i64>>,
) -> Vec<(Part, Vec<i64>)> {
    // Which files hold which item.
    let mut held: HashMap<i64, Vec<usize>> = HashMap::new();
    for (at, file) in files.iter().enumerate() {
        for item in &file.item_ids {
            held.entry(*item).or_default().push(at);
        }
    }
    let mut out = Vec::new();
    for part in parts {
        // An item files hold itself (an episode), or through the items below it (an album's
        // tracks).
        let any_below = leaves_below(below, part.id, version_id, true);
        let wanted_below = leaves_below(below, part.id, version_id, false);
        let mut holding: Vec<usize> = std::iter::once(&part.id)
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
        let wanted = match short {
            Some(short) => holding.iter().any(|id| short.contains(id)),
            None => holding.is_empty() || (wanted_below != [part.id] && incomplete),
        };
        if wanted {
            out.push((*part, holding));
        }
    }
    out
}

/// A stored quality as the decisions take it.
fn quality_of(kind: ReleaseKind, stored: &Value) -> QualityModel {
    StoredQuality::deserialize(stored)
        .map_or_else(|_| QualityModel::unknown(kind), |quality| quality.resolve(kind))
}

/// The ids of the custom formats a recorded file matches.
fn formats_of(kind: ReleaseKind, formats: &FileFormats, file: &Described, title: &Origin) -> Vec<i64> {
    let texts = |list: &Value| -> Vec<String> {
        list.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
    };
    let languages: Vec<Language> =
        texts(&file.languages).iter().filter_map(|name| Language::by_name(name)).collect();
    let known = KnownFile {
        scene_name: file.scene_name.as_deref(),
        original_path: file.original_path.as_deref(),
        path: &join_path(&file.path, &file.relative_path),
        quality: quality_of(kind, &file.quality).quality,
        languages: &languages,
        release_group: file.release_group.as_deref(),
        edition: file.edition.as_deref(),
        size: file.size,
        indexer_flags: &texts(&file.indexer_flags),
        release_type: file.release_type.as_deref().and_then(EpisodeReleaseType::by_name),
    };
    let original = title.language.as_deref().and_then(|name| Language::by_name(name.trim()));
    formats.matching(&known, original, title.year).into_iter().map(|format| format.id).collect()
}

/// What decides whether a file falls short of the cutoff of its version's profile.
struct Cutoffs {
    kind: ReleaseKind,
    propers: ProperDownloadType,
    profiles: Vec<QualityProfile>,
    formats: FileFormats,
}

impl Cutoffs {
    /// The profile of a version when it says that files are replaced by better ones.
    fn profile_of(&self, version: &Tracked) -> Option<&QualityProfile> {
        let own = version.profile_id.and_then(|id| self.profiles.iter().find(|profile| profile.id == id));
        own.or_else(|| self.profiles.iter().min_by_key(|profile| profile.id))
            .filter(|profile| profile.upgrade_allowed)
    }

    /// The files of some versions that fall short, by version, by their quality or by the score
    /// of their custom formats. Versions without such a file are left out.
    async fn short(&self, db: &Db, versions: &[Tracked]) -> Result<HashMap<i64, HashSet<i64>>> {
        let mut profiles = HashMap::new();
        for version in versions {
            let Some(profile) = self.profile_of(version) else { continue };
            // The scores a file can have at all.
            let scores = || profile.format_items.iter().map(|format| format.score);
            let lowest = scores().map(|score| score.min(0)).fold(0, i32::saturating_add);
            let highest = scores().map(|score| score.max(0)).fold(0, i32::saturating_add);
            profiles.insert(version.version_id, (profile, lowest, highest));
        }
        let version_ids: Vec<i64> = profiles.keys().copied().collect();
        let mut out: HashMap<i64, HashSet<i64>> = HashMap::new();
        let mut depends = Vec::new();
        for (file, version, quality) in rows::qualities(db, &version_ids).await? {
            let Some((profile, lowest, highest)) = profiles.get(&version) else { continue };
            let upgradable = Upgradable::new(self.kind, profile, self.propers);
            // Which formats a file matches takes longest to tell, so it is asked last, and only
            // when it makes a difference.
            if upgradable.quality_cutoff_not_met(&quality_of(self.kind, &quality), None)
                || upgradable.custom_format_cutoff_not_met(*highest)
            {
                out.entry(version).or_default().insert(file);
            } else if upgradable.custom_format_cutoff_not_met(*lowest) {
                depends.push(file);
            }
        }
        if depends.is_empty() {
            return Ok(out);
        }
        let files = rows::described(db, &depends).await?;
        let title_ids: HashSet<i64> = files.iter().map(|file| file.title_id).collect();
        let mut titles = rows::origins(db, &title_ids.into_iter().collect::<Vec<_>>()).await?;
        let (kind, formats) = (self.kind, self.formats.clone());
        // Takes a moment for many files.
        let matched = tokio::task::spawn_blocking(move || {
            let mut matched = Vec::new();
            for file in &files {
                let title = titles.entry(file.title_id).or_default();
                matched.push((file.id, file.version_id, formats_of(kind, &formats, file, title)));
            }
            matched
        })
        .await
        .map_err(|error| Error::Internal(error.to_string()))?;
        for (file, version, formats) in matched {
            let Some((profile, ..)) = profiles.get(&version) else { continue };
            let upgradable = Upgradable::new(self.kind, profile, self.propers);
            if upgradable.custom_format_cutoff_not_met(profile.format_score(&formats)) {
                out.entry(version).or_default().insert(file);
            }
        }
        Ok(out)
    }
}

impl Pipeline {
    /// Everything of a media type that is wanted, or of the titles in `only`, and the versions
    /// it is wanted in. It comes in the order of the titles, their versions and their items.
    async fn wants(
        &self,
        media_type: &str,
        cutoff: bool,
        monitored: bool,
        only: Option<&[i64]>,
    ) -> Result<(Vec<Tracked>, Vec<Want>)> {
        let kind = self.handler(media_type)?.kind();
        let decision = self.core().settings().get::<DecisionSettings>();
        let now = Utc::now();
        let db = self.core().db();
        let item_kind = searched_item(kind);
        // What is monitored is so in a version that is. An item that is not can be of either.
        let which = (monitored || item_kind.is_none()).then_some(monitored);
        let without_files = item_kind.is_none() && !cutoff;
        let mut versions = rows::versions(db, media_type, only, which, without_files).await?;
        let mut cutoffs = None;
        if cutoff {
            let decides = Cutoffs {
                kind,
                propers: decision.download_propers_and_repacks,
                profiles: self.releases().quality_profiles(media_type).await?,
                formats: FileFormats::load(self.core(), media_type).await?,
            };
            versions.retain(|version| decides.profile_of(version).is_some());
            cutoffs = Some(decides);
        }
        let exclusive: Vec<String> = self
            .core()
            .library()
            .registry()
            .get(media_type)
            .map(|d| d.item_kinds.iter().filter(|k| k.exclusive).map(|k| k.id.clone()).collect())
            .unwrap_or_default();
        let mut out = Vec::new();
        // A part of the versions at a time, so that little of a large library is in memory.
        for (part, some) in versions.chunks(rows::AT_A_TIME).enumerate() {
            let short = match &cutoffs {
                Some(cutoffs) => Some(cutoffs.short(db, some).await?),
                None => None,
            };
            // Each with its place among all of them. Of a version without a file that falls short
            // nothing can be wanted.
            let asked: Vec<(usize, &Tracked)> = (part * rows::AT_A_TIME..)
                .zip(some)
                .filter(|(_, v)| short.as_ref().is_none_or(|short| short.contains_key(&v.version_id)))
                .collect();
            if asked.is_empty() {
                continue;
            }
            let version_ids: Vec<i64> = asked.iter().map(|(_, version)| version.version_id).collect();
            let files = rows::holdings(db, media_file::Column::VersionId, &version_ids).await?;
            let files_of =
                |version: &Tracked| files.get(&version.version_id).map(Vec::as_slice).unwrap_or_default();
            let Some(item_kind) = item_kind else {
                let dates = rows::title_dates(db, &version_ids).await?;
                for (place, version) in asked {
                    let files: Vec<i64> = files_of(version).iter().map(|file| file.id).collect();
                    // A file may have come since the versions were read.
                    if !cutoff && !files.is_empty() {
                        continue;
                    }
                    let Some((film, own)) = dates.get(&version.version_id) else { continue };
                    out.push(Want {
                        version: place,
                        item: None,
                        parent: None,
                        files,
                        date: title_release(film).map(|date| date.date_naive()),
                        available: movie_availability(film, own)
                            .is_available(now, decision.availability_delay),
                    });
                }
                continue;
            };
            let parts = rows::parts(db, &version_ids, item_kind, monitored).await?;
            // Episodes have nothing below them, and what lies below an item matters only where
            // there are files.
            let mut below = Below::default();
            if kind != ReleaseKind::Episode {
                let with_files = asked.iter().filter(|(_, version)| !files_of(version).is_empty());
                let (title_ids, version_ids): (HashSet<i64>, Vec<i64>) =
                    with_files.map(|(_, version)| (version.title_id, version.version_id)).unzip();
                let title_ids: Vec<i64> = title_ids.into_iter().collect();
                below = rows::below_items_of(db, &title_ids, &version_ids, &exclusive).await?;
            }
            let mut found = Vec::new();
            for (place, version) in asked {
                let Some(parts) = parts.get(&version.version_id) else { continue };
                let short = short.as_ref().and_then(|short| short.get(&version.version_id));
                let wanted = wanted_parts(version.version_id, parts, files_of(version), &below, short);
                found.extend(wanted.into_iter().map(|(part, files)| Want {
                    version: place,
                    item: Some(part.id),
                    parent: part.parent_id,
                    files,
                    date: None,
                    available: false,
                }));
            }
            let item_ids: Vec<i64> = found.iter().filter_map(|want| want.item).collect();
            let dates = rows::item_dates(db, &item_ids, item_dates).await?;
            for want in &mut found {
                let dates = want.item.and_then(|id| dates.get(&id).copied().flatten());
                want.date = dates.map(|(day, _)| day);
                want.available = dates.is_some_and(|(_, from)| from <= now);
            }
            out.extend(found.into_iter().filter(|want| cutoff || want.available));
        }
        Ok((versions, out))
    }

    /// The entries for some of what is wanted, with the titles, items and files they name.
    async fn entries(&self, versions: &[Tracked], wants: &[Want]) -> Result<Vec<WantedEntry>> {
        let mut title_ids: Vec<i64> =
            wants.iter().filter_map(|w| versions.get(w.version)).map(|v| v.title_id).collect();
        title_ids.sort_unstable();
        title_ids.dedup();
        let titles = self.core().library().titles(&title_ids).await?;
        let titles: HashMap<i64, Title> = titles.into_iter().map(|title| (title.id, title)).collect();
        let files = self.core().files().of_titles(&title_ids).await?;
        let item_ids: Vec<i64> = wants.iter().filter_map(|w| w.item).collect();
        let items = rows::items(self.core().db(), &item_ids).await?;
        let mut out = Vec::new();
        for want in wants {
            let Some(tracked) = versions.get(want.version) else { continue };
            // What is not there any more left the library while the list was made.
            let Some(title) = titles.get(&tracked.title_id) else { continue };
            let Some(version) = title.versions.iter().find(|v| v.id == tracked.version_id) else { continue };
            // An item that two versions want is in the list twice.
            let item = match want.item {
                Some(id) => match items.get(&id) {
                    Some(item) => Some(item.clone()),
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
        let (versions, mut wants) = self.wants(&query.media_type, cutoff, query.monitored, None).await?;
        match query.sort_key.as_str() {
            "title" => wants.sort_by_key(|w| versions.get(w.version).map(|v| v.sort_name.as_str())),
            _ => wants.sort_by_key(|w| w.date),
        }
        if !query.ascending {
            wants.reverse();
        }
        let total = wants.len() as u64;
        let from = usize::try_from(paging.offset()).unwrap_or(usize::MAX).min(wants.len());
        let size = usize::try_from(paging.page_size()).unwrap_or(usize::MAX);
        let to = from.saturating_add(size).min(wants.len());
        let records = self.entries(&versions, wants.get(from..to).unwrap_or_default()).await?;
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
        let (versions, mut wants) = self.wants(media_type, cutoff, true, titles).await?;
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
            let Some(version) = versions.get(want.version) else { continue };
            let (title_id, version_id) = (version.title_id, version.version_id);
            if let Some(parent) = want.parent
                && let Some(index) = grouped.get(&(title_id, version_id, parent))
            {
                requests[*index].1.item_ids.extend(want.item);
                continue;
            }
            if let Some(parent) = want.parent {
                grouped.insert((title_id, version_id, parent), requests.len());
            }
            requests.push((
                version.title.clone(),
                SearchRequest {
                    title_id,
                    version_id: Some(version_id),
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
            match search.automatic(request, source).await {
                Ok(result) => grabbed += result.grabbed.len(),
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
            let files = rows::holdings(db, media_file::Column::TitleId, &title_ids).await?;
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
