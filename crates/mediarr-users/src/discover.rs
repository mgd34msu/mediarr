//! Discovery for requesting: the lists of the metadata gateway with the marks of what is
//! requested and available, a title's request page, the rows of the Discover page, what was
//! recently added, and music found by search.

use std::collections::{BTreeMap, HashMap};

use mediarr_core::Action;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
};
use mediarr_metadata::Kind;
use mediarr_metadata::discover::{
    CollectionDetail, DiscoverHit, DiscoverList, DiscoverMedia, DiscoverPage, DiscoverQuery, PersonCredit,
};
use mediarr_metadata::gateway::Title;

use crate::entity::{blocklist, media_status, request, request_item, slider};
use crate::error::{Error, Result};
use crate::marks::{deleted_at, over, standing};
use crate::media::default_source;
use crate::model::{
    DiscoverCollection, DiscoverCredit, DiscoverEntry, DiscoverMediaStatus, DiscoverPartStatus,
    DiscoverPerson, DiscoverRecent, DiscoverResults, DiscoverSlider, DiscoverSliderInput, DiscoverSliderKind,
    DiscoverSliderOrder, DiscoverTitle, LibraryVersion, MediaAvailability, MediaRequestStatus,
};
use crate::permissions as p;
use crate::placement::{
    Form, Held, HeldPart, album_ids, all_there, held, in_form, library_kind, library_title_by_ids,
    library_titles, part_status,
};
use crate::service::{Identity, Users};

/// What is known of one title for its marks.
#[derive(Debug, Default, Clone)]
struct Marks {
    standard: MediaAvailability,
    four_k: MediaAvailability,
    title_id: Option<i64>,
}

fn rank(availability: MediaAvailability) -> u8 {
    match availability {
        MediaAvailability::Unknown => 0,
        MediaAvailability::Pending => 1,
        MediaAvailability::Processing => 2,
        MediaAvailability::PartiallyAvailable => 3,
        MediaAvailability::Available => 4,
        MediaAvailability::Deleted => 1,
        MediaAvailability::Blocklisted => 5,
    }
}

fn raise(slot: &mut MediaAvailability, to: MediaAvailability) {
    if rank(to) > rank(*slot) {
        *slot = to;
    }
}

fn from_request(status: MediaRequestStatus) -> MediaAvailability {
    match status {
        MediaRequestStatus::Pending => MediaAvailability::Pending,
        MediaRequestStatus::Approved => MediaAvailability::Processing,
        MediaRequestStatus::PartiallyAvailable => MediaAvailability::PartiallyAvailable,
        MediaRequestStatus::Available => MediaAvailability::Available,
        MediaRequestStatus::Declined | MediaRequestStatus::Failed | MediaRequestStatus::Deleted => {
            MediaAvailability::Unknown
        }
    }
}

/// What the requests for one form of a title say of it. One for some seasons or albums says
/// nothing of the others, so when it is fulfilled only a part of the title is known to be
/// there; and while another still waits, not even one for all of it says that all is there.
fn from_rows<'a>(kind: Kind, rows: impl Iterator<Item = &'a request::Model>) -> MediaAvailability {
    let mut known = MediaAvailability::Unknown;
    let mut some_only = false;
    for row in rows {
        let said = from_request(MediaRequestStatus::parse(&row.status));
        some_only |= !matches!(said, MediaAvailability::Unknown | MediaAvailability::Available);
        let part = said == MediaAvailability::Available && !row.whole;
        raise(
            &mut known,
            if part && kind != Kind::Movie { MediaAvailability::PartiallyAvailable } else { said },
        );
    }
    if some_only && kind != Kind::Movie && known == MediaAvailability::Available {
        known = MediaAvailability::PartiallyAvailable;
    }
    known
}

impl Users {
    /// The language and region Discover asks in, for this user.
    fn locale_for(&self, who: &Identity) -> (Option<String>, Option<String>) {
        let settings = self.request_settings();
        let mine = Self::preferences_of(&who.user);
        let language = Some(mine.locale.clone())
            .filter(|l| !l.is_empty())
            .or_else(|| Some(settings.discover_language.clone()).filter(|l| !l.is_empty()));
        let region = Some(mine.discover_region.clone())
            .filter(|r| !r.is_empty())
            .or_else(|| Some(settings.discover_region.clone()).filter(|r| !r.is_empty()));
        (language.map(|l| l.split(['-', '_']).next().unwrap_or_default().to_string()), region)
    }

    /// The original languages Discover keeps to for this user: their own choice, else the
    /// installation's; none for every language.
    fn original_languages(&self, who: &Identity) -> Vec<String> {
        let mine = Self::preferences_of(&who.user).original_language;
        let chosen = if mine.trim().is_empty() { self.request_settings().original_language } else { mine };
        let codes: Vec<String> = chosen
            .split(['|', ','])
            .map(|code| code.trim().to_ascii_lowercase())
            .filter(|code| !code.is_empty())
            .collect();
        if codes.iter().any(|code| code == "all") { Vec::new() } else { codes }
    }

