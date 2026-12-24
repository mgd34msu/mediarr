//! Reading the lists into the library (upstream `ImportListSyncCommand`,
//! `ImportListSyncService`, `ListFetchAndParseImportList`).
//!
//! One round, in this order:
//!
//! 1. every enabled list that is due is read: not before its kind's least interval has gone
//!    by since it was last read, not while it is left alone after failures (a person asking
//!    for one list gets it read at once);
//! 2. titles that came without a TMDb id get one from the metadata providers when they can;
//! 3. the library is cleaned of titles on no list, as `listSyncLevel` says, but only in a round
//!    of all lists, and of a media type only when all that its lists hold is known: a list
//!    that was down, was not read whole or has titles nobody could identify cannot make the
//!    library look abandoned. A title is only taken for one on no list when each title of the
//!    lists has an id at a provider it has one at too: without that, the two can be the same;
//! 4. what the lists that add automatically returned is added: not what is in the library
//!    already, not what is excluded, each title once. An album they name of an artist the
//!    library has is monitored, or added.
//!
//! A round that is cancelled does neither of the last two.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Duration as Span, Utc};
use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::media::library::{AddFromSource, Title, TitleDetail};
use mediarr_core::text::search_key;
use mediarr_metadata::model::{Outcome, SourceReport};
use serde_json::{Value, json};

use crate::albums::NamedAlbum;
use crate::anime::AnimeIds;
use crate::error::{Error, Result};
use crate::kinds;
use crate::model::{ListItem, ListKind, identifies};
use crate::service::{ImportLists, retry_of};
use crate::settings::CleanLevel;
use crate::store::{Stored, links_of, strings_of};

/// The command, and the task that queues it.
pub const COMMAND: &str = "ImportListSync";

/// The least time between two rounds, and the interval of the task.
pub const ROUND: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

/// The most titles of one round that are looked up at the metadata providers for lack of an
/// identifier; the rest are tried in a later round.
const MAX_LOOKUPS: usize = 150;

/// How long a title the providers did not know is not asked for again, so that the others
/// get their turn.
const ASK_AGAIN: Span = Span::days(7);

/// What a round did.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListSyncReport)]
pub struct SyncReport {
    pub read: u64,
    pub failed: u64,
    pub skipped: u64,
    /// The lists that could not be read because safe mode is on.
    pub refused: Vec<String>,
    pub added: u64,
    pub unmonitored: u64,
    /// Titles given the list sync tag.
    pub tagged: u64,
    pub removed: u64,
    /// What was left as it is of the titles on no list, with the reasons.
    pub not_cleaned: Vec<String>,
}

impl SyncReport {
    pub fn summary(&self) -> String {
        let mut said = format!(
            "{} lists read, {} failed, {} left out; {} titles added, {} unmonitored, {} tagged, {} removed",
            self.read, self.failed, self.skipped, self.added, self.unmonitored, self.tagged, self.removed
        );
        for reason in &self.not_cleaned {
            said.push_str("; ");
            said.push_str(reason);
        }
        if !self.refused.is_empty() {
            said.push_str(&format!("; not read because safe mode is on: {}", a_few(&self.refused)));
        }
        said
    }
}

/// The providers whose ids tell titles apart, the likeliest to be known first.
pub(crate) const SCHEMES: [&str; 7] = ["tvdb", "tmdb", "imdb", "tvmaze", "mal", "anilist", "musicbrainz"];

/// The providers whose ids the titles of the library carry. A title of a list that has one of
/// them is told from those of the library by it.
pub(crate) const CARRIED: [&str; 5] = ["tvdb", "tmdb", "imdb", "tvmaze", "musicbrainz"];

/// What the providers of ids are called.
fn provider_name(scheme: &str) -> &str {
    match scheme {
        "tvdb" => "TheTVDB",
        "tmdb" => "TMDb",
        "imdb" => "IMDb",
        "tvmaze" => "TVmaze",
        "musicbrainz" => "MusicBrainz",
        other => other,
    }
}

/// How a title is told apart from the others in one round.
fn key_of(links: &BTreeMap<String, String>, title: &str, year: Option<i32>) -> String {
    SCHEMES
        .iter()
        .find_map(|scheme| links.get(*scheme).map(|v| format!("{scheme}:{v}")))
        .unwrap_or_else(|| format!("title:{}:{}", title.to_lowercase(), year.unwrap_or(0)))
}

/// Whether a title of the library is one of `links`, by any provider both know.
fn same_title(title_links: &BTreeMap<String, String>, known: &HashMap<String, HashSet<String>>) -> bool {
    title_links.iter().any(|(scheme, id)| known.get(scheme).is_some_and(|ids| ids.contains(id)))
}

