//! What the library still wants (missing, cutoff unmet) and what comes out when, for every
//! media type, read from its descriptor: titles without items are wanted as a whole, titles
//! with items by the items releases are searched for.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Item, Title, Version};
use mediarr_core::paging::{Page, Paging};
use mediarr_core::{Error, Result};
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::FileFormats;
use mediarr_releases::decision::{DecisionSettings, Upgradable};
use mediarr_releases::profiles::QualityProfile;
use mediarr_releases::quality::{ProperDownloadType, QualityModel, StoredQuality};
use mediarr_releases::search::{ReleaseSearch, SearchRequest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::pipeline::Pipeline;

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

/// Whether a film is far enough along to be looked for (upstream's `Movie.IsAvailable`).
pub fn movie_available(title: &Title, version: &Version, delay_days: i32, now: DateTime<Utc>) -> bool {
    let minimum = version.data.get("minimumAvailability").and_then(Value::as_str).unwrap_or("released");
    let in_cinemas = date_of(title.data.get("inCinemas"));
    let digital = date_of(title.data.get("digitalRelease"));
    let physical = date_of(title.data.get("physicalRelease"));
    let delay = Duration::days(i64::from(delay_days));
    let from = match minimum {
        "announced" => return true,
        "inCinemas" => in_cinemas,
        _ => match [digital, physical].into_iter().flatten().min() {
            Some(released) => Some(released),
            None => in_cinemas.map(|d| d + Duration::days(90)),
        },
    };
    match from {
        Some(date) => date + delay <= now,
        // A film without dates is looked for once its status says it is out.
        None => title.data.get("status").and_then(Value::as_str) == Some("released"),
    }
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
fn item_dates(data: &Value) -> Option<(NaiveDate, DateTime<Utc>)> {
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

/// The items below `item` that files hold for a version: every descendant, except that
/// below a kind of which one child is the wanted one (an album's releases) only the wanted
/// child is followed. `all` gives every descendant whatever is wanted.
fn leaves_below(items: &[Item], exclusive: &[String], item: &Item, version_id: i64, all: bool) -> Vec<i64> {
    let children: Vec<&Item> = items.iter().filter(|i| i.parent_id == Some(item.id)).collect();
    if children.is_empty() {
        return vec![item.id];
    }
    let followed: Vec<&Item> = match children.first() {
        Some(first) if !all && exclusive.contains(&first.kind) => {
            children.iter().copied().filter(|c| c.monitored_in.contains(&version_id)).take(1).collect()
        }
        _ => children,
    };
    followed.into_iter().flat_map(|c| leaves_below(items, exclusive, c, version_id, all)).collect()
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
    async fn wanted(&self, query: &WantedQuery, cutoff: bool) -> Result<Page<WantedEntry>> {
        let paging = Paging::new(query.page, query.page_size)?;
        let handler = self.handler(&query.media_type)?;
        let kind = handler.kind();
        let decision = self.core().settings().get::<DecisionSettings>();
        let now = Utc::now();
        let titles = Arc::new(self.core().library().all_titles(&query.media_type).await?);
        let ids: Vec<i64> = titles.iter().map(|t| t.id).collect();
        let files = Arc::new(self.core().files().of_titles(&ids).await?);
        let unmet = if cutoff {
            let profiles = self.releases().quality_profiles(&query.media_type).await?;
            let formats = FileFormats::load(self.core(), &query.media_type).await?;
            let (titles, files) = (titles.clone(), files.clone());
            let (propers, monitored) = (decision.download_propers_and_repacks, query.monitored);
            tokio::task::spawn_blocking(move || {
                files_short_of_cutoff(kind, &titles, &files, &profiles, &formats, propers, monitored)
            })
            .await
            .map_err(|error| Error::Internal(error.to_string()))?
        } else {
            HashSet::new()
        };
        let exclusive: Vec<String> = self
            .core()
            .library()
            .registry()
            .get(&query.media_type)
            .map(|d| d.item_kinds.iter().filter(|k| k.exclusive).map(|k| k.id.clone()).collect())
            .unwrap_or_default();
        let mut entries = Vec::new();
        for title in titles.iter() {
            let title_files: Vec<&MediaFile> =
                files.get(&title.id).map(|f| f.iter().collect()).unwrap_or_default();
            let items = match searched_item(kind) {
                Some(_) => self.core().library().get_title(title.id).await?.items,
                None => Vec::new(),
            };
            for version in &title.versions {
                let version_files: Vec<&MediaFile> =
                    title_files.iter().copied().filter(|f| f.version_id == version.id).collect();
                match searched_item(kind) {
                    None => {
                        if version.monitored != query.monitored {
                            continue;
                        }
                        let wanted = if cutoff {
                            !version_files.is_empty() && version_files.iter().any(|f| unmet.contains(&f.id))
                        } else {
                            version_files.is_empty()
                        };
                        if !wanted {
                            continue;
                        }
                        let available = match kind {
                            ReleaseKind::Movie => {
                                movie_available(title, version, decision.availability_delay, now)
                            }
                            _ => true,
                        };
                        entries.push(WantedEntry {
                            title: title.clone(),
                            version_id: version.id,
                            version_name: version.name.clone(),
                            item: None,
                            files: version_files.iter().map(|f| (*f).clone()).collect(),
                            available,
                            release_date: title_release(title).map(|d| d.format("%Y-%m-%d").to_string()),
                        });
                    }
                    Some(item_kind) => {
                        for item in items.iter().filter(|i| i.kind == item_kind) {
                            let monitored = version.monitored && item.monitored_in.contains(&version.id);
                            if monitored != query.monitored {
                                continue;
                            }
                            // An item files hold itself (an episode), or through the items
                            // below it (an album's tracks).
                            let any_below = leaves_below(&items, &exclusive, item, version.id, true);
                            let wanted_below = leaves_below(&items, &exclusive, item, version.id, false);
                            let holding: Vec<&MediaFile> = version_files
                                .iter()
                                .copied()
                                .filter(|f| f.item_ids.iter().any(|i| *i == item.id || any_below.contains(i)))
                                .collect();
                            let incomplete = wanted_below
                                .iter()
                                .any(|leaf| !version_files.iter().any(|f| f.item_ids.contains(leaf)));
                            let wanted = if cutoff {
                                holding.iter().any(|f| unmet.contains(&f.id))
                            } else {
                                holding.is_empty() || (wanted_below != [item.id] && incomplete)
                            };
                            let date = item_dates(&item.data);
                            let out = date.is_some_and(|(_, from)| from <= now);
                            if !wanted || (!cutoff && !out) {
                                continue;
                            }
                            entries.push(WantedEntry {
                                title: title.clone(),
                                version_id: version.id,
                                version_name: version.name.clone(),
                                item: Some(item.clone()),
                                files: holding.iter().map(|f| (*f).clone()).collect(),
                                available: out,
                                release_date: date.map(|(day, _)| day.format("%Y-%m-%d").to_string()),
                            });
                        }
                    }
                }
            }
        }
        match query.sort_key.as_str() {
            "title" => entries.sort_by(|a, b| a.title.sort_name.cmp(&b.title.sort_name)),
            _ => entries.sort_by(|a, b| a.release_date.cmp(&b.release_date)),
        }
        if !query.ascending {
            entries.reverse();
        }
        let total = entries.len() as u64;
        let records = entries
            .into_iter()
            .skip(usize::try_from(paging.offset()).unwrap_or(usize::MAX))
            .take(usize::try_from(paging.page_size()).unwrap_or(usize::MAX))
            .collect();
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

    /// Every wanted entry, for the search commands.
    async fn all_wanted(&self, media_type: &str, cutoff: bool) -> Result<Vec<WantedEntry>> {
        let query = WantedQuery {
            page: 1,
            page_size: 1000,
            media_type: media_type.to_string(),
            ..Default::default()
        };
        let first = self.wanted(&query, cutoff).await?;
        let mut out = first.records;
        let pages = first.total.div_ceil(1000);
        for page in 2..=pages {
            let next = WantedQuery { page, ..query.clone() };
            out.extend(self.wanted(&next, cutoff).await?.records);
        }
        Ok(out)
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
        let search = self
            .core()
            .service::<ReleaseSearch>()
            .ok_or_else(|| Error::Internal("the release search is not running".into()))?;
        let entries = self.all_wanted(media_type, cutoff).await?;
        let source = if user_invoked {
            mediarr_releases::decision::DecisionSource::UserInvokedSearch
        } else {
            mediarr_releases::decision::DecisionSource::Search
        };
        let mut requests: Vec<(String, SearchRequest)> = Vec::new();
        let mut grouped: std::collections::HashMap<(i64, i64, i64), usize> = std::collections::HashMap::new();
        for entry in entries.iter().filter(|e| e.available) {
            if titles.is_some_and(|t| !t.contains(&entry.title.id)) {
                continue;
            }
            let item = entry.item.as_ref().map(|i| i.id);
            let parent = entry.item.as_ref().and_then(|i| i.parent_id);
            if let Some(parent) = parent
                && let Some(index) = grouped.get(&(entry.title.id, entry.version_id, parent))
            {
                requests[*index].1.item_ids.extend(item);
                continue;
            }
            if let Some(parent) = parent {
                grouped.insert((entry.title.id, entry.version_id, parent), requests.len());
            }
            requests.push((
                entry.title.name.clone(),
                SearchRequest {
                    title_id: entry.title.id,
                    version_id: Some(entry.version_id),
                    item_ids: item.into_iter().collect(),
                    protocol: None,
                },
            ));
        }
        let mut searched = 0;
        let mut grabbed = 0;
        for (name, request) in &requests {
            match search.automatic(request, source).await {
                Ok(result) => grabbed += result.grabbed.len(),
                Err(error) => {
                    tracing::warn!(title = %name, %error, "a wanted title could not be searched for")
                }
            }
            searched += 1;
        }
        Ok(format!("Searched for {searched}, grabbed {grabbed}"))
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
        let mut out = Vec::new();
        for descriptor in self.core().library().registry().descriptors() {
            if query.media_type.as_ref().is_some_and(|m| *m != descriptor.id)
                || descriptor.calendar.is_empty()
            {
                continue;
            }
            let titles = self.core().library().all_titles(&descriptor.id).await?;
            let ids: Vec<i64> = titles.iter().map(|t| t.id).collect();
            let files = self.core().files().of_titles(&ids).await?;
            let item_level = descriptor.calendar.iter().any(|c| c.item_kind.is_some());
            for title in &titles {
                if !tags.is_empty() && !title.tags.iter().any(|t| tags.contains(t)) {
                    continue;
                }
                let monitored = title.versions.iter().any(|v| v.monitored);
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
                        has_file: title_files.is_some_and(|f| !f.is_empty()),
                        overview: title.overview.clone(),
                        poster: poster.clone(),
                        tags: title.tags.clone(),
                    });
                }
                if !item_level {
                    continue;
                }
                let detail = self.core().library().get_title(title.id).await?;
                for date in descriptor.calendar.iter().filter(|c| c.item_kind.is_some()) {
                    for item in detail.items.iter().filter(|i| Some(&i.kind) == date.item_kind.as_ref()) {
                        let Some(when) = date_of(item.data.get(&date.key)) else { continue };
                        let item_monitored = !item.monitored_in.is_empty() && monitored;
                        if !in_range(when) || (!item_monitored && !query.unmonitored) {
                            continue;
                        }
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
                            has_file: {
                                let below = leaves_below(&detail.items, &[], item, 0, true);
                                title_files.is_some_and(|f| {
                                    f.iter().any(|f| {
                                        f.item_ids.iter().any(|i| *i == item.id || below.contains(i))
                                    })
                                })
                            },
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

    /// The calendar as an iCalendar feed, for calendar applications.
    pub async fn calendar_feed(&self, query: &CalendarQuery) -> Result<String> {
        let entries = self.calendar(query).await?;
        let mut out = String::from(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Mediarr//Calendar//EN\r\nX-WR-CALNAME:Mediarr\r\n",
        );
        let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        for entry in entries {
            let Some(when) = date_of(Some(&Value::String(entry.date.clone()))) else { continue };
            let summary = match &entry.item {
                Some(item) => format!("{} - {}", entry.title_name, item.name),
                None => format!("{} ({})", entry.title_name, entry.date_label),
            };
            let escape = |s: &str| {
                s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace('\n', "\\n")
            };
            out.push_str("BEGIN:VEVENT\r\n");
            out.push_str(&format!(
                "UID:mediarr-{}-{}-{}\r\n",
                entry.title_id,
                entry.item.as_ref().map(|i| i.id).unwrap_or(0),
                entry.date_key
            ));
            out.push_str(&format!("DTSTAMP:{stamp}\r\n"));
            // An episode whose time is known is an appointment at that time, so that it is on the
            // right day wherever the calendar is read. Everything else takes a whole day.
            let timed = entry
                .item
                .as_ref()
                .filter(|_| entry.date_key == "airDate")
                .and_then(|item| broadcast(&item.data).map(|start| (start, runtime(&item.data))));
            if let Some((start, length)) = timed {
                let end = start + length.unwrap_or_else(|| Duration::minutes(30));
                out.push_str(&format!("DTSTART:{}\r\n", start.format("%Y%m%dT%H%M%SZ")));
                out.push_str(&format!("DTEND:{}\r\n", end.format("%Y%m%dT%H%M%SZ")));
            } else {
                out.push_str(&format!("DTSTART;VALUE=DATE:{}\r\n", when.format("%Y%m%d")));
                out.push_str(&format!(
                    "DTEND;VALUE=DATE:{}\r\n",
                    (when + Duration::days(1)).format("%Y%m%d")
                ));
            }
            out.push_str(&format!("SUMMARY:{}\r\n", escape(&summary)));
            if let Some(overview) = &entry.overview {
                out.push_str(&format!("DESCRIPTION:{}\r\n", escape(overview)));
            }
            out.push_str(&format!("STATUS:{}\r\n", if entry.has_file { "CONFIRMED" } else { "TENTATIVE" }));
            out.push_str("END:VEVENT\r\n");
        }
        out.push_str("END:VCALENDAR\r\n");
        Ok(out)
    }
}