    /// The region whose streaming services someone sees: the settings' streaming region, else
    /// their Discover region, else the United States (as upstream).
    pub fn streaming_region(&self, who: &Identity) -> String {
        let settings = self.request_settings();
        let (_, region) = self.locale_for(who);
        Some(settings.streaming_region.clone())
            .filter(|r| !r.is_empty())
            .or(region)
            .unwrap_or_else(|| "US".to_string())
    }

    /// The marks of many titles of one kind, by their ids at one provider.
    async fn marks(&self, kind: Kind, scheme: &str, ids: &[String]) -> Result<HashMap<String, Marks>> {
        let mut out: HashMap<String, Marks> = HashMap::new();
        let Some(media_type) = self.media_type_of(kind) else { return Ok(out) };
        if ids.is_empty() {
            return Ok(out);
        }
        let requests = request::Entity::find()
            .filter(request::Column::MediaType.eq(media_type.clone()))
            .filter(request::Column::Source.eq(scheme))
            .filter(request::Column::ForeignId.is_in(ids.to_vec()))
            .all(self.conn())
            .await?;
        let set = media_status::Entity::find()
            .filter(media_status::Column::MediaType.eq(media_type.clone()))
            .filter(media_status::Column::Source.eq(scheme))
            .filter(media_status::Column::ForeignId.is_in(ids.to_vec()))
            .all(self.conn())
            .await?;
        let mut set_for: HashMap<String, Vec<media_status::Model>> = HashMap::new();
        for row in set {
            set_for.entry(row.foreign_id.clone()).or_default().push(row);
        }
        let mut asked: HashMap<String, Vec<request::Model>> = HashMap::new();
        for row in requests {
            asked.entry(row.foreign_id.clone()).or_default().push(row);
        }
        let mut counting: HashMap<&str, Vec<&request::Model>> = HashMap::new();
        for (id, rows) in &asked {
            let set = set_for.get(id).map(Vec::as_slice).unwrap_or_default();
            let rows: Vec<_> = rows.iter().filter(|row| !over(row, set)).collect();
            if rows.is_empty() {
                continue;
            }
            let marks = out.entry(id.clone()).or_default();
            marks.standard = from_rows(kind, rows.iter().copied().filter(|row| !row.is_4k));
            marks.four_k = from_rows(kind, rows.iter().copied().filter(|row| row.is_4k));
            marks.title_id = rows.iter().find_map(|row| row.title_id);
            counting.insert(id, rows);
        }
        let settings = self.request_settings();
        let four_k_name = settings.of(&media_type).four_k_version_name;
        let forms = [false, true].map(|four_k| self.form(&media_type, four_k));
        let named = library_titles(self, &media_type, scheme, ids).await?;
        let mut title_ids: Vec<i64> = named.values().flat_map(|n| n.all()).collect();
        title_ids.sort_unstable();
        title_ids.dedup();
        let library = held(self, kind, &title_ids).await?;
        let arrived = match kind {
            Kind::Movie => HashMap::new(),
            _ => self.arrived(counting.values().flatten().map(|row| row.id).collect()).await?,
        };
        let mut newest: HashMap<(String, bool), chrono::DateTime<chrono::Utc>> = HashMap::new();
        for (id, named) in named {
            let marks = out.entry(id.clone()).or_default();
            let titles = named.all();
            marks.title_id = titles.first().copied();
            let versions: Vec<&Held> =
                titles.iter().filter_map(|title| library.get(title)).flatten().collect();
            let rows = counting.get(id.as_str()).map(Vec::as_slice).unwrap_or_default();
            for form in forms {
                let versions: Vec<&Held> = versions
                    .iter()
                    .copied()
                    .filter(|version| in_form(&version.version, &four_k_name, form))
                    .collect();
                let arrived: Vec<&request_item::Model> = rows
                    .iter()
                    .filter(|row| row.is_4k == form.four_k)
                    .filter_map(|row| arrived.get(&row.id))
                    .flatten()
                    .collect();
                if !arrived.is_empty() && all_there(kind, settings.allow_specials, &versions, &arrived) {
                    raise(
                        if form.four_k { &mut marks.four_k } else { &mut marks.standard },
                        MediaAvailability::Available,
                    );
                }
            }
            for version in versions {
                let have = version.availability(kind, settings.allow_specials);
                for form in forms.iter().filter(|f| in_form(&version.version, &four_k_name, **f)) {
                    raise(if form.four_k { &mut marks.four_k } else { &mut marks.standard }, have);
                    if let Some(added) = version.newest_file {
                        let latest = newest.entry((id.clone(), form.four_k)).or_insert(added);
                        *latest = added.max(*latest);
                    }
                }
            }
        }
        if let Ok(servers) = self.servers() {
            let four_k_counts = self.form(&media_type, false).four_k_counts;
            // Of a series or artist no more is known here than that something of it is there.
            let have = match kind {
                Kind::Movie => MediaAvailability::Available,
                _ => MediaAvailability::PartiallyAvailable,
            };
            for (id, (standard, four_k)) in servers.present(scheme, ids, library_kind(kind)).await? {
                let mut there = [standard || (four_k && four_k_counts), four_k];
                // What was marked deleted a server may still list from before.
                if let Some(set) = set_for.get(&id)
                    && forms.iter().any(|form| deleted_at(set, form.four_k).is_some())
                {
                    let ids = BTreeMap::from([(scheme.to_string(), id.clone())]);
                    let copies = self.presence_of(kind, &ids).await?;
                    for (there, form) in there.iter_mut().zip(forms) {
                        let believed = self.believed(&copies, set, form.four_k).await?;
                        *there &= believed.iter().any(|copy| form.on(copy));
                    }
                }
                let marks = out.entry(id).or_default();
                if there[0] {
                    raise(&mut marks.standard, have);
                }
                if there[1] {
                    raise(&mut marks.four_k, have);
                }
            }
        }
        let blocked = blocklist::Entity::find()
            .filter(blocklist::Column::MediaType.eq(media_type.clone()))
            .filter(blocklist::Column::Source.eq(scheme))
            .filter(blocklist::Column::ForeignId.is_in(ids.to_vec()))
            .all(self.conn())
            .await?;
        // A status set by hand stands over what was found.
        for (id, set) in set_for {
            let requests = asked.get(&id).map(Vec::as_slice).unwrap_or_default();
            for four_k in [false, true] {
                let added = newest.get(&(id.clone(), four_k)).copied();
                let Some(status) = standing(&set, four_k, requests, added) else { continue };
                let marks = out.entry(id.clone()).or_default();
                if four_k {
                    marks.four_k = status;
                } else {
                    marks.standard = status;
                }
            }
        }
        for row in blocked {
            let marks = out.entry(row.foreign_id).or_default();
            marks.standard = MediaAvailability::Blocklisted;
            marks.four_k = MediaAvailability::Blocklisted;
        }
        Ok(out)
    }