/// Puts an id at a provider into a list's title.
fn set_id(item: &mut ListItem, scheme: &str, id: &str) {
    match scheme {
        "tmdb" => item.tmdb_id = id.parse().ok(),
        "imdb" => item.imdb_id = Some(id.to_string()),
        other => {
            item.others.insert(other.to_string(), id.to_string());
        }
    }
}

/// A title by its name and year, where nothing else is known of it.
fn name_key(primary: &str, title: &str, year: Option<i32>) -> String {
    let mut name = search_key(title);
    if name.is_empty() {
        name = title.trim().to_string();
    }
    format!("{primary}|name:{name}:{}", year.unwrap_or(0))
}

/// What the providers are asked by for a title.
fn question_key(name: &str, identifiers: &BTreeMap<String, String>) -> String {
    format!("{name}|{identifiers:?}")
}

/// The last time the providers were asked for a title that none of them knew.
#[derive(Debug, Clone)]
struct Asked {
    at: DateTime<Utc>,
    /// The providers that could not be asked, because they had no key.
    keyless: Vec<String>,
}

/// What the providers said of a title.
enum Answer {
    /// Its id at the provider its media type adds titles by.
    Known(String),
    /// None of those that could be asked knows it.
    Unknown { keyless: Vec<String> },
}

/// The providers that did not say whether they know a title.
#[derive(Default)]
struct Silent {
    /// Why the first that should have answered did not.
    why: Option<String>,
    /// Those that need a key and have none.
    keyless: BTreeSet<String>,
}

impl Silent {
    fn note(&mut self, sources: &[SourceReport]) {
        for source in sources {
            match source.outcome {
                Outcome::NoKey => {
                    self.keyless.insert(source.provider.clone());
                }
                Outcome::KeyRejected | Outcome::RateLimited | Outcome::Unreachable => {
                    let why = source.detail.as_deref().unwrap_or("it could not be asked");
                    self.failed(format!("{}: {why}", source.provider));
                }
                _ => {}
            }
        }
    }

    fn failed(&mut self, why: String) {
        self.why.get_or_insert(why);
    }
}

/// What a round knows while it reads the lists.
#[derive(Default)]
struct Round {
    /// Known matches from the last rounds, so that a title is looked up once: an id at
    /// another provider, or a name and year, to the id at the provider a media type adds
    /// titles by. Empty for a name that stands for more than one.
    known: HashMap<String, String>,
    /// What came of asking the providers for a title they did not know.
    asked: HashMap<String, Asked>,
    /// How many titles were looked up.
    lookups: usize,
    /// What the library holds, by media type.
    shelves: HashMap<String, Shelf>,
    /// The ids of anime, once they were needed; none when they could not be read.
    anime: Option<Option<Arc<AnimeIds>>>,
}

impl Round {
    fn learn_name(&mut self, key: String, id: &str) {
        self.known
            .entry(key)
            .and_modify(|held| {
                if held != id {
                    held.clear();
                }
            })
            .or_insert_with(|| id.to_string());
    }

    fn id_of(&self, key: &str) -> Option<String> {
        self.known.get(key).filter(|id| !id.is_empty()).cloned()
    }
}

/// The titles of the library, for telling which of them a list means.
#[derive(Default)]
struct Shelf {
    /// Their ids, by provider.
    ids: HashMap<String, HashSet<String>>,
    /// Their names, once they were needed.
    names: Option<HashMap<String, Vec<Named>>>,
}

/// A title of the library, as found by one of its names.
struct Named {
    title_id: i64,
    year: Option<i32>,
    links: BTreeMap<String, String>,
}

impl Named {
    /// Whether an id says that this is another title than the one with these ids, for all
    /// that their names are the same.
    fn differs(&self, identifiers: &BTreeMap<String, String>) -> bool {
        CARRIED.iter().any(|scheme| {
            matches!((self.links.get(*scheme), identifiers.get(*scheme)), (Some(a), Some(b)) if a != b)
        })
    }
}

impl Shelf {
    /// An id of the one title of the library with this name, and with this year when one is
    /// given, that these ids do not speak against.
    fn by_name(
        &self,
        name: &str,
        year: Option<i32>,
        identifiers: &BTreeMap<String, String>,
        primary: &str,
    ) -> Option<(String, String)> {
        let mut found = self
            .names
            .as_ref()?
            .get(&search_key(name))?
            .iter()
            .filter(|named| (year.is_none() || named.year == year) && !named.differs(identifiers));
        let first = found.next()?;
        if !found.all(|other| other.title_id == first.title_id) {
            return None;
        }
        std::iter::once(primary)
            .chain(SCHEMES)
            .find_map(|scheme| Some((scheme.to_string(), first.links.get(scheme)?.clone())))
    }
}