    /// The seasons and albums that have arrived for some requests, by request.
    async fn arrived(&self, requests: Vec<i64>) -> Result<HashMap<i64, Vec<request_item::Model>>> {
        let mut out: HashMap<i64, Vec<request_item::Model>> = HashMap::new();
        for some in requests.chunks(500) {
            let found = request_item::Entity::find()
                .filter(request_item::Column::RequestId.is_in(some.iter().copied()))
                .filter(request_item::Column::Status.eq(MediaRequestStatus::Available.as_str()))
                .all(self.conn())
                .await?;
            for item in found {
                out.entry(item.request_id).or_default().push(item);
            }
        }
        Ok(out)
    }

    /// The titles the request platform knows, requested or with a status set by hand, with
    /// what is known of them now (upstream's `GET /media`).
    pub async fn known_titles(&self, query: crate::model::MediaListQuery) -> Result<crate::model::MediaList> {
        use crate::model::{MediaList, MediaListEntry, MediaListFilter, MediaListSort};
        let paging =
            mediarr_core::paging::Paging::new(query.page.unwrap_or(1), query.page_size.unwrap_or(20))?;
        let wanted = |media_type: &str| query.media_type.as_deref().is_none_or(|w| w == media_type);
        let mut titles: BTreeMap<(String, String, String), MediaListEntry> = BTreeMap::new();
        for row in request::Entity::find().all(self.conn()).await? {
            if !wanted(&row.media_type) {
                continue;
            }
            let key = (row.media_type.clone(), row.source.clone(), row.foreign_id.clone());
            let entry = titles.entry(key).or_insert_with(|| MediaListEntry {
                media_type: row.media_type.clone(),
                source: row.source.clone(),
                foreign_id: row.foreign_id.clone(),
                title: row.title.clone(),
                year: row.year,
                poster: row.poster.clone(),
                status: MediaAvailability::Unknown,
                status_4k: MediaAvailability::Unknown,
                title_id: None,
                requests: 0,
                added_at: row.created_at,
                modified_at: row.updated_at,
            });
            entry.requests += 1;
            entry.added_at = entry.added_at.min(row.created_at);
            entry.modified_at = entry.modified_at.max(row.updated_at);
            if entry.poster.is_none() {
                entry.poster = row.poster.clone();
            }
        }
        for row in media_status::Entity::find().all(self.conn()).await? {
            if !wanted(&row.media_type) {
                continue;
            }
            let key = (row.media_type.clone(), row.source.clone(), row.foreign_id.clone());
            let entry = titles.entry(key).or_insert_with(|| MediaListEntry {
                media_type: row.media_type.clone(),
                source: row.source.clone(),
                foreign_id: row.foreign_id.clone(),
                title: row.title.clone(),
                year: None,
                poster: None,
                status: MediaAvailability::Unknown,
                status_4k: MediaAvailability::Unknown,
                title_id: None,
                requests: 0,
                added_at: row.created_at,
                modified_at: row.created_at,
            });
            entry.modified_at = entry.modified_at.max(row.created_at);
        }
        // The marks, asked for once per media type and source.
        let mut groups: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for (media_type, source, foreign_id) in titles.keys() {
            groups.entry((media_type.clone(), source.clone())).or_default().push(foreign_id.clone());
        }
        for ((media_type, source), ids) in groups {
            let Ok(kind) = self.kind_of(&media_type) else { continue };
            let found = self.marks(kind, &source, &ids).await?;
            for (foreign_id, marks) in found {
                if let Some(entry) = titles.get_mut(&(media_type.clone(), source.clone(), foreign_id)) {
                    entry.status = marks.standard;
                    entry.status_4k = marks.four_k;
                    entry.title_id = marks.title_id;
                }
            }
        }
        let keep = |status: MediaAvailability| match query.filter.unwrap_or_default() {
            MediaListFilter::All => true,
            MediaListFilter::Available => status == MediaAvailability::Available,
            MediaListFilter::Partial => status == MediaAvailability::PartiallyAvailable,
            MediaListFilter::AllAvailable => {
                matches!(status, MediaAvailability::Available | MediaAvailability::PartiallyAvailable)
            }
            MediaListFilter::Processing => status == MediaAvailability::Processing,
            MediaListFilter::Pending => status == MediaAvailability::Pending,
            MediaListFilter::Deleted => status == MediaAvailability::Deleted,
        };
        let mut records: Vec<MediaListEntry> =
            titles.into_values().filter(|entry| keep(entry.status) || keep(entry.status_4k)).collect();
        match query.sort.unwrap_or_default() {
            MediaListSort::Added => records.sort_by_key(|a| std::cmp::Reverse(a.added_at)),
            MediaListSort::Modified => records.sort_by_key(|a| std::cmp::Reverse(a.modified_at)),
        }
        let total = records.len() as u64;
        let records = records
            .into_iter()
            .skip(usize::try_from(paging.offset()).unwrap_or(usize::MAX))
            .take(usize::try_from(paging.page_size()).unwrap_or(usize::MAX))
            .collect();
        Ok(MediaList { page: paging.page(), page_size: paging.page_size(), total, records })
    }