/// The names a title of the library goes by.
fn names_of(title: &Title) -> Vec<String> {
    let data = &title.data;
    let mut names = vec![title.name.clone()];
    names.extend(
        ["providerTitle", "originalTitle"].iter().filter_map(|key| data[*key].as_str().map(str::to_string)),
    );
    for key in ["alternateTitles", "translations"] {
        let listed = data[key].as_array().into_iter().flatten();
        names.extend(listed.filter_map(|name| name["title"].as_str().map(str::to_string)));
    }
    names
}

/// Whether two names are the same but for capitals, accents and punctuation.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    let key = search_key(a);
    a.eq_ignore_ascii_case(b) || (!key.is_empty() && key == search_key(b))
}

/// Some names, and how many more there are.
fn a_few(names: &[String]) -> String {
    const SHOWN: usize = 5;
    let shown = names.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// Why the titles stored for a list may not be all it holds, when that is so.
fn doubt(list: &Stored, unread: &HashSet<i64>, now: DateTime<Utc>) -> Option<String> {
    if unread.contains(&list.row.id) || list.blocked(now) {
        return Some("it could not be read".into());
    }
    if list.last_sync().is_none() {
        return Some("it has not been read yet".into());
    }
    list.status.as_ref().and_then(|s| s.incomplete.clone())
}

/// Whether the command that runs the round was asked to stop.
fn stopped(ctx: Option<&CommandContext>) -> bool {
    ctx.is_some_and(CommandContext::is_cancelled)
}

impl ImportLists {
    /// What the titles of a media type are, for the lists.
    pub(crate) fn kind_of(&self, media_type: &str) -> ListKind {
        self.inner.media.iter().find(|m| m.id == media_type).map(|m| m.kind).unwrap_or(ListKind::Movie)
    }

    /// Reads the lists. With `only`, just that list, and at once.
    pub async fn sync(&self, only: Option<i64>, ctx: Option<&CommandContext>) -> Result<SyncReport> {
        let _round = self.inner.syncing.lock().await;
        let now = mediarr_db::now();
        let force = only.is_some();
        let mut ids: Vec<i64> = self.stored().await?.iter().map(|l| l.row.id).collect();
        if let Some(id) = only {
            ids.retain(|listed| *listed == id);
            if ids.is_empty() {
                return Err(Error::not_found(format!("import list {id}")));
            }
        }
        let mut report = SyncReport::default();
        // The lists that should have been read and were not.
        let mut unread: HashSet<i64> = HashSet::new();
        let mut round = Round::default();
        let with_key: HashSet<String> = self
            .inner
            .gateway
            .iter()
            .flat_map(|gateway| gateway.providers())
            .filter(|provider| provider.configured)
            .map(|provider| provider.id)
            .collect();
        for row in self.store().items().await? {
            let kind = self.kind_of(&row.media_type);
            let primary = kind.primary();
            let links = links_of(&row.links);
            let year = if kind == ListKind::Music { None } else { row.year };
            let name = name_key(primary, &row.title, year);
            if let Some(id) = links.get(primary) {
                for (scheme, other) in links.iter().filter(|(s, _)| s.as_str() != primary && identifies(s)) {
                    round.known.insert(format!("{primary}|{scheme}:{other}"), id.clone());
                }
                round.learn_name(name, id);
            } else if let Some(at) = row.asked_at {
                let keyless = strings_of(row.asked_without);
                // A provider that has been given a key since then may know the title.
                if keyless.iter().any(|provider| with_key.contains(provider)) {
                    continue;
                }
                let identifiers = links.into_iter().filter(|(scheme, _)| identifies(scheme)).collect();
                round.asked.insert(question_key(&name, &identifiers), Asked { at, keyless });
            }
        }

        for id in ids {
            if stopped(ctx) {
                return Ok(report);
            }
            // As it is now: the lists before it can have taken a while.
            let list = match self.store().get(id).await {
                Ok(list) if list.row.enabled => list,
                Ok(_) | Err(Error::NotFound(_)) => continue,
                Err(error) => return Err(error),
            };
            let Some(kind) = kinds::find(&list.row.implementation) else {
                tracing::warn!(list = %list.row.name, "the kind of this import list is not known; it is left out");
                report.skipped += 1;
                unread.insert(list.row.id);
                continue;
            };
            if !force {
                if list.blocked(now) {
                    tracing::debug!(list = %list.row.name, "left alone after failures");
                    report.skipped += 1;
                    unread.insert(list.row.id);
                    continue;
                }
                let interval = Span::from_std(kind.min_refresh).unwrap_or_default();
                if list.last_sync().is_some_and(|at| at + interval > now) {
                    report.skipped += 1;
                    continue;
                }
            }
            if let Some(ctx) = ctx {
                ctx.progress(format!("Reading {}", list.row.name)).await;
            }
            // Only of titles that are all the list held can a service say that nothing changed.
            let whole = list.status.as_ref().is_some_and(|status| status.incomplete.is_none());
            let since = list.last_sync().filter(|_| whole);
            let cx = self.context(&list.row.name, &list.row.media_type, Some(&list), since);
            match (kind.source)().fetch(&cx, &list.row.settings).await {
                Ok(fetched) => {
                    // Titles that could not be identified the last time get another chance,
                    // also when the service says that nothing changed.
                    let stored = self.items_of(list.row.id).await?;
                    // A service that is out of order can answer with a list of nothing.
                    let emptied = !fetched.unchanged
                        && fetched.items.is_empty()
                        && !(stored.is_empty() && list.last_sync().is_some());
                    let emptied = emptied.then(|| {
                        "it returned no titles, which counts when it returns none the next time too"
                            .to_string()
                    });
                    let items = if fetched.unchanged { stored } else { fetched.items };
                    let (items, unidentified) = self.resolve(&list, items, &mut round, ctx).await?;
                    if stopped(ctx) {
                        return Ok(report);
                    }
                    let unidentified = (!unidentified.is_empty()).then(|| {
                        format!(
                            "{} of its titles could not be identified: {}",
                            unidentified.len(),
                            a_few(&unidentified)
                        )
                    });
                    let reasons: Vec<String> =
                        fetched.incomplete.into_iter().chain(emptied).chain(unidentified).collect();
                    let incomplete = (!reasons.is_empty()).then(|| reasons.join("; "));
                    if let Some(why) = &incomplete {
                        tracing::warn!(list = %list.row.name, %why, "not all of the import list is known");
                    }
                    if self.store().put_reading(&list, &items, incomplete).await? {
                        report.read += 1;
                    } else {
                        tracing::info!(list = %list.row.name, "the import list was changed while it was read; what was read is left out");
                        report.skipped += 1;
                        unread.insert(id);
                    }
                }
                // That says nothing about how the service is doing.
                Err(error @ Error::SafeMode(_)) => {
                    tracing::info!(list = %list.row.name, %error, "the import list was not read");
                    report.refused.push(list.row.name.clone());
                    unread.insert(list.row.id);
                }
                Err(error) => {
                    tracing::warn!(list = %list.row.name, %error, "the import list could not be read");
                    self.store()
                        .record_failure(
                            list.row.id,
                            &error.to_string(),
                            retry_of(&error),
                            self.inner.started_at,
                        )
                        .await?;
                    report.failed += 1;
                    unread.insert(list.row.id);
                }
            }
        }
        self.inner.events.publish(
            crate::service::RESOURCE,
            mediarr_core::events::Action::Sync,
            None,
            &json!({}),
        );

        if only.is_none() && report.read > 0 && !stopped(ctx) {
            self.clean(&unread, &mut report, ctx).await?;
        }
        if !stopped(ctx) {
            self.add(&mut report, ctx).await?;
        }
        Ok(report)
    }

    /// What the library holds of a media type, with the names of its titles when `names`.
    async fn shelve(&self, media_type: &str, names: bool, round: &mut Round) -> Result<()> {
        if !round.shelves.contains_key(media_type) {
            let mut ids = HashMap::new();
            for scheme in SCHEMES {
                let found = self.inner.library.links_of(media_type, scheme).await?;
                ids.insert(scheme.to_string(), found.into_keys().collect());
            }
            round.shelves.insert(media_type.to_string(), Shelf { ids, names: None });
        }
        let Some(shelf) = round.shelves.get_mut(media_type) else { return Ok(()) };
        if !names || shelf.names.is_some() {
            return Ok(());
        }
        let mut by_name: HashMap<String, Vec<Named>> = HashMap::new();
        for title in self.inner.library.all_titles(media_type).await? {
            for name in names_of(&title).iter().map(|name| search_key(name)).collect::<BTreeSet<_>>() {
                by_name.entry(name).or_default().push(Named {
                    title_id: title.id,
                    year: title.year,
                    links: title.links.clone(),
                });
            }
        }
        by_name.remove("");
        shelf.names = Some(by_name);
        Ok(())
    }

    /// Gives the titles the id of the provider their media type adds titles by (TMDb for
    /// movies, TheTVDB for series) where the library or the providers know one. Titles the
    /// library has are not looked up. Answers the titles, and the names of those of which
    /// nobody could say whether the library has them.
    async fn resolve(
        &self,
        list: &Stored,
        items: Vec<ListItem>,
        round: &mut Round,
        ctx: Option<&CommandContext>,
    ) -> Result<(Vec<ListItem>, Vec<String>)> {
        let media_type = &list.row.media_type;
        let kind = self.kind_of(media_type);
        let primary = kind.primary();
        let now = mediarr_db::now();
        let mut out = Vec::with_capacity(items.len());
        let mut unidentified = Vec::new();
        for mut item in items {
            let mut links = item.identifiers();
            // The year of a music list's entry is its album's, not the artist's.
            let year = if kind == ListKind::Music { None } else { item.year };
            let name = name_key(primary, &item.title, year);
            if item.id_at(primary).is_none() {
                let found = if links.is_empty() {
                    round.id_of(&name)
                } else {
                    links
                        .iter()
                        .find_map(|(scheme, other)| round.id_of(&format!("{primary}|{scheme}:{other}")))
                };
                if let Some(id) = found {
                    set_id(&mut item, primary, &id);
                } else if AnimeIds::concerns(&item)
                    && let Some(anime) = self.anime(list, round).await
                {
                    anime.put_into(&mut item, kind);
                    links = item.identifiers();
                }
            }
            self.shelve(media_type, false, round).await?;
            let present =
                round.shelves.get(media_type).is_some_and(|shelf| same_title(&item.links(), &shelf.ids));
            if item.id_at(primary).is_some() || present {
                out.push(item);
                continue;
            }
            self.shelve(media_type, true, round).await?;
            let shelved = |year: Option<i32>, round: &Round| {
                let shelf = round.shelves.get(media_type)?;
                std::iter::once(&item.title)
                    .chain(&item.names)
                    .find_map(|name| shelf.by_name(name, year, &links, primary))
            };
            if let Some((scheme, id)) = year.and_then(|year| shelved(Some(year), round)) {
                set_id(&mut item, &scheme, &id);
                out.push(item);
                continue;
            }
            let question = question_key(&name, &links);
            let mut asked = round.asked.get(&question).filter(|asked| asked.at + ASK_AGAIN > now).cloned();
            let mut found = None;
            if asked.is_none() && round.lookups < MAX_LOOKUPS && !stopped(ctx) {
                round.lookups += 1;
                match self.find_id(media_type, primary, &item).await {
                    Ok(Answer::Known(id)) => found = Some((primary.to_string(), id)),
                    // Without its other ids an anime is asked for again.
                    Ok(_) if matches!(round.anime, Some(None)) && AnimeIds::concerns(&item) => {}
                    Ok(Answer::Unknown { keyless }) => {
                        let said = Asked { at: now, keyless };
                        round.asked.insert(question, said.clone());
                        asked = Some(said);
                    }
                    Err(error) => {
                        tracing::debug!(title = %item.title, %error, "a title of an import list could not be looked up");
                    }
                }
            }
            if let Some((_, id)) = &found {
                for (scheme, other) in &links {
                    round.known.insert(format!("{primary}|{scheme}:{other}"), id.clone());
                }
                round.learn_name(name, id);
            } else if year.is_none() {
                // Without a year a name can be that of several titles, so the library is only
                // believed after the providers.
                found = shelved(None, round);
            }
            match found {
                Some((scheme, id)) => set_id(&mut item, &scheme, &id),
                None => {
                    // A title with an id that nobody knows is told from those of the library by it.
                    let has_id = links.keys().any(|scheme| CARRIED.contains(&scheme.as_str()));
                    if asked.is_none() || !has_id {
                        unidentified.push(if item.title.is_empty() {
                            links.values().next().cloned().unwrap_or_default()
                        } else {
                            item.title.clone()
                        });
                    }
                    item.asked_at = asked.as_ref().map(|asked| asked.at);
                    item.asked_without = asked.map(|asked| asked.keyless).unwrap_or_default();
                }
            }
            out.push(item);
        }
        Ok((out, unidentified))
    }

    /// The ids of anime, read once a round when a list holds one.
    async fn anime(&self, list: &Stored, round: &mut Round) -> Option<Arc<AnimeIds>> {
        if round.anime.is_none() {
            let cx = self.context(&list.row.name, &list.row.media_type, None, None);
            let read = self.inner.anime.get(&cx).await;
            if let Err(error) = &read {
                tracing::warn!(%error, "the ids of anime could not be read; anime are looked up by name only");
            }
            round.anime = Some(read.ok());
        }
        round.anime.clone().flatten()
    }

    /// The id at `primary` of a list's title, from the providers: by another id they know,
    /// else by its name and year. An error when one that may know it should have answered and
    /// did not; one without a key is not asked at all.
    async fn find_id(&self, media_type: &str, primary: &str, item: &ListItem) -> Result<Answer> {
        let gateway = self
            .inner
            .gateway
            .as_ref()
            .ok_or_else(|| Error::Internal("the metadata gateway is not running".into()))?;
        let mut silent = Silent::default();
        for (scheme, id) in item.identifiers() {
            match gateway.lookup(media_type, &scheme, &id).await {
                Ok((hits, sources)) => {
                    if let Some(found) = hits.iter().find_map(|h| h.ids.get(primary)) {
                        return Ok(Answer::Known(found.clone()));
                    }
                    silent.note(&sources.sources);
                }
                // Nobody finds titles by such an id, or nobody has this one.
                Err(mediarr_metadata::Error::Invalid(_) | mediarr_metadata::Error::NotFound(_)) => {}
                Err(mediarr_metadata::Error::Unavailable { sources, .. }) => silent.note(&sources),
                Err(error) => silent.failed(error.to_string()),
            }
        }
        for name in std::iter::once(&item.title).chain(&item.names).filter(|name| !name.trim().is_empty()) {
            // The year of a music list's entry is its album's, not the artist's.
            let year = if self.kind_of(media_type) == ListKind::Music { None } else { item.year };
            let query = mediarr_metadata::provider::Query {
                term: name.clone(),
                year,
                limit: 5,
                ..Default::default()
            };
            match gateway.search(media_type, &query).await {
                Ok((hits, sources)) => {
                    // A search by title is only trusted when the year agrees, or none was given.
                    let found = hits
                        .into_iter()
                        .filter(|h| year.is_none() || h.year.is_none() || h.year == year)
                        .filter(|h| same_name(&h.title, name))
                        .find_map(|h| h.ids.get(primary).cloned());
                    if let Some(id) = found {
                        return Ok(Answer::Known(id));
                    }
                    silent.note(&sources.sources);
                }
                Err(mediarr_metadata::Error::NotFound(_)) => {}
                Err(mediarr_metadata::Error::Unavailable { sources, .. }) => silent.note(&sources),
                Err(error) => silent.failed(error.to_string()),
            }
        }
        match silent.why {
            Some(why) => Err(Error::fetch(why)),
            None => Ok(Answer::Unknown { keyless: silent.keyless.into_iter().collect() }),
        }
    }

    /// Handles the titles of the library that no list returns. Those of a media type are left
    /// alone unless all that each of its lists holds is known: a title of a list that was not
    /// read, or not read whole, would look abandoned.
    async fn clean(
        &self,
        unread: &HashSet<i64>,
        report: &mut SyncReport,
        ctx: Option<&CommandContext>,
    ) -> Result<()> {
        let level = self.options().list_sync_level;
        if level == CleanLevel::Disabled {
            return Ok(());
        }
        let now = mediarr_db::now();
        let lists: Vec<Stored> = self.stored().await?.into_iter().filter(|l| l.row.enabled).collect();
        let enabled: HashSet<i64> = lists.iter().map(|l| l.row.id).collect();
        let items: Vec<_> =
            self.store().items().await?.into_iter().filter(|i| enabled.contains(&i.list_id)).collect();
        for media_type in lists.iter().map(|l| l.row.media_type.as_str()).collect::<BTreeSet<_>>() {
            let label = self.media_use(media_type).map(|m| m.label.as_str()).unwrap_or(media_type);
            let doubtful = lists
                .iter()
                .filter(|l| l.row.media_type == media_type)
                .find_map(|l| doubt(l, unread, now).map(|why| format!("{}: {why}", l.row.name)));
            if let Some(why) = doubtful {
                let said = format!(
                    "{label} on no list were left alone, because not everything on the lists is known ({why})"
                );
                tracing::info!("{said}");
                report.not_cleaned.push(said);
                continue;
            }
            let mut listed: HashMap<String, HashSet<String>> = HashMap::new();
            // The sets of providers that the titles of the lists have ids at.
            let mut told_by: BTreeSet<BTreeSet<String>> = BTreeSet::new();
            for item in items.iter().filter(|i| i.media_type == media_type) {
                let links = links_of(&item.links);
                told_by.insert(links.keys().filter(|s| CARRIED.contains(&s.as_str())).cloned().collect());
                for (scheme, id) in links {
                    listed.entry(scheme).or_default().insert(id);
                }
            }
            let mut kept: Vec<String> = Vec::new();
            let mut uncompared: Vec<String> = Vec::new();
            for title in self.inner.library.all_titles(media_type).await? {
                if stopped(ctx) {
                    return Ok(());
                }
                if !title.links.keys().any(|k| SCHEMES.contains(&k.as_str())) {
                    continue;
                }
                if same_title(&title.links, &listed) {
                    continue;
                }
                // A title of the lists that has ids only at other providers can be this one, also
                // when their names differ: those can be in two languages.
                let foreign = |schemes: &&BTreeSet<String>| {
                    !schemes.iter().any(|scheme| title.links.contains_key(scheme))
                };
                if let Some(others) = told_by.iter().find(foreign) {
                    let others: Vec<&str> = others.iter().map(|scheme| provider_name(scheme)).collect();
                    uncompared.push(format!("{} (no id at {})", title.name, others.join(" or ")));
                    continue;
                }
                if let Err(error) = self.clean_title(level, &title, report).await {
                    tracing::warn!(title = %title.name, %error, "a title that is on no import list was left as it is");
                    kept.push(format!("{} ({error})", title.name));
                }
            }
            if !kept.is_empty() {
                report.not_cleaned.push(format!(
                    "{} {label} on no list were left as they are: {}",
                    kept.len(),
                    a_few(&kept)
                ));
            }
            if !uncompared.is_empty() {
                let said = format!(
                    "{label}: {} could not be compared with every title on the lists and were left as they are: {}",
                    uncompared.len(),
                    a_few(&uncompared)
                );
                tracing::info!("{said}");
                report.not_cleaned.push(said);
            }
        }
        Ok(())
    }

    /// Does what the level says with a title that is on no list.
    async fn clean_title(&self, level: CleanLevel, title: &Title, report: &mut SyncReport) -> Result<()> {
        match level {
            CleanLevel::Disabled => {}
            CleanLevel::LogOnly => {
                tracing::info!(title = %title.name, "the title is on no import list (clean library: log only)");
            }
            CleanLevel::KeepAndUnmonitor => {
                for version in title.versions.iter().filter(|v| v.monitored) {
                    let change = mediarr_core::media::library::VersionChange {
                        monitored: Some(false),
                        ..Default::default()
                    };
                    self.inner.library.update_version(version.id, change).await?;
                    report.unmonitored += 1;
                }
            }
            CleanLevel::KeepAndTag => {
                let Some(tag) = self.options().list_sync_tag else {
                    tracing::warn!("clean library level is keep and tag, but no tag is chosen");
                    return Ok(());
                };
                if !title.tags.contains(&tag) {
                    let mut tags = title.tags.clone();
                    tags.push(tag);
                    self.inner.library.set_tags(title.id, &tags).await?;
                    report.tagged += 1;
                }
            }
            CleanLevel::RemoveAndKeep | CleanLevel::RemoveAndDelete => {
                self.remove(title.id, level == CleanLevel::RemoveAndDelete).await?;
                report.removed += 1;
            }
        }
        Ok(())
    }

    /// Adds what the lists that add automatically returned.
    async fn add(&self, report: &mut SyncReport, ctx: Option<&CommandContext>) -> Result<()> {
        let lists: Vec<Stored> =
            self.stored().await?.into_iter().filter(|l| l.row.enabled && l.row.enable_auto).collect();
        if lists.is_empty() {
            return Ok(());
        }
        let mut seen: HashSet<String> = HashSet::new();
        let mut in_library: HashMap<String, HashMap<String, HashSet<String>>> = HashMap::new();
        let mut excluded = HashMap::new();
        // The artists looked at for the albums lists name.
        let mut artists: HashMap<i64, TitleDetail> = HashMap::new();
        for list in lists {
            let media_type = list.row.media_type.clone();
            let primary = self.kind_of(&media_type).primary();
            if !in_library.contains_key(&media_type) {
                let mut known = HashMap::new();
                for scheme in SCHEMES {
                    let ids = self.inner.library.links_of(&media_type, scheme).await?.into_keys().collect();
                    known.insert(scheme.to_string(), ids);
                }
                in_library.insert(media_type.clone(), known);
                excluded.insert(media_type.clone(), self.inner.exclusions.set(&media_type).await?);
            }
            let Some(root_folder_id) = list.row.root_folder_id else {
                tracing::warn!(list = %list.row.name, "the import list has no root folder, so nothing is added from it");
                continue;
            };
            let monitored = list.row.monitor != "none";
            // Named albums take the place of the choice, so they are only given to a new
            // artist when the choice is them.
            let only_named = list.row.monitor == "specificAlbum";
            let rows = self.store().items_of(list.row.id).await?;
            let mut albums: HashMap<String, Vec<NamedAlbum>> = HashMap::new();
            for row in &rows {
                let links: BTreeMap<String, String> = links_of(&row.links).into_iter().collect();
                let Some(artist) = links.get(primary) else { continue };
                if excluded[&media_type].contains(&links) {
                    continue;
                }
                let Some(album) = NamedAlbum::of(&links) else { continue };
                let named = albums.entry(artist.clone()).or_default();
                if !named.contains(&album) {
                    named.push(album);
                }
            }
            for row in rows {
                if stopped(ctx) {
                    return Ok(());
                }
                let links: BTreeMap<String, String> = links_of(&row.links).into_iter().collect();
                let Some((source, id)) =
                    [primary, "tmdb", "tvdb", "imdb", "tvmaze"].into_iter().find_map(|scheme| {
                        links.get(scheme).filter(|v| v.as_str() != "0").map(|v| (scheme, v.clone()))
                    })
                else {
                    continue;
                };
                if excluded[&media_type].contains(&links) {
                    continue;
                }
                if same_title(&links, &in_library[&media_type]) {
                    // The artist is there; the album the list names of it may not be wanted yet.
                    if monitored
                        && let (Some(artist), Some(album)) = (links.get(primary), NamedAlbum::of(&links))
                        && let Some(title_id) =
                            self.inner.library.find_by_link(&media_type, primary, artist).await?
                        && let Err(error) = self
                            .want_album(
                                &media_type,
                                title_id,
                                &album,
                                list.row.search_on_add,
                                &excluded[&media_type],
                                &mut artists,
                            )
                            .await
                    {
                        tracing::warn!(artist = %row.title, list = %list.row.name, %error, "an album of an import list could not be monitored");
                    }
                    continue;
                }
                if !seen.insert(key_of(&links, &row.title, row.year)) {
                    continue;
                }
                let request = AddFromSource {
                    media_type: media_type.clone(),
                    source: source.into(),
                    id,
                    root_folder_id,
                    profile_id: list.row.profile_id,
                    monitored,
                    version_data: list.row.version_data.clone(),
                    version_name: None,
                    folder: None,
                    tags: list.tags.clone(),
                    search: monitored && list.row.search_on_add,
                    options: {
                        let mut options = add_options(&list.row.monitor, row.parts.as_ref());
                        if only_named
                            && let Some(named) = links.get(primary).and_then(|a| albums.get(a))
                            && let Some(map) = options.as_object_mut()
                        {
                            let named: Vec<_> = named.iter().map(NamedAlbum::json).collect();
                            map.insert("albumsToMonitor".into(), json!(named));
                        }
                        options
                    },
                };
                match self.inner.library.add_from_source(request).await {
                    Ok(added) => {
                        report.added += 1;
                        // The choice has said what is monitored of the new artist; naming
                        // the same albums again must not add to it.
                        let named = links.get(primary).and_then(|a| albums.get(a)).filter(|_| !only_named);
                        for album in named.into_iter().flatten() {
                            if let Some(found) = album.find(&added.items) {
                                self.store().set_album_asked(found.id).await?;
                            }
                        }
                        if let Some(known) = in_library.get_mut(&media_type) {
                            for (scheme, id) in &links {
                                known.entry(scheme.clone()).or_default().insert(id.clone());
                            }
                        }
                    }
                    Err(error) => {
                        tracing::warn!(title = %row.title, list = %list.row.name, %error, "a title of an import list could not be added");
                    }
                }
            }
        }
        Ok(())
    }
}

/// What a title of a list is added with: the list's monitoring, or the parts the list says
/// are monitored when it says (another Sonarr's seasons, upstream's `MonitorTypes.Skip` with
/// the seasons given).
fn add_options(monitor: &str, parts: Option<&serde_json::Value>) -> serde_json::Value {
    let parts: Vec<(i32, bool)> =
        parts.and_then(|p| serde_json::from_value(p.clone()).ok()).unwrap_or_default();
    if parts.is_empty() {
        return json!({ "monitor": monitor, "addMethod": "importList" });
    }
    let listed: Vec<serde_json::Value> =
        parts.iter().map(|(number, monitored)| json!({ "number": number, "monitored": monitored })).collect();
    json!({ "monitor": "all", "monitoredParts": listed, "addMethod": "importList" })
}

/// The command: reads the lists, all or the one named in `{"listId": 3}`.
#[derive(Debug)]
pub struct SyncCommand(pub ImportLists);

#[async_trait::async_trait]
impl CommandHandler for SyncCommand {
    fn name(&self) -> &'static str {
        COMMAND
    }

    fn label(&self) -> String {
        "Import list sync".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> std::result::Result<Option<String>, String> {
        let only = body.get("listId").and_then(Value::as_i64);
        self.0.sync(only, Some(ctx)).await.map(|r| Some(r.summary())).map_err(|e| e.to_string())
    }
}