    /// Discover entries with their marks. With `browsing`, what the settings hide is left out:
    /// someone who searched for a title, or opened its collection, is to find it there.
    async fn entries(&self, hits: Vec<DiscoverHit>, browsing: bool) -> Result<Vec<DiscoverEntry>> {
        let settings = self.request_settings();
        let mut by_kind: BTreeMap<(u8, String), Vec<String>> = BTreeMap::new();
        for hit in &hits {
            let kind = match hit.media {
                DiscoverMedia::Movie => 0,
                DiscoverMedia::Series => 1,
                DiscoverMedia::Artist => 2,
                _ => continue,
            };
            if let Some(id) = hit.ids.get(&hit.source) {
                by_kind.entry((kind, hit.source.clone())).or_default().push(id.clone());
            }
        }
        let mut marks: HashMap<(u8, String), HashMap<String, Marks>> = HashMap::new();
        for ((kind, scheme), ids) in by_kind {
            let metadata_kind = match kind {
                0 => Kind::Movie,
                1 => Kind::Series,
                _ => Kind::Music,
            };
            marks.insert((kind, scheme.clone()), self.marks(metadata_kind, &scheme, &ids).await?);
        }
        let mut out = Vec::with_capacity(hits.len());
        for hit in hits {
            let (kind, metadata_kind) = match hit.media {
                DiscoverMedia::Movie => (0, Some(Kind::Movie)),
                DiscoverMedia::Series => (1, Some(Kind::Series)),
                DiscoverMedia::Artist => (2, Some(Kind::Music)),
                _ => (9, None),
            };
            let found = hit
                .ids
                .get(&hit.source)
                .and_then(|id| marks.get(&(kind, hit.source.clone())).and_then(|m| m.get(id)))
                .cloned()
                .unwrap_or_default();
            let hidden = match found.standard {
                MediaAvailability::Available => settings.hide_available,
                MediaAvailability::Blocklisted => settings.hide_blocklisted,
                MediaAvailability::Pending | MediaAvailability::Processing => settings.hide_requested,
                _ => false,
            };
            if browsing && hidden {
                continue;
            }
            out.push(DiscoverEntry {
                status: DiscoverMediaStatus {
                    availability: found.standard,
                    availability_4k: found.four_k,
                    title_id: found.title_id,
                    media_type: metadata_kind.and_then(|k| self.media_type_of(k)),
                },
                hit,
            });
        }
        Ok(out)
    }

    fn results(&self, page: DiscoverPage, entries: Vec<DiscoverEntry>, stale: bool) -> DiscoverResults {
        DiscoverResults {
            page: page.page,
            total_pages: page.total_pages,
            total_results: page.total_results,
            results: entries,
            stale,
        }
    }

    /// A list of the metadata gateway, with the marks of every title.
    pub async fn discover(&self, mut query: DiscoverQuery, who: &Identity) -> Result<DiscoverResults> {
        let (language, region) = self.locale_for(who);
        query.language = query.language.or(language);
        query.region = query.region.or(region);
        if let DiscoverList::WatchProvider { region, .. } = &mut query.list
            && region.trim().is_empty()
        {
            *region = self.streaming_region(who);
        }
        // The lists one browses keep to the original languages chosen. A search, a list of
        // one language, what goes with one title and what is trending show what there is.
        let languages = match query.list {
            DiscoverList::Popular
            | DiscoverList::TopRated
            | DiscoverList::Upcoming
            | DiscoverList::NowPlaying
            | DiscoverList::Genre { .. }
            | DiscoverList::Studio { .. }
            | DiscoverList::Network { .. }
            | DiscoverList::Keyword { .. }
            | DiscoverList::WatchProvider { .. } => self.original_languages(who),
            _ => Vec::new(),
        };
        // The provider keeps to them itself, in full pages. Of the titles that are rated best
        // and those in cinemas it only has whole lists, from which the others are left out here.
        if !languages.is_empty() && !matches!(query.list, DiscoverList::TopRated | DiscoverList::NowPlaying) {
            query.original_language = Some(languages.join("|"));
        }
        let (mut page, freshness) = self.gateway()?.discover(&query).await?;
        if !languages.is_empty() {
            page.results.retain(|hit| {
                hit.original_language
                    .as_ref()
                    .is_some_and(|own| languages.iter().any(|code| code.eq_ignore_ascii_case(own)))
            });
        }
        let browsing = !matches!(query.list, DiscoverList::Search { .. });
        let entries = self.entries(page.results.clone(), browsing).await?;
        Ok(self.results(page, entries, freshness.stale))
    }

    /// Artists found by name, for requesting music.
    pub async fn discover_music(&self, term: &str) -> Result<DiscoverResults> {
        let term = term.trim();
        if term.is_empty() {
            return Err(Error::invalid("give a name to look for"));
        }
        let media_type = self
            .media_type_of(Kind::Music)
            .ok_or_else(|| Error::invalid("there is no media type for music"))?;
        let query =
            mediarr_metadata::provider::Query { term: term.to_string(), limit: 40, ..Default::default() };
        let (hits, freshness) = self.gateway()?.search(&media_type, &query).await?;
        let hits: Vec<DiscoverHit> = hits
            .into_iter()
            .map(|hit| DiscoverHit {
                media: DiscoverMedia::Artist,
                source: hit.source.clone(),
                ids: hit.ids,
                title: hit.title,
                original_title: hit.original_title,
                year: hit.year,
                date: hit.date,
                overview: hit.overview.or(hit.disambiguation),
                images: hit.images,
                popularity: hit.score,
                ..Default::default()
            })
            .collect();
        let total = hits.len() as u64;
        let entries = self.entries(hits, false).await?;
        Ok(DiscoverResults {
            page: 1,
            total_pages: 1,
            total_results: total,
            results: entries,
            stale: freshness.stale,
        })
    }

    /// A collection with the marks of its films.
    pub async fn discover_collection(&self, id: &str) -> Result<DiscoverCollection> {
        let (detail, _): (CollectionDetail, _) = self.gateway()?.collection(id).await?;
        let parts = self.entries(detail.parts, false).await?;
        Ok(DiscoverCollection {
            ids: detail.ids,
            name: detail.name,
            overview: detail.overview,
            images: detail.images,
            parts,
        })
    }

    /// A person with the marks of the titles they were in.
    pub async fn discover_person(&self, id: &str) -> Result<DiscoverPerson> {
        let (person, _) = self.gateway()?.person(id).await?;
        Ok(DiscoverPerson {
            ids: person.ids,
            name: person.name,
            biography: person.biography,
            birthday: person.birthday,
            deathday: person.deathday,
            place_of_birth: person.place_of_birth,
            known_for_department: person.known_for_department,
            homepage: person.homepage,
            also_known_as: person.also_known_as,
            popularity: person.popularity,
            images: person.images,
            cast: self.credits(person.cast).await?,
            crew: self.credits(person.crew).await?,
        })
    }

    async fn credits(&self, credits: Vec<PersonCredit>) -> Result<Vec<DiscoverCredit>> {
        let titles = credits.iter().map(|credit| credit.title.clone()).collect();
        let titles = self.entries(titles, false).await?;
        Ok(credits
            .into_iter()
            .zip(titles)
            .map(|(credit, title)| DiscoverCredit {
                title,
                character: credit.character,
                job: credit.job,
                department: credit.department,
                episode_count: credit.episode_count,
            })
            .collect())
    }

    /// Everything the request page of one title shows.
    pub async fn discover_title(
        &self,
        media_type: &str,
        source: Option<&str>,
        foreign_id: &str,
        who: &Identity,
    ) -> Result<DiscoverTitle> {
        let kind = self.kind_of(media_type)?;
        let source = source.filter(|s| !s.is_empty()).unwrap_or(default_source(kind)).to_string();
        let (summary, stale) = self.summary(media_type, &source, foreign_id).await?;
        let mut ids = summary.ids.clone();
        ids.entry(source.clone()).or_insert_with(|| foreign_id.to_string());
        let rows = self.requests_of(media_type, &ids, who).await?;
        let all_rows = {
            let mut condition = mediarr_db::sea_orm::Condition::any();
            for (scheme, id) in &ids {
                condition = condition.add(
                    mediarr_db::sea_orm::Condition::all()
                        .add(request::Column::Source.eq(scheme.clone()))
                        .add(request::Column::ForeignId.eq(id.clone())),
                );
            }
            request::Entity::find()
                .filter(request::Column::MediaType.eq(media_type))
                .filter(condition)
                .all(self.conn())
                .await?
        };
        let presence = self.presence_of(kind, &ids).await?;
        let set = self.hand_set(media_type, &ids).await?;
        let counting = || all_rows.iter().filter(|row| !over(row, &set));
        let blocklisted = self.blocked(media_type, &ids).await?;
        let title_id = library_title_by_ids(self, media_type, kind, &ids).await?;
        let mut standard = from_rows(kind, counting().filter(|row| !row.is_4k));
        let mut four_k = from_rows(kind, counting().filter(|row| row.is_4k));
        let settings = self.request_settings();
        let defaults = settings.of(media_type);
        let forms = [false, true].map(|four_k| self.form(media_type, four_k));
        // Only a version that has files or is followed counts, each for its own form.
        let library: Vec<Held> = match title_id {
            Some(id) => held(self, kind, &[id]).await?.remove(&id).unwrap_or_default(),
            None => Vec::new(),
        };
        for version in &library {
            let have = version.availability(kind, settings.allow_specials);
            for form in forms.iter().filter(|f| in_form(&version.version, &defaults.four_k_version_name, **f))
            {
                raise(if form.four_k { &mut four_k } else { &mut standard }, have);
            }
        }
        let copies =
            [self.believed(&presence, &set, false).await?, self.believed(&presence, &set, true).await?];
        let copies = |form: Form| &copies[usize::from(form.four_k)];
        // Parts: what the servers have of each season or album, what is requested of it, and
        // what the library has of it or follows without a request.
        let items = request_item::Entity::find()
            .filter(request_item::Column::RequestId.is_in(counting().map(|r| r.id).collect::<Vec<_>>()))
            .all(self.conn())
            .await?;
        let request_of: HashMap<i64, &request::Model> = all_rows.iter().map(|r| (r.id, r)).collect();
        for form in forms {
            let versions: Vec<&Held> =
                library.iter().filter(|v| in_form(&v.version, &defaults.four_k_version_name, form)).collect();
            let arrived: Vec<&request_item::Model> = items
                .iter()
                .filter(|item| item.status == MediaRequestStatus::Available.as_str())
                .filter(|item| request_of.get(&item.request_id).is_some_and(|r| r.is_4k == form.four_k))
                .collect();
            if !arrived.is_empty() && all_there(kind, settings.allow_specials, &versions, &arrived) {
                raise(if form.four_k { &mut four_k } else { &mut standard }, MediaAvailability::Available);
            }
        }
        let mut parts = Vec::new();
        for part in &summary.parts {
            let mut status = DiscoverPartStatus {
                number: part.number,
                foreign_id: part.foreign_id.clone(),
                availability: MediaAvailability::Unknown,
                availability_4k: MediaAvailability::Unknown,
            };
            for item in
                items.iter().filter(|item| item.number == part.number && item.foreign_id == part.foreign_id)
            {
                let availability = from_request(MediaRequestStatus::parse(&item.status));
                let request = request_of.get(&item.request_id);
                // A fulfilled request for a whole artist leaves the albums nobody follows:
                // they are not on their way.
                if availability == MediaAvailability::Processing
                    && request.is_some_and(|r| r.status == MediaRequestStatus::Available.as_str())
                {
                    continue;
                }
                if request.is_some_and(|r| r.is_4k) {
                    raise(&mut status.availability_4k, availability);
                } else {
                    raise(&mut status.availability, availability);
                }
            }
            for version in &library {
                let same = |held: &&HeldPart| held.is(part.number, part.foreign_id.as_deref());
                let Some(have) = version.parts.iter().find(same).map(HeldPart::availability) else {
                    continue;
                };
                for form in
                    forms.iter().filter(|f| in_form(&version.version, &defaults.four_k_version_name, **f))
                {
                    let slot =
                        if form.four_k { &mut status.availability_4k } else { &mut status.availability };
                    raise(slot, have);
                }
            }
            let album = album_ids(&library, part.foreign_id.as_deref());
            for form in forms {
                let have = match part_status(kind, form, part.number, &album, part.expected, copies(form)) {
                    MediaRequestStatus::Available => MediaAvailability::Available,
                    MediaRequestStatus::PartiallyAvailable => MediaAvailability::PartiallyAvailable,
                    _ => continue,
                };
                if form.four_k {
                    raise(&mut status.availability_4k, have)
                } else {
                    raise(&mut status.availability, have)
                }
            }
            parts.push(status);
        }
        for form in forms {
            // Specials that cannot be asked for do not keep a series from being complete.
            let mut counted =
                parts.iter().filter(|p| settings.allow_specials || p.number != Some(0)).peekable();
            let complete = counted.peek().is_some()
                && counted.all(|p| {
                    let availability = if form.four_k { p.availability_4k } else { p.availability };
                    availability == MediaAvailability::Available
                });
            let on_server = copies(form).iter().any(|server| form.on(server));
            let have = if complete || (on_server && kind == Kind::Movie) {
                MediaAvailability::Available
            } else if on_server {
                MediaAvailability::PartiallyAvailable
            } else {
                continue;
            };
            if form.four_k { raise(&mut four_k, have) } else { raise(&mut standard, have) }
        }
        // A status set by hand stands over what was found, for the seasons and albums too:
        // a title marked deleted is offered again as a whole.
        for form in forms {
            let newest_file = library
                .iter()
                .filter(|v| in_form(&v.version, &defaults.four_k_version_name, form))
                .filter_map(|v| v.newest_file)
                .max();
            let Some(status) = standing(&set, form.four_k, &all_rows, newest_file) else { continue };
            *(if form.four_k { &mut four_k } else { &mut standard }) = status;
            for part in &mut parts {
                let slot = if form.four_k { &mut part.availability_4k } else { &mut part.availability };
                match status {
                    MediaAvailability::PartiallyAvailable => {}
                    MediaAvailability::Deleted => *slot = MediaAvailability::Unknown,
                    other => *slot = other,
                }
            }
        }
        if blocklisted {
            standard = MediaAvailability::Blocklisted;
            four_k = MediaAvailability::Blocklisted;
        }
        let four_k_allowed = defaults.four_k_enabled
            && kind != Kind::Music
            && who.has_any(&[
                p::REQUEST_4K,
                if kind == Kind::Movie { p::REQUEST_4K_MOVIE } else { p::REQUEST_4K_TV },
            ]);
        let requests = self.request_views(rows).await?;
        let open_issues = self.open_issues(media_type, &ids).await?;
        // The versions in the library, with whether each is the 4K one by the same rule the
        // file-delete uses, so the page names exactly what a delete takes. The configured 4K
        // name is used whether or not 4K requests are enabled, matching the delete.
        let four_k_name = defaults.four_k_version_name.trim();
        let library_versions: Vec<LibraryVersion> = library
            .iter()
            .map(|held| LibraryVersion {
                name: held.version.clone(),
                is_4k: !four_k_name.is_empty() && held.version.trim().eq_ignore_ascii_case(four_k_name),
            })
            .collect();
        let (movie, series, artist) = match summary.full {
            Title::Movie(movie) => (Some(movie), None, None),
            Title::Series(series) => (None, Some(series), None),
            Title::Artist(artist) => (None, None, Some(artist)),
        };
        Ok(DiscoverTitle {
            media_type: media_type.to_string(),
            source,
            foreign_id: foreign_id.to_string(),
            movie,
            series,
            artist,
            status: DiscoverMediaStatus {
                availability: standard,
                availability_4k: four_k,
                title_id,
                media_type: Some(media_type.to_string()),
            },
            parts,
            requests,
            presence,
            library_versions,
            open_issues,
            blocklisted,
            version_name: defaults.version_name,
            four_k_version_name: four_k_allowed.then_some(defaults.four_k_version_name),
            partial_requests: settings.partial_requests,
            allow_specials: settings.allow_specials,
            stale,
        })
    }

    /// What was added to the media servers lately.
    pub async fn recently_added(&self, limit: u64) -> Result<Vec<DiscoverRecent>> {
        let Ok(servers) = self.servers() else { return Ok(Vec::new()) };
        let names: HashMap<i64, String> = servers
            .rows()
            .await?
            .into_iter()
            .filter(|row| row.enabled)
            .map(|row| (row.id, row.name))
            .collect();
        let mut out = Vec::new();
        for item in servers.recently_added(limit.clamp(1, 100) * 2).await? {
            let (kind, scheme, id) = match item.kind.as_str() {
                "movie" => match (&item.tmdb_id, &item.imdb_id) {
                    (Some(tmdb), _) => (Kind::Movie, "tmdb", tmdb.clone()),
                    (None, Some(imdb)) => (Kind::Movie, "imdb", imdb.clone()),
                    _ => continue,
                },
                _ => match (&item.tmdb_id, &item.tvdb_id) {
                    (Some(tmdb), _) => (Kind::Series, "tmdb", tmdb.clone()),
                    (None, Some(tvdb)) => (Kind::Series, "tvdb", tvdb.clone()),
                    _ => continue,
                },
            };
            let Some(media_type) = self.media_type_of(kind) else { continue };
            let Some(added_at) = item.added_at else { continue };
            // What a server that is turned off has is not on offer.
            let Some(server_name) = names.get(&item.server_id) else { continue };
            out.push(DiscoverRecent {
                media_type,
                source: scheme.into(),
                foreign_id: id,
                title: item.title,
                year: item.year,
                added_at,
                server_name: server_name.clone(),
            });
            if out.len() as u64 >= limit {
                break;
            }
        }
        Ok(out)
    }

    // ---- the rows of the Discover page ----

    /// Makes the built-in rows of an installation that has none.
    pub(crate) async fn ensure_sliders(&self) -> Result<()> {
        if slider::Entity::find().count(self.conn()).await? > 0 {
            return Ok(());
        }
        let now = mediarr_db::now();
        for (position, kind) in DiscoverSliderKind::BUILTIN.iter().enumerate() {
            slider::ActiveModel {
                kind: Set(kind.as_str().into()),
                builtin: Set(true),
                enabled: Set(true),
                position: Set(position as i32),
                title: Set(None),
                data: Set(None),
                created_at: Set(now),
                ..Default::default()
            }
            .insert(self.conn())
            .await?;
        }
        Ok(())
    }

    pub async fn sliders(&self) -> Result<Vec<DiscoverSlider>> {
        Ok(slider::Entity::find()
            .order_by_asc(slider::Column::Position)
            .order_by_asc(slider::Column::Id)
            .all(self.conn())
            .await?
            .into_iter()
            .filter_map(|row| {
                Some(DiscoverSlider {
                    id: row.id,
                    kind: DiscoverSliderKind::parse(&row.kind)?,
                    builtin: row.builtin,
                    enabled: row.enabled,
                    position: row.position,
                    title: row.title,
                    data: row.data,
                })
            })
            .collect())
    }

    fn check_slider(input: &DiscoverSliderInput) -> Result<()> {
        if !input.kind.custom() {
            return Err(Error::invalid("that row is built in; turn it on or off instead"));
        }
        if input.title.trim().is_empty() || input.title.chars().count() > 200 {
            return Err(Error::invalid("a row needs a title of at most 200 characters"));
        }
        let data = input.data.trim();
        let valid = match input.kind {
            DiscoverSliderKind::Search => !data.is_empty() && data.len() <= 200,
            DiscoverSliderKind::MovieStreaming | DiscoverSliderKind::SeriesStreaming => data
                .split_once(':')
                .is_some_and(|(region, id)| region.len() == 2 && id.parse::<i64>().is_ok()),
            _ => data.parse::<i64>().is_ok(),
        };
        if !valid {
            return Err(Error::invalid(match input.kind {
                DiscoverSliderKind::Search => "give the words to search for",
                DiscoverSliderKind::MovieStreaming | DiscoverSliderKind::SeriesStreaming => {
                    "give the region and the service as US:8"
                }
                _ => "give one id, as a number",
            }));
        }
        Ok(())
    }

    pub async fn create_slider(&self, input: DiscoverSliderInput) -> Result<DiscoverSlider> {
        self.core().events().allow_change()?;
        Self::check_slider(&input)?;
        let position = slider::Entity::find().count(self.conn()).await? as i32;
        let row = slider::ActiveModel {
            kind: Set(input.kind.as_str().into()),
            builtin: Set(false),
            enabled: Set(input.enabled),
            position: Set(position),
            title: Set(Some(input.title.trim().to_string())),
            data: Set(Some(input.data.trim().to_string())),
            created_at: Set(mediarr_db::now()),
            ..Default::default()
        }
        .insert(self.conn())
        .await?;
        self.core().events().publish("discoverSlider", Action::Sync, None, &serde_json::Value::Null);
        self.sliders().await?.into_iter().find(|s| s.id == row.id).ok_or_else(|| Error::not_found("the row"))
    }

    pub async fn update_slider(&self, id: i64, input: DiscoverSliderInput) -> Result<DiscoverSlider> {
        self.core().events().allow_change()?;
        let row = slider::Entity::find_by_id(id)
            .one(self.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("row {id}")))?;
        if row.builtin {
            return Err(Error::invalid("a built-in row is only turned on or off"));
        }
        Self::check_slider(&input)?;
        let mut active: slider::ActiveModel = row.into();
        active.kind = Set(input.kind.as_str().into());
        active.title = Set(Some(input.title.trim().to_string()));
        active.data = Set(Some(input.data.trim().to_string()));
        active.enabled = Set(input.enabled);
        active.update(self.conn()).await?;
        self.core().events().publish("discoverSlider", Action::Sync, None, &serde_json::Value::Null);
        self.sliders()
            .await?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| Error::not_found(format!("row {id}")))
    }

    pub async fn delete_slider(&self, id: i64) -> Result<()> {
        self.core().events().allow_change()?;
        let row = slider::Entity::find_by_id(id)
            .one(self.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("row {id}")))?;
        if row.builtin {
            return Err(Error::invalid("a built-in row cannot be removed; turn it off instead"));
        }
        slider::Entity::delete_by_id(id).exec(self.conn()).await?;
        self.core().events().publish("discoverSlider", Action::Sync, None, &serde_json::Value::Null);
        Ok(())
    }

    /// Puts the rows in a new order and turns them on or off.
    pub async fn order_sliders(&self, order: DiscoverSliderOrder) -> Result<Vec<DiscoverSlider>> {
        self.core().events().allow_change()?;
        let places = &order.sliders;
        self.core()
            .db()
            .write(|txn| async move {
                for (position, place) in places.iter().enumerate() {
                    let Some(row) = slider::Entity::find_by_id(place.id).one(&*txn).await? else {
                        return Err(Error::not_found(format!("row {}", place.id)));
                    };
                    let mut active: slider::ActiveModel = row.into();
                    active.position = Set(position as i32);
                    active.enabled = Set(place.enabled);
                    active.update(&*txn).await?;
                }
                Ok::<_, Error>(())
            })
            .await?;
        self.core().events().publish("discoverSlider", Action::Sync, None, &serde_json::Value::Null);
        self.sliders().await
    }

    /// Puts the built-in rows back in their first order and removes the others.
    pub async fn reset_sliders(&self) -> Result<Vec<DiscoverSlider>> {
        self.core().events().allow_change()?;
        slider::Entity::delete_many().exec(self.conn()).await?;
        self.ensure_sliders().await?;
        self.core().events().publish("discoverSlider", Action::Sync, None, &serde_json::Value::Null);
        self.sliders().await
    }
}
