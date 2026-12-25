//! Searching for releases of a title in the library: the indexer query for each kind, the
//! mapping of what the indexers return to the title's items, the decisions, and grabbing the
//! best of them. Upstream's `ReleaseSearchService`, `ParsingService.Map` and
//! `ProcessDownloadDecisions`, shared by every kind. Also the re-search the download service
//! runs after a failed download.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use mediarr_core::commands::CommandContext;
use mediarr_core::entity::title;
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Item, Title, TitleDetail, Version};
use mediarr_core::media_settings::MediaManagementSettings;
use mediarr_core::{Core, Error, Result};
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use mediarr_downloads::Downloads;
use mediarr_downloads::grab::{GrabRequest, GrabResult};
use mediarr_downloads::model::GrabTarget;
use mediarr_indexers::search::{SearchQuery, SearchType};
use mediarr_indexers::service::{IndexerResource, IndexerUse, Indexers, ReleaseResource, SearchMode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;
use utoipa::ToSchema;

use crate::criteria::{Short, read_album, said_short, that_go_on};
use crate::custom_formats::{FileFormats, original_language_of};
use crate::decision::lookups::ReleaseParsing;
use crate::decision::{
    Candidate, CandidateIndexer, Decision, DecisionContext, DecisionSettings, DecisionSource, DecisionTarget,
    MinimumAvailability, MovieAvailability, Rejection, RejectionKind, SearchCriteria, SearchScope,
    SeriesType, TargetItem, downloads, evaluate, prioritize, settled_languages,
};
use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::parser::model::{ParsedAlbum, ParsedRelease};
use crate::parser::{self, clean_title_for};
use crate::pending::{NewPending, Pending, PendingReason, PendingStore, StoredGrab};
use crate::service::Releases;

/// How long releases found by an interactive search can be grabbed by their key.
const CACHE_MINUTES: i64 = 30;
/// Episodes and albums that came out within this many days go to the client's recent priority.
const RECENT_DAYS: i64 = 14;

/// The parser, for the releases the engine knows only by title.
#[derive(Debug, Clone, Copy, Default)]
pub struct TitleParser;

impl ReleaseParsing for TitleParser {
    fn parse(&self, kind: ReleaseKind, title: &str) -> Option<ParsedRelease> {
        let parsed = read_title(kind, title);
        let mapped = match kind {
            ReleaseKind::Movie => parsed.movie.is_some(),
            ReleaseKind::Episode => parsed.episode.is_some(),
            ReleaseKind::Music => parsed.album.is_some(),
        };
        mapped.then_some(parsed)
    }
}

/// What a release's title says. One of a series that states no number is taken as the title of a
/// season, which the media type's planner has to confirm.
fn read_title(kind: ReleaseKind, title: &str) -> ParsedRelease {
    let parsed = parser::parse(kind, title);
    if kind == ReleaseKind::Episode && parsed.episode.is_none() {
        return parser::parse_season_title(title).unwrap_or(parsed);
    }
    parsed
}

/// What a media type adds to finding its releases, for what the pipeline cannot know by
/// itself: the names the release scene gives its titles, how the scene numbers their items,
/// and which searches cover a request (upstream Sonarr's `SceneMappingService`,
/// `ReleaseSearchService` and `ParsingService.GetEpisodes`). Every method may decline, and
/// the pipeline then does what it does for every media type of the kind.
pub trait SearchPlanner: std::fmt::Debug + Send + Sync + 'static {
    /// Names releases of the title go by besides its own and its alternate titles.
    fn release_names(&self, _title: &mediarr_core::media::library::Title) -> Vec<String> {
        Vec::new()
    }

    /// The items a request stands for, in a version: what is asked for broken down into the
    /// items releases hold (a season into its episodes), and for a request of the whole title
    /// the items that are wanted.
    fn expand(&self, _detail: &TitleDetail, _version_id: i64, _asked: &[i64]) -> Option<Vec<i64>> {
        None
    }

    /// What the asked-for items amount to.
    fn scope(&self, _detail: &TitleDetail, _asked: &[i64]) -> Option<SearchScope> {
        None
    }

    /// The indexer searches that cover a request, each sent on its own; the releases they
    /// find are decided on together. The items are given with those that need one most first.
    fn queries(
        &self,
        _detail: &TitleDetail,
        _scope: &SearchScope,
        _asked: &[i64],
        _interactive: bool,
    ) -> Option<Vec<SearchQuery>> {
        None
    }

    /// The items of the title a release holds, with where its numbering came from; an error
    /// saying why it is not of the title.
    #[allow(clippy::type_complexity)]
    fn map_items(
        &self,
        _detail: &TitleDetail,
        _scope: &SearchScope,
        _asked: &[i64],
        _parsed: &ParsedRelease,
        _release: &mediarr_indexers::model::Release,
    ) -> Option<std::result::Result<(Vec<i64>, Option<crate::decision::SceneMappingInfo>), String>> {
        None
    }
}

type Planners = Arc<std::sync::RwLock<HashMap<String, Arc<dyn SearchPlanner>>>>;

/// What to search for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ReleaseSearchRequest)]
pub struct SearchRequest {
    pub title_id: i64,
    /// The version releases are for. Left out, a search that grabs is for every monitored
    /// version, an interactive one for the title's first.
    #[serde(default)]
    pub version_id: Option<i64>,
    /// Episodes or albums of the title; empty searches for the whole title.
    #[serde(default)]
    pub item_ids: Vec<i64>,
    /// Only indexers of this kind are asked: Usenet or torrent. Both when left out.
    #[serde(default)]
    pub protocol: Option<mediarr_indexers::model::Protocol>,
}

/// A release an interactive search found, with what the engine decided about it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SearchedRelease)]
pub struct SearchedRelease {
    /// Grabs this release (POST /release/grab) for the next half hour.
    pub key: String,
    pub approved: bool,
    pub temporarily_rejected: bool,
    pub decision: Decision,
}

/// What an automatic search did.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AutomaticSearchResult)]
pub struct AutomaticSearchResult {
    /// Releases the indexers returned.
    pub found: usize,
    /// Releases the engine approved.
    pub approved: usize,
    /// Titles of the releases sent to a download client.
    pub grabbed: Vec<String>,
    /// Releases that were approved but could not be sent, with why.
    pub failed: Vec<String>,
}

/// A release sent from outside to be decided on and grabbed (upstream's `ReleasePushResource`).
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushedRelease {
    pub title: String,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub magnet_url: Option<String>,
    /// `torrent` or `usenet`. Left out or `unknown`, the links tell it (a magnet link, an info
    /// hash or a `.torrent` file is a torrent, an `.nzb` file usenet); when they do not, the
    /// release is refused.
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub guid: Option<String>,
    #[serde(default)]
    pub info_hash: Option<String>,
    #[serde(default)]
    pub info_url: Option<String>,
    #[serde(default)]
    pub size: Option<i64>,
    #[serde(default)]
    pub publish_date: Option<DateTime<Utc>>,
    #[serde(default)]
    pub seeders: Option<i32>,
    #[serde(default)]
    pub leechers: Option<i32>,
    /// The name of one of Mediarr's indexers, when it came from one.
    #[serde(default)]
    pub indexer: Option<String>,
    #[serde(default)]
    pub indexer_id: Option<i64>,
    #[serde(default)]
    pub imdb_id: Option<i64>,
    #[serde(default)]
    pub tmdb_id: Option<i64>,
    #[serde(default)]
    pub tvdb_id: Option<i64>,
    /// The media type it is for; every media type is tried when left out.
    #[serde(default)]
    pub media_type: Option<String>,
}

/// What became of a pushed release.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushResult {
    pub media_type: String,
    /// The title of the library it is of, when it is of one.
    pub title_id: Option<i64>,
    pub title_name: Option<String>,
    pub approved: bool,
    pub grabbed: bool,
    /// Why it was not taken.
    pub rejections: Vec<String>,
}

/// What an RSS sync did.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RssSyncResult)]
pub struct RssSyncResult {
    /// Releases the indexers listed.
    pub found: usize,
    /// Releases that are of a title of the library.
    pub mapped: usize,
    pub approved: usize,
    pub grabbed: Vec<String>,
    pub failed: Vec<String>,
    /// Whether it was asked to stop before it had looked at all of them.
    #[serde(skip)]
    pub stopped: bool,
}

/// The files of a version as the engine reads them, with the custom formats they match as the
/// formats are now, and for music the albums they are of.
pub async fn existing_files(
    core: &Core,
    kind: ReleaseKind,
    version_id: i64,
) -> Result<Vec<crate::decision::ExistingFile>> {
    let (title, _) = core.library().version(version_id).await?;
    let detail = core.library().get_title(title.id).await?;
    let formats = FileFormats::load(core, &title.media_type).await?;
    let files = core.files().of_version(version_id).await?;
    files_with_formats(kind, &detail, files, formats).await
}

/// The album each album, release and track of an artist belongs to. Files are recorded for
/// tracks, releases are decided on for albums.
fn album_of_each(items: &[Item]) -> HashMap<i64, i64> {
    let albums: HashSet<i64> = items.iter().filter(|i| i.kind == "album").map(|i| i.id).collect();
    let parents: HashMap<i64, i64> = items.iter().filter_map(|i| Some((i.id, i.parent_id?))).collect();
    items
        .iter()
        .filter_map(|item| {
            // A track is of a release, and that of an album.
            let mut up = std::iter::successors(Some(item.id), |id| parents.get(id).copied()).take(3);
            Some((item.id, up.find(|id| albums.contains(id))?))
        })
        .collect()
}

async fn files_with_formats(
    kind: ReleaseKind,
    detail: &TitleDetail,
    mut files: Vec<MediaFile>,
    formats: FileFormats,
) -> Result<Vec<crate::decision::ExistingFile>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    if kind == ReleaseKind::Music {
        let albums = album_of_each(&detail.items);
        for file in &mut files {
            let of: BTreeSet<i64> = file.item_ids.iter().filter_map(|id| albums.get(id).copied()).collect();
            file.item_ids = of.into_iter().collect();
        }
    }
    let title = detail.title.clone();
    let original = original_language_of(&title);
    // A series can have thousands of files, and the patterns of every format run on each.
    tokio::task::spawn_blocking(move || {
        files
            .into_iter()
            .map(|f| {
                let named = f.languages.iter().filter_map(|l| Language::by_name(l)).collect();
                crate::decision::ExistingFile {
                    formats: formats.ids(&f, &title),
                    id: f.id,
                    item_ids: f.item_ids,
                    quality: serde_json::from_value::<crate::quality::StoredQuality>(f.quality)
                        .map(|q| q.resolve(kind))
                        .unwrap_or_else(|_| crate::quality::QualityModel::unknown(kind)),
                    languages: settled_languages(named, original),
                    release_group: f.release_group,
                    date_added: f.added_at,
                    path: Some(f.path),
                }
            })
            .collect()
    })
    .await
    .map_err(|e| Error::Internal(format!("the custom formats of the files could not be worked out: {e}")))
}

/// Every name releases of a title may carry, the way the parser compares names.
#[derive(Debug, Default)]
struct TitleNames {
    /// What it is called here, at its source and in its original language.
    own: Vec<String>,
    /// Its alternate and translated names, and those its media type adds.
    other: Vec<String>,
}

impl TitleNames {
    fn new(kind: ReleaseKind, own: &[&str], other: &[Cow<'_, str>]) -> Self {
        let mut seen = HashSet::new();
        let mut clean = |name: &str| {
            Some(clean_title_for(kind, name)).filter(|n| !n.is_empty() && seen.insert(n.clone()))
        };
        Self {
            own: own.iter().filter_map(|n| clean(n)).collect(),
            other: other.iter().filter_map(|n| clean(n)).collect(),
        }
    }

    fn has(&self, kind: ReleaseKind, name: &str) -> bool {
        let name = clean_title_for(kind, name);
        self.own.contains(&name) || self.other.contains(&name)
    }

    fn shares_one_with(&self, title: &Self) -> bool {
        self.own.iter().chain(&self.other).any(|name| title.own.contains(name) || title.other.contains(name))
    }
}

/// The year and the names of another film with a name of the one that is looked at.
type Namesake = (i32, Arc<TitleNames>);

/// The names of titles already looked at. A film has a name in dozens of languages, and making
/// them comparable takes seconds for a large library, which every pushed release would wait for.
#[derive(Debug, Default)]
struct KnownNames(Mutex<HashMap<i64, (u64, Arc<TitleNames>)>>);

impl KnownNames {
    fn of(&self, kind: ReleaseKind, title: &Title, planner: Option<&dyn SearchPlanner>) -> Arc<TitleNames> {
        let text = |key: &str| title.data.get(key).and_then(Value::as_str);
        let listed = |key: &str| {
            let list = title.data.get(key).and_then(Value::as_array);
            list.into_iter()
                .flatten()
                .filter_map(|n| n.as_str().or_else(|| n.get("title").and_then(Value::as_str)))
        };
        let mut own = vec![title.name.as_str()];
        // Where the information is shown in another language, the name is a translated one.
        own.extend(["providerTitle", "originalTitle"].into_iter().filter_map(text));
        let mut other: Vec<Cow<'_, str>> =
            listed("alternateTitles").chain(listed("translations")).map(Cow::Borrowed).collect();
        if let Some(planner) = planner {
            other.extend(planner.release_names(title).into_iter().map(Cow::Owned));
        }
        let mut hasher = DefaultHasher::new();
        (kind, &own, &other).hash(&mut hasher);
        let state = hasher.finish();
        let known = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, names)) = known().get(&title.id).filter(|(of, _)| *of == state) {
            return names.clone();
        }
        let names = Arc::new(TitleNames::new(kind, &own, &other));
        known().insert(title.id, (state, names.clone()));
        names
    }
}

/// A title that goes by a name.
#[derive(Debug)]
struct Named {
    title_id: i64,
    year: Option<i32>,
    /// It is one of the title's own names.
    own: bool,
}

/// The titles of a media type by their ids at the sources and their cleaned names, to tell
/// which title a release from a feed is of.
struct TitleIndex {
    by_name: HashMap<String, Vec<Named>>,
    by_tmdb: HashMap<i64, i64>,
    by_imdb: HashMap<i64, i64>,
    by_tvdb: HashMap<i64, i64>,
    /// The year and name of each title, to check an id an indexer gave against.
    years: HashMap<i64, (Option<i32>, String)>,
}

/// Which years count when a title is looked for by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Years {
    /// The one the release names.
    Same,
    /// That one, or else the one before or after it: a release can go by the year of a festival
    /// or of another country.
    Near,
}

/// What `work` gives, or nothing when the command is asked to stop first; `work` is then dropped.
async fn unless_cancelled<T>(ctx: &CommandContext, work: impl Future<Output = T>) -> Option<T> {
    tokio::select! {
        done = work => Some(done),
        () = ctx.cancelled() => None,
    }
}

/// Whether the year a release names can be that of a film: a year apart at most, or a number
/// that is part of the film's name. Either one may be unknown.
fn year_fits(release: Option<i32>, film: Option<i32>, name: &str) -> bool {
    match (release, film) {
        (Some(a), Some(b)) if a > 0 => (a - b).abs() <= 1 || name.contains(&a.to_string()),
        _ => true,
    }
}

impl TitleIndex {
    fn new(
        kind: ReleaseKind,
        titles: &[Title],
        planner: Option<&dyn SearchPlanner>,
        known: &KnownNames,
    ) -> Self {
        let mut index = Self {
            by_name: HashMap::new(),
            by_tmdb: HashMap::new(),
            by_imdb: HashMap::new(),
            by_tvdb: HashMap::new(),
            years: HashMap::new(),
        };
        let imdb_number = |s: &str| s.trim().trim_start_matches("tt").parse::<i64>().ok().filter(|n| *n > 0);
        for title in titles {
            index.years.insert(title.id, (title.year, title.name.clone()));
            let names = known.of(kind, title, planner);
            for (names, own) in [(&names.own, true), (&names.other, false)] {
                for name in names {
                    index.by_name.entry(name.clone()).or_default().push(Named {
                        title_id: title.id,
                        year: title.year,
                        own,
                    });
                }
            }
            let link = |source: &str| title.links.get(source).cloned();
            if let Some(tmdb) =
                link("tmdb").and_then(|v| v.parse().ok()).or_else(|| number(&title.data, "tmdbId"))
            {
                index.by_tmdb.insert(tmdb, title.id);
            }
            if let Some(imdb) =
                link("imdb").or_else(|| text(&title.data, "imdbId")).and_then(|v| imdb_number(&v))
            {
                index.by_imdb.insert(imdb, title.id);
            }
            if let Some(tvdb) =
                link("tvdb").and_then(|v| v.parse().ok()).or_else(|| number(&title.data, "tvdbId"))
            {
                index.by_tvdb.insert(tvdb, title.id);
            }
        }
        index
    }

    /// The title of one of the names. Two films of one name can be of neighbouring years, so a
    /// title from a year apart counts only when none is from the very year, and with
    /// [`Years::Same`] not at all.
    fn by_names(&self, kind: ReleaseKind, names: &[String], year: Option<i32>, years: Years) -> Option<i64> {
        let year = year.filter(|y| *y > 0);
        let same = self.by_names_of(kind, names, |of| year.is_none() || of == year);
        if same.is_some() || years == Years::Same {
            return same;
        }
        self.by_names_of(kind, names, |of| of.zip(year).is_none_or(|(a, b)| (a - b).abs() <= 1))
    }

    /// The one title of one of the names whose year `fits`.
    fn by_names_of(
        &self,
        kind: ReleaseKind,
        names: &[String],
        fits: impl Fn(Option<i32>) -> bool,
    ) -> Option<i64> {
        for name in names {
            let Some(found) = self.by_name.get(&clean_title_for(kind, name)) else { continue };
            let fitting = |own: bool| -> Vec<i64> {
                found
                    .iter()
                    .filter(|named| named.own == own && fits(named.year))
                    .map(|named| named.title_id)
                    .collect()
            };
            // What a title is called counts before what another one is called elsewhere.
            let mut titles = fitting(true);
            if titles.is_empty() {
                titles = fitting(false);
            }
            if let [id] = titles.as_slice() {
                return Some(*id);
            }
        }
        None
    }

    fn find(
        &self,
        kind: ReleaseKind,
        parsed: &ParsedRelease,
        resource: &ReleaseResource,
        years: Years,
    ) -> Option<i64> {
        let release = &resource.release;
        match kind {
            ReleaseKind::Movie => {
                let movie = parsed.movie.as_ref();
                let year = movie.and_then(|m| m.year).filter(|y| *y > 0);
                let tmdb = self.by_tmdb.get(&release.tmdb_id).filter(|_| release.tmdb_id > 0);
                let imdb = self.by_imdb.get(&release.imdb_id).filter(|_| release.imdb_id > 0);
                // Indexers often give a sequel or a remake the first film's id, so the year has
                // to fit as well.
                let by_id = [tmdb, imdb].into_iter().flatten().find_map(|id| {
                    self.years
                        .get(id)
                        .filter(|(of, name)| year_fits(year, *of, name))
                        .map(|(of, _)| (*id, *of))
                });
                match by_id {
                    // The id can be that of another film of the name, from a year apart.
                    Some((id, of)) if year.is_some() && of != year => {
                        self.by_names_of(kind, &movie?.titles, |of| of == year).or(Some(id))
                    }
                    Some((id, _)) => Some(id),
                    None => self.by_names(kind, &movie?.titles, year, years),
                }
            }
            ReleaseKind::Episode => {
                if let Some(id) = self.by_tvdb.get(&release.tvdb_id).filter(|_| release.tvdb_id > 0) {
                    return Some(*id);
                }
                let episode = parsed.episode.as_ref()?;
                let info = &episode.series_title_info;
                // A name such as "Serie / Series" holds several, and a year after the name may
                // be no part of it (upstream's `ParsingService.GetSeries`).
                let names: Vec<String> =
                    std::iter::once(&episode.series_title).chain(&info.all_titles).cloned().collect();
                self.by_names(kind, &names, None, years).or_else(|| {
                    let year = Some(info.year?);
                    self.by_names(kind, std::slice::from_ref(&info.title_without_year), year, years)
                })
            }
            ReleaseKind::Music => {
                let album = parsed.album.as_ref()?;
                self.by_names(kind, std::slice::from_ref(&album.artist_name), None, years)
            }
        }
    }
}

/// What the name of a release says of it.
#[derive(Debug, Clone)]
pub struct NamedRelease {
    /// The title of the library it is of.
    pub title: TitleDetail,
    pub quality: crate::quality::QualityModel,
    /// The episodes or albums it holds, none for a film; or why it cannot be said for certain
    /// what it is.
    pub items: std::result::Result<Vec<i64>, String>,
}

/// A release found by a search, kept so a person can grab it.
#[derive(Debug, Clone)]
struct Cached {
    candidate: Candidate,
    source: DecisionSource,
    target: GrabTarget,
    found_at: DateTime<Utc>,
}

/// What a search of the indexers came back with.
struct Searched {
    /// The decisions for each version, best first.
    decided: Vec<(DecisionContext, Vec<Decision>)>,
    /// Releases the indexers returned.
    found: usize,
}

/// Searches for releases of library titles and grabs them.
#[derive(Debug, Clone)]
pub struct ReleaseSearch {
    core: Core,
    releases: Arc<Releases>,
    uses: Arc<HashMap<String, IndexerUse>>,
    cache: Arc<Mutex<HashMap<String, Cached>>>,
    names: Arc<KnownNames>,
    planners: Planners,
    pending: PendingStore,
}

impl ReleaseSearch {
    pub fn new(core: Core, releases: Arc<Releases>, uses: HashMap<String, IndexerUse>) -> Self {
        Self {
            pending: PendingStore::new(core.db().clone()),
            core,
            releases,
            uses: Arc::new(uses),
            cache: Arc::new(Mutex::new(HashMap::new())),
            names: Arc::default(),
            planners: Planners::default(),
        }
    }

    pub fn releases(&self) -> &Arc<Releases> {
        &self.releases
    }

    /// The releases that wait to be grabbed.
    pub fn pending(&self) -> &PendingStore {
        &self.pending
    }

    /// Lets a media type take part in finding its releases.
    pub fn set_planner(&self, media_type: &str, planner: Arc<dyn SearchPlanner>) {
        self.planners.write().unwrap_or_else(|e| e.into_inner()).insert(media_type.to_string(), planner);
    }

    fn planner(&self, media_type: &str) -> Option<Arc<dyn SearchPlanner>> {
        self.planners.read().unwrap_or_else(|e| e.into_inner()).get(media_type).cloned()
    }

    /// The titles of a media type, to find the ones releases are of.
    async fn title_index(&self, kind: ReleaseKind, media_type: &str) -> Result<TitleIndex> {
        let titles = self.core.library().all_titles(media_type).await?;
        let (planner, names) = (self.planner(media_type), self.names.clone());
        tokio::task::spawn_blocking(move || TitleIndex::new(kind, &titles, planner.as_deref(), &names))
            .await
            .map_err(|e| Error::Internal(format!("the names of the titles could not be read: {e}")))
    }

    /// What a release is that is known by its name only, such as a download somebody added to
    /// a download client; `None` when it is of no title of the media type.
    pub async fn read_name(&self, media_type: &str, name: &str) -> Result<Option<NamedRelease>> {
        let kind = self.releases.kind_of(media_type)?;
        let mut parsed = read_title(kind, name);
        let resource = ReleaseResource {
            release: mediarr_indexers::model::Release { title: Some(name.to_string()), ..Default::default() },
            indexer_id: 0,
            indexer: String::new(),
            protocol: mediarr_indexers::model::Protocol::Torrent,
            privacy: mediarr_indexers::model::Privacy::Public,
            indexer_priority: 0,
            age: 0,
            age_hours: 0.0,
            leechers: None,
            proxied_download_url: None,
            file_name: name.to_string(),
        };
        let index = self.title_index(kind, media_type).await?;
        // Nobody chose the title here. Taken for one from the year before or after, another
        // film or series of that name would replace the files of the right one.
        let same = index.find(kind, &parsed, &resource, Years::Same);
        let Some(title_id) = same.or_else(|| index.find(kind, &parsed, &resource, Years::Near)) else {
            return Ok(None);
        };
        let title = self.core.library().get_title(title_id).await?;
        if same.is_none() {
            let items = Err(of_another_year(&title.title, &parsed));
            return Ok(Some(NamedRelease { title, quality: parsed.quality, items }));
        }
        let planner = self.planner(media_type);
        let names = self.names.of(kind, &title.title, planner.as_deref());
        if let Some(again) = read_again(kind, &title, &names, &parsed) {
            parsed = again;
        }
        let quality = parsed.quality;
        let whole = SearchScope::Title;
        let planned = planner.and_then(|p| p.map_items(&title, &whole, &[], &parsed, &resource.release));
        let items = match (planned, title.title.versions.first()) {
            (Some(mapped), _) => mapped.map(|(items, _)| items),
            (None, Some(version)) => {
                let target = target_of(kind, &title, version, Vec::new(), &HashSet::new());
                map_items(kind, &title, &target, &names, &whole, &[], &parsed, &resource)
            }
            (None, None) => Err(format!("{} has no version", title.title.name)),
        };
        // A name without any number that is not the title of a season says nothing.
        if items.is_err() && parsed.episode.as_ref().is_some_and(|e| e.is_season_title) {
            return Ok(None);
        }
        Ok(Some(NamedRelease { title, quality, items }))
    }

    /// The media types that search indexers for releases.
    pub fn media_types(&self) -> Vec<String> {
        let mut out: Vec<String> = self.uses.keys().cloned().collect();
        out.sort();
        out
    }

    fn indexers(&self) -> Result<Arc<Indexers>> {
        self.core
            .service::<Indexers>()
            .ok_or_else(|| Error::Internal("the indexer service is not running".into()))
    }

    fn downloads(&self) -> Result<Arc<Downloads>> {
        self.core
            .service::<Downloads>()
            .ok_or_else(|| Error::Internal("the download service is not running".into()))
    }

    /// Searches the indexers and decides on every release; best first.
    pub async fn interactive(&self, request: &SearchRequest) -> Result<Vec<SearchedRelease>> {
        let source = DecisionSource::InteractiveSearch;
        let detail = self.core.library().get_title(request.title_id).await?;
        let version = pick_version(&detail, request.version_id)?;
        let searched = self.search(request, &detail, &[version], source, true, &|| false).await?;
        let Some((ctx, decisions)) = searched.and_then(|mut s| s.decided.pop()) else {
            return Ok(Vec::new());
        };
        let indexers = self.indexers()?;
        let now = Utc::now();
        let mut out = Vec::with_capacity(decisions.len());
        let mut cache =
            self.cache.lock().map_err(|_| Error::Internal("the release cache is poisoned".into()))?;
        cache.retain(|_, c| now - c.found_at < Duration::minutes(CACHE_MINUTES));
        for mut decision in decisions {
            let target = grab_target(&ctx, decision.candidate.item_ids.clone());
            // What is shown names the release without the indexer's key or passkey, which its
            // addresses and its id can hold; the grab is made with what the indexer said.
            let candidate = decision.candidate.clone();
            indexers.conceal(candidate.indexer.id, &mut decision.candidate.release);
            let key = cache_key(&decision.candidate, &target);
            cache.insert(key.clone(), Cached { candidate, source, target, found_at: now });
            out.push(SearchedRelease {
                key,
                approved: decision.approved(),
                temporarily_rejected: decision.temporarily_rejected(),
                decision,
            });
        }
        Ok(out)
    }

    /// Sends a release an interactive search found to a download client, whatever the engine
    /// decided about it: the person chose it.
    pub async fn grab(&self, key: &str) -> std::result::Result<GrabResult, mediarr_downloads::Error> {
        let cached = {
            let cache =
                self.cache.lock().map_err(|_| Error::Internal("the release cache is poisoned".into()))?;
            cache.get(key).cloned()
        };
        let Some(cached) = cached.filter(|c| Utc::now() - c.found_at < Duration::minutes(CACHE_MINUTES))
        else {
            return Err(mediarr_downloads::Error::NotFound(
                "that release (search again: found releases can be grabbed for half an hour)".into(),
            ));
        };
        let request = GrabRequest {
            release: downloads::grab_release(&cached.candidate, cached.source),
            target: cached.target,
            download_client_id: None,
        };
        self.downloads()?.grab(request).await
    }

    /// Searches, then grabs the best approved release of each part of what was asked for.
    pub async fn automatic(
        &self,
        request: &SearchRequest,
        source: DecisionSource,
    ) -> Result<AutomaticSearchResult> {
        Ok(self.automatic_until(request, source, &|| false).await?.unwrap_or_default())
    }

    /// As [`Self::automatic`], for a command that can be cancelled: `stop` is asked before each
    /// request to the indexers, of which a long season takes dozens. Gives `None` when it said
    /// yes; nothing was grabbed then, as what was found so far is not the whole choice.
    pub async fn automatic_until(
        &self,
        request: &SearchRequest,
        source: DecisionSource,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<AutomaticSearchResult>> {
        let detail = self.core.library().get_title(request.title_id).await?;
        let versions = versions_to_grab(&detail, request)?;
        let searched = self.search(request, &detail, &versions, source, false, stop).await?;
        let Some(Searched { decided, found }) = searched else { return Ok(None) };
        let mut result = AutomaticSearchResult { found, ..Default::default() };
        for (ctx, decisions) in decided {
            self.grab_best(&ctx, &decisions, source, &mut result).await?;
        }
        Ok(Some(result))
    }

    /// Grabs the best approved release of each part of what the decisions are about, once,
    /// and keeps waiting those held back for now or that no download client could take
    /// (upstream's `ProcessDecisions`).
    async fn grab_best(
        &self,
        ctx: &DecisionContext,
        decisions: &[Decision],
        source: DecisionSource,
        result: &mut AutomaticSearchResult,
    ) -> Result<()> {
        let downloads = self.downloads()?;
        let covered =
            |set: &BTreeSet<i64>, whole: bool, items: &[i64]| whole || items.iter().any(|i| set.contains(i));
        let mut taken: BTreeSet<i64> = BTreeSet::new();
        let mut whole_taken = false;
        let mut waiting: BTreeSet<i64> = BTreeSet::new();
        let mut whole_waiting = false;
        let mut failed_protocols: Vec<mediarr_indexers::model::Protocol> = Vec::new();
        let mut keep: Vec<NewPending> = Vec::new();
        let mut grabbed: Vec<(Vec<i64>, i32)> = Vec::new();
        let mut gone: Vec<&Candidate> = Vec::new();
        let mut privacy: Option<HashMap<i64, mediarr_indexers::model::Privacy>> = None;
        for decision in decisions.iter().filter(|d| d.approved() || d.temporarily_rejected()) {
            let candidate = &decision.candidate;
            let items = &candidate.item_ids;
            if covered(&taken, whole_taken, items) {
                continue;
            }
            let target = grab_target(ctx, items.clone());
            let release = downloads::grab_release(candidate, source);
            let reason = if decision.temporarily_rejected() {
                Some(PendingReason::Delay)
            } else {
                result.approved += 1;
                failed_protocols
                    .contains(&candidate.protocol)
                    .then_some(PendingReason::DownloadClientUnavailable)
            };
            let reason = match reason {
                Some(reason) => Some(reason),
                None => {
                    let Some(_sending) = self.pending.claim(
                        ctx.target.title_id,
                        ctx.target.version_id.unwrap_or_default(),
                        candidate.title(),
                        &candidate.indexer.name,
                    ) else {
                        // It is being grabbed from the queue: what it holds is taken.
                        whole_taken |= items.is_empty();
                        taken.extend(items.iter().copied());
                        continue;
                    };
                    let request = GrabRequest {
                        release: release.clone(),
                        target: target.clone(),
                        download_client_id: None,
                    };
                    match downloads.grab(request).await {
                        Ok(_) => {
                            result.grabbed.push(candidate.title().to_string());
                            if items.is_empty() {
                                whole_taken = true;
                            }
                            taken.extend(items.iter().copied());
                            grabbed.push((items.clone(), candidate.parsed.quality.quality.id));
                            None
                        }
                        Err(
                            e @ (mediarr_downloads::Error::Unreachable { .. }
                            | mediarr_downloads::Error::Authentication { .. }
                            | mediarr_downloads::Error::NoClient(_)),
                        ) => {
                            tracing::debug!(release = %candidate.title(), error = %e, "no download client took a release; it waits for the next RSS sync");
                            result.failed.push(format!("{}: {e}", candidate.title()));
                            failed_protocols.push(candidate.protocol);
                            Some(PendingReason::DownloadClientUnavailable)
                        }
                        Err(e) => {
                            tracing::warn!(release = %candidate.title(), error = %e, "a found release could not be grabbed");
                            result.failed.push(format!("{}: {e}", candidate.title()));
                            if gone_for_good(&e) {
                                gone.push(candidate);
                                None
                            } else {
                                // One that waits already waits for this now, not for its delay:
                                // the queue says so, and it is not tried for ever.
                                self.already_waits(ctx, candidate)
                                    .await
                                    .then_some(PendingReason::DownloadClientUnavailable)
                            }
                        }
                    }
                }
            };
            let Some(reason) = reason else { continue };
            // Behind one grabbed or kept waiting for the same thing, it is kept in reserve.
            let reason = if covered(&taken, whole_taken, items) || covered(&waiting, whole_waiting, items) {
                PendingReason::Fallback
            } else {
                reason
            };
            if items.is_empty() {
                whole_waiting = true;
            }
            waiting.extend(items.iter().copied());
            let privacy = match &mut privacy {
                Some(known) => known,
                None => privacy.insert(match self.indexers() {
                    Ok(indexers) => indexers.list().await?.into_iter().map(|i| (i.id, i.privacy)).collect(),
                    Err(_) => HashMap::new(),
                }),
            };
            keep.push(NewPending {
                media_type: ctx.media_type.clone(),
                title_id: ctx.target.title_id,
                version_id: ctx.target.version_id.unwrap_or_default(),
                item_ids: items.clone(),
                resource: resource_of(candidate, privacy, ctx.now),
                grab: StoredGrab { release, target },
                reason,
            });
        }
        self.settle_pending(ctx, decisions, source, &grabbed, &gone, keep).await;
        Ok(())
    }

    /// Whether a release is among those that wait for the version.
    async fn already_waits(&self, ctx: &DecisionContext, candidate: &Candidate) -> bool {
        let waiting = self.pending.for_title(ctx.target.title_id).await.unwrap_or_default();
        waiting.iter().any(|p| {
            Some(p.version_id) == ctx.target.version_id
                && p.is_of(&candidate.indexer.name, &candidate.release)
        })
    }

    /// After decisions were acted on: drops the waiting releases of what was grabbed that are
    /// no better than it, those that cannot be had any more, and, after an RSS sync, those now
    /// refused for good; then keeps the new ones waiting (upstream's `RemoveGrabbed`,
    /// `RemoveRejected` and `AddMany`).
    async fn settle_pending(
        &self,
        ctx: &DecisionContext,
        decisions: &[Decision],
        source: DecisionSource,
        grabbed: &[(Vec<i64>, i32)],
        gone: &[&Candidate],
        keep: Vec<NewPending>,
    ) {
        let waiting = match self.pending.for_title(ctx.target.title_id).await {
            Ok(waiting) => waiting,
            Err(error) => {
                tracing::warn!(%error, "the waiting releases could not be read");
                return;
            }
        };
        let version_id = ctx.target.version_id.unwrap_or_default();
        let mut drop: Vec<i64> = Vec::new();
        for pending in waiting.iter().filter(|p| p.version_id == version_id) {
            let quality = parser::parse(ctx.kind, &pending.title).quality.quality.id;
            let replaced = grabbed.iter().any(|(items, grabbed_quality)| {
                (items.is_empty()
                    || (!pending.item_ids.is_empty() && pending.item_ids.iter().all(|i| items.contains(i))))
                    && ctx.profile.compare_qualities(*grabbed_quality, quality, false).is_ge()
            });
            let is = |candidate: &Candidate| pending.is_of(&candidate.indexer.name, &candidate.release);
            let refused = gone.iter().any(|c| is(c))
                || source == DecisionSource::Rss
                    && decisions.iter().any(|d| d.permanently_rejected() && is(&d.candidate));
            if replaced || refused {
                drop.push(pending.id);
            }
        }
        if let Err(error) = self.pending.delete(drop).await {
            tracing::warn!(%error, "waiting releases could not be dropped");
        }
        if let Err(error) = self.pending.add_many(keep).await {
            tracing::warn!(%error, "releases could not be kept waiting");
        }
    }

    /// Reads the newest releases of every indexer for every media type that searches them,
    /// and grabs those the library wants (upstream's `RssSyncService`).
    ///
    /// Asked to stop through `ctx`, it does so while the indexers are asked and between two
    /// titles: what was sent to a download client is recorded, and the rest is looked at by the
    /// next check.
    pub async fn rss_sync(&self, ctx: &CommandContext) -> Result<RssSyncResult> {
        let indexers = self.indexers()?;
        let mut total = RssSyncResult::default();
        let mut media: Vec<(&String, &IndexerUse)> = self.uses.iter().collect();
        media.sort_by(|a, b| a.0.cmp(b.0));
        'media: for (media_type, usage) in media {
            let kind = self.releases.kind_of(media_type)?;
            let query = SearchQuery {
                kind: match kind {
                    ReleaseKind::Movie => SearchType::Movie,
                    ReleaseKind::Episode => SearchType::Tv,
                    ReleaseKind::Music => SearchType::Music,
                },
                ..Default::default()
            };
            let search = indexers.search_for(usage, query, SearchMode::Rss, "rss");
            let Some(results) = unless_cancelled(ctx, search).await.transpose()? else {
                total.stopped = true;
                break;
            };
            total.found += results.releases.len();
            let known: HashMap<i64, IndexerResource> =
                indexers.for_use(usage).await?.into_iter().map(|i| (i.id, i)).collect();
            let minimums = app_minimum_seeders(&indexers).await?;
            let planner = self.planner(media_type);
            // The first check after a start reads the names of the whole library.
            let index = self.title_index(kind, media_type);
            let Some(index) = unless_cancelled(ctx, index).await.transpose()? else {
                total.stopped = true;
                break;
            };
            // With each release, the versions it is decided on for: all of them when the feed
            // lists it (`None`), else those it waits for.
            type Listed = (ReleaseResource, ParsedRelease, Option<Vec<i64>>);
            let mut by_title: HashMap<i64, Vec<Listed>> = HashMap::new();
            for resource in results.releases {
                let name = resource.release.title.clone().unwrap_or_default();
                let parsed = read_title(kind, &name);
                if let Some(title_id) = index.find(kind, &parsed, &resource, Years::Near) {
                    by_title.entry(title_id).or_default().push((resource, parsed, None));
                }
            }
            // The releases that wait are decided on again with what the feeds brought.
            let now = Utc::now();
            let waiting = self.pending.all(Some(media_type)).await?;
            for pending in &waiting {
                let Some(resource) = pending.fresh_resource(now) else { continue };
                let pool = by_title.entry(pending.title_id).or_default();
                match pool.iter_mut().find(|(r, ..)| pending.is_release(pending.title_id, r)) {
                    Some((.., Some(versions))) => versions.push(pending.version_id),
                    Some(_) => {}
                    None => pool.push((
                        resource,
                        read_title(kind, &pending.title),
                        Some(vec![pending.version_id]),
                    )),
                }
            }
            for (title_id, releases) in by_title {
                if ctx.is_cancelled() {
                    total.stopped = true;
                    break 'media;
                }
                total.mapped += releases.len();
                let detail = match self.core.library().get_title(title_id).await {
                    Ok(detail) => detail,
                    Err(error) => {
                        tracing::debug!(title_id, %error, "a title RSS releases were mapped to is gone");
                        continue;
                    }
                };
                let names = self.names.of(kind, &detail.title, planner.as_deref());
                let releases: Vec<_> = releases
                    .into_iter()
                    .map(|(resource, parsed, waits_for)| {
                        let again = read_again(kind, &detail, &names, &parsed);
                        (resource, again.unwrap_or(parsed), waits_for)
                    })
                    .collect();
                // What waits for a version that is not monitored (any more), or is no longer
                // of anything in the title, is never decided on again: it would stay in the
                // queue for good.
                let versions = &detail.title.versions;
                let mut stranded: Vec<i64> = waiting
                    .iter()
                    .filter(|p| p.title_id == title_id)
                    .filter(|p| {
                        !versions.iter().any(|v| v.id == p.version_id && (v.monitored || p.asked_for()))
                    })
                    .map(|p| p.id)
                    .collect();
                for version in versions {
                    let asked: Vec<&Pending> = waiting
                        .iter()
                        .filter(|p| p.title_id == title_id && p.version_id == version.id && p.asked_for())
                        .collect();
                    if !version.monitored && asked.is_empty() {
                        continue;
                    }
                    let ctx = match self.context(kind, &detail, version, DecisionSource::Rss, None).await {
                        Ok(ctx) => ctx,
                        Err(error) => {
                            total.failed.push(format!("{}: {error}", detail.title.name));
                            continue;
                        }
                    };
                    let mut candidates = Vec::new();
                    let mut asked_for = Vec::new();
                    for (resource, parsed, waits_for) in &releases {
                        if waits_for.as_ref().is_some_and(|versions| !versions.contains(&version.id)) {
                            continue;
                        }
                        let by_a_person = asked.iter().any(|p| p.is_release(title_id, resource));
                        if !version.monitored && !by_a_person {
                            continue;
                        }
                        let mapped = match planner.as_ref().and_then(|p| {
                            p.map_items(&detail, &SearchScope::Title, &[], parsed, &resource.release)
                        }) {
                            Some(mapped) => mapped,
                            None => map_items(
                                kind,
                                &detail,
                                &ctx.target,
                                &names,
                                &SearchScope::Title,
                                &[],
                                parsed,
                                resource,
                            )
                            .map(|items| (items, None)),
                        };
                        let Ok((items, scene_mapping)) = mapped.or_else(|reason| {
                            // A search that knew the artist and albums may have read a music
                            // release that waits, which its name alone does not tell.
                            waiting
                                .iter()
                                .find(|p| p.is_release(title_id, resource) && !p.item_ids.is_empty())
                                .filter(|_| kind == ReleaseKind::Music)
                                .map(|p| (p.item_ids.clone(), None))
                                .ok_or(reason)
                        }) else {
                            stranded.extend(
                                waiting
                                    .iter()
                                    .filter(|p| {
                                        p.version_id == version.id && p.is_release(title_id, resource)
                                    })
                                    .map(|p| p.id),
                            );
                            continue;
                        };
                        let indexer =
                            candidate_indexer(kind, resource, known.get(&resource.indexer_id), &minimums);
                        let languages = languages_of(parsed, resource, known.get(&resource.indexer_id));
                        let candidate = Candidate::new(
                            &ctx,
                            resource.release.clone(),
                            indexer,
                            resource.protocol,
                            parsed.clone(),
                            languages,
                            Vec::new(),
                        );
                        let candidate = Candidate { item_ids: items, scene_mapping, ..candidate };
                        if by_a_person { &mut asked_for } else { &mut candidates }.push(candidate);
                    }
                    let mut decisions = evaluate(&ctx, candidates).await;
                    if !asked_for.is_empty() {
                        // What a person searched for stays that person's wish until a download
                        // client could take it, and is decided on as it was then.
                        let search = SearchCriteria {
                            title_id,
                            scope: SearchScope::Title,
                            user_invoked: true,
                            interactive: false,
                            monitored_only: false,
                            item_ids: asked_for.iter().flat_map(|c| c.item_ids.iter().copied()).collect(),
                        };
                        let ctx = DecisionContext { search: Some(search), ..ctx.clone() };
                        decisions.extend(evaluate(&ctx, asked_for).await);
                    }
                    let decisions = prioritize(decisions, &ctx);
                    let mut result = AutomaticSearchResult::default();
                    self.grab_best(&ctx, &decisions, DecisionSource::Rss, &mut result).await?;
                    total.approved += result.approved;
                    total.grabbed.extend(result.grabbed);
                    total.failed.extend(result.failed);
                }
                if let Err(error) = self.pending.delete(stranded).await {
                    tracing::warn!(%error, "waiting releases could not be dropped");
                }
            }
        }
        tracing::info!(
            found = total.found,
            mapped = total.mapped,
            grabbed = total.grabbed.len(),
            "RSS sync done"
        );
        Ok(total)
    }

    /// Decides on a release sent from outside (upstream's release push, as autobrr and the
    /// like send them) and grabs it when the library wants it. With no media type, every
    /// media type that searches indexers is tried and the first whose library has the title
    /// decides.
    pub async fn push(&self, pushed: PushedRelease) -> Result<PushResult> {
        let title = pushed.title.trim().to_string();
        if title.is_empty() {
            return Err(Error::invalid("a pushed release needs a title"));
        }
        let download_url = pushed.download_url.clone().filter(|u| !u.trim().is_empty());
        let magnet_url = pushed.magnet_url.clone().filter(|u| !u.trim().is_empty());
        if download_url.is_none() && magnet_url.is_none() {
            return Err(Error::invalid("a pushed release needs a download URL or a magnet link"));
        }
        let protocol = match pushed.protocol.as_deref().map(|p| p.trim().to_ascii_lowercase()).as_deref() {
            Some("usenet") => mediarr_indexers::model::Protocol::Usenet,
            Some("torrent") => mediarr_indexers::model::Protocol::Torrent,
            // Unknown (upstream's `DownloadProtocol.Unknown`): told by the links when they
            // tell it, refused when they do not.
            None | Some("" | "unknown") => pushed_protocol(&pushed, download_url.as_deref(), magnet_url.is_some())
                .ok_or_else(|| {
                    Error::invalid(
                        "the protocol of the pushed release is unknown and its links do not tell it: give torrent or usenet",
                    )
                })?,
            Some(other) => return Err(Error::invalid(format!("{other} is not a protocol (torrent or usenet)"))),
        };
        let indexers = self.indexers()?;
        let all = indexers.list().await?;
        let indexer = match (pushed.indexer_id, pushed.indexer.as_deref()) {
            (Some(id), _) => all.iter().find(|i| i.id == id),
            (None, Some(name)) => all.iter().find(|i| i.name.eq_ignore_ascii_case(name.trim())),
            (None, None) => None,
        };
        let minimums = app_minimum_seeders(&indexers).await?;
        let now = Utc::now();
        let published = pushed.publish_date.unwrap_or(now);
        let age = now - published;
        let resource = ReleaseResource {
            release: mediarr_indexers::model::Release {
                guid: Some(
                    pushed
                        .guid
                        .clone()
                        .unwrap_or_else(|| download_url.clone().or(magnet_url.clone()).unwrap_or_default()),
                ),
                title: Some(title.clone()),
                size: pushed.size,
                download_url: download_url.clone(),
                magnet_url: magnet_url.clone(),
                info_hash: pushed.info_hash.clone(),
                info_url: pushed.info_url.clone(),
                publish_date: Some(published),
                seeders: pushed.seeders,
                peers: pushed.leechers.zip(pushed.seeders).map(|(l, s)| l + s).or(pushed.seeders),
                imdb_id: pushed.imdb_id.unwrap_or(0),
                tmdb_id: pushed.tmdb_id.unwrap_or(0),
                tvdb_id: pushed.tvdb_id.unwrap_or(0),
                ..Default::default()
            },
            indexer_id: indexer.map(|i| i.id).unwrap_or(0),
            indexer: indexer.map(|i| i.name.clone()).or(pushed.indexer.clone()).unwrap_or_default(),
            protocol,
            privacy: mediarr_indexers::model::Privacy::Public,
            indexer_priority: indexer.map(|i| i.priority).unwrap_or(25),
            age: age.num_days().max(0),
            age_hours: (age.num_minutes().max(0) as f64) / 60.0,
            leechers: pushed.leechers,
            proxied_download_url: None,
            file_name: title.clone(),
        };
        let mut media_types: Vec<String> = match &pushed.media_type {
            Some(media_type) => {
                self.releases.kind_of(media_type)?;
                vec![media_type.clone()]
            }
            None => self.media_types(),
        };
        media_types.sort();
        let mut unmatched = Vec::new();
        for media_type in media_types {
            let kind = self.releases.kind_of(&media_type)?;
            let parsed = read_title(kind, &title);
            let planner = self.planner(&media_type);
            let index = self.title_index(kind, &media_type).await?;
            let Some(title_id) = index.find(kind, &parsed, &resource, Years::Near) else {
                unmatched.push(media_type.clone());
                continue;
            };
            let detail = self.core.library().get_title(title_id).await?;
            let mut result = PushResult {
                media_type: media_type.clone(),
                title_id: Some(title_id),
                title_name: Some(detail.title.name.clone()),
                ..Default::default()
            };
            let names = self.names.of(kind, &detail.title, planner.as_deref());
            let parsed = read_again(kind, &detail, &names, &parsed).unwrap_or(parsed);
            for version in detail.title.versions.iter().filter(|v| v.monitored) {
                let ctx = self.context(kind, &detail, version, DecisionSource::ReleasePush, None).await?;
                let mapped = match planner
                    .as_ref()
                    .and_then(|p| p.map_items(&detail, &SearchScope::Title, &[], &parsed, &resource.release))
                {
                    Some(mapped) => mapped,
                    None => map_items(
                        kind,
                        &detail,
                        &ctx.target,
                        &names,
                        &SearchScope::Title,
                        &[],
                        &parsed,
                        &resource,
                    )
                    .map(|items| (items, None)),
                };
                let (items, scene_mapping) = match mapped {
                    Ok(mapped) => mapped,
                    Err(reason) => {
                        result.rejections.push(reason);
                        continue;
                    }
                };
                let candidate_indexer = candidate_indexer(kind, &resource, indexer, &minimums);
                let languages = languages_of(&parsed, &resource, indexer);
                let candidate = Candidate::new(
                    &ctx,
                    resource.release.clone(),
                    candidate_indexer,
                    resource.protocol,
                    parsed.clone(),
                    languages,
                    Vec::new(),
                );
                let candidates = vec![Candidate { item_ids: items, scene_mapping, ..candidate }];
                let decisions = prioritize(evaluate(&ctx, candidates).await, &ctx);
                for decision in &decisions {
                    result.rejections.extend(decision.rejections.iter().map(|r| r.reason.clone()));
                }
                let mut grabbed = AutomaticSearchResult::default();
                self.grab_best(&ctx, &decisions, DecisionSource::ReleasePush, &mut grabbed).await?;
                result.approved |= grabbed.approved > 0;
                result.grabbed |= !grabbed.grabbed.is_empty();
                result.rejections.extend(grabbed.failed);
            }
            if detail.title.versions.iter().all(|v| !v.monitored) {
                result.rejections.push(format!("{} is not monitored", detail.title.name));
            }
            return Ok(result);
        }
        Ok(PushResult {
            media_type: pushed.media_type.unwrap_or_default(),
            rejections: vec![format!("{title} is of nothing in the library ({})", unmatched.join(", "))],
            ..Default::default()
        })
    }

    /// The other films of the library with a name of this one, from the year before it or after
    /// it. A release may name a year apart from its film's, but not when it is that of one of these.
    async fn namesakes(
        &self,
        kind: ReleaseKind,
        film: &Title,
        releases: &[ReleaseResource],
    ) -> Result<Vec<Namesake>> {
        let (ReleaseKind::Movie, Some(year)) = (kind, film.year) else { return Ok(Vec::new()) };
        let beside = [year - 1, year + 1];
        let names_one = |title: &str| beside.iter().any(|y| title.contains(&y.to_string()));
        if !releases.iter().filter_map(|r| r.release.title.as_deref()).any(names_one) {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = title::Entity::find()
            .select_only()
            .column(title::Column::Id)
            .filter(title::Column::MediaType.eq(&film.media_type))
            .filter(title::Column::Year.is_in(beside))
            .into_tuple()
            .all(self.core.db().conn())
            .await?;
        let films = self.core.library().titles(&ids).await?;
        let (planner, names) = (self.planner(&film.media_type), self.names.clone());
        let film = film.clone();
        tokio::task::spawn_blocking(move || {
            let own = names.of(kind, &film, planner.as_deref());
            films
                .iter()
                .filter_map(|other| Some((other.year?, names.of(kind, other, planner.as_deref()))))
                .filter(|(_, other)| other.shares_one_with(&own))
                .collect()
        })
        .await
        .map_err(|e| Error::Internal(format!("the names of the titles could not be read: {e}")))
    }

    /// Searches the indexers once for all of the versions and decides for each on its own. Fails
    /// when no indexer that was to answer did: finding nothing would say that there are no
    /// releases. Gives `None` once `stop`, asked before each request and after the last, says yes.
    async fn search(
        &self,
        request: &SearchRequest,
        detail: &TitleDetail,
        versions: &[&Version],
        source: DecisionSource,
        interactive: bool,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<Searched>> {
        let media_type = detail.title.media_type.clone();
        let kind = self.releases.kind_of(&media_type)?;
        for id in &request.item_ids {
            if !detail.items.iter().any(|i| i.id == *id) {
                return Err(Error::invalid(format!("item {id} is not of title {}", detail.title.id)));
            }
        }
        let planner = self.planner(&media_type);
        let user_invoked =
            matches!(source, DecisionSource::UserInvokedSearch | DecisionSource::InteractiveSearch);
        // A person who searches for one episode or album wants it, monitored or not.
        let one_item = matches!(request.item_ids.as_slice(), [id]
            if detail.items.iter().any(|i| i.id == *id && i.kind != "season"));
        let mut planned = Vec::with_capacity(versions.len());
        let mut queries: Vec<SearchQuery> = Vec::new();
        for version in versions {
            let asked = planner
                .as_ref()
                .and_then(|p| p.expand(detail, version.id, &request.item_ids))
                .unwrap_or_else(|| request.item_ids.clone());
            let scope = planner
                .as_ref()
                .and_then(|p| p.scope(detail, &asked))
                .unwrap_or_else(|| scope_of(kind, detail, &asked));
            let criteria = SearchCriteria {
                title_id: detail.title.id,
                scope: scope.clone(),
                user_invoked,
                interactive,
                monitored_only: !(interactive || user_invoked && one_item),
                item_ids: asked.clone(),
            };
            let ctx = self.context(kind, detail, version, source, Some(criteria)).await?;
            // What has no file yet comes first: a list a person waits for may not cover it all.
            let mut by_need = asked.clone();
            by_need.sort_by_key(|id| ctx.files.iter().any(|f| f.item_ids.contains(id)));
            let wanted = planner
                .as_ref()
                .and_then(|p| p.queries(detail, &scope, &by_need, interactive))
                .filter(|q| !q.is_empty())
                .unwrap_or_else(|| vec![query_of(kind, detail, &scope, &asked, interactive)]);
            for mut query in wanted {
                for text in [&mut query.term, &mut query.artist, &mut query.album] {
                    *text = text.take().map(|t| search_words(kind, &t));
                }
                query.protocol = request.protocol;
                if !queries.contains(&query) {
                    queries.push(query);
                }
            }
            planned.push((ctx, scope, asked));
        }
        let usage = self
            .uses
            .get(&media_type)
            .cloned()
            .ok_or_else(|| Error::invalid(format!("{media_type} does not search indexers")))?;
        let mode = if interactive { SearchMode::Interactive } else { SearchMode::Automatic };
        let indexers = self.indexers()?;
        // Each search on its own; a release more than one of them found counts once.
        let mut releases: Vec<ReleaseResource> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut answered = false;
        let mut failures: BTreeSet<String> = BTreeSet::new();
        for query in queries {
            if stop() {
                return Ok(None);
            }
            let results = indexers.search_for(&usage, query, mode, "releases").await?;
            for outcome in &results.indexers {
                match outcome.error.as_ref().or(outcome.skipped.as_ref()) {
                    Some(why) => drop(failures.insert(format!("{}: {why}", outcome.indexer))),
                    None => answered = true,
                }
            }
            for resource in results.releases {
                let key = format!(
                    "{}:{}",
                    resource.indexer_id,
                    resource
                        .release
                        .guid
                        .clone()
                        .or_else(|| resource.release.download_url.clone())
                        .or_else(|| resource.release.title.clone())
                        .unwrap_or_default()
                );
                if seen.insert(key) {
                    releases.push(resource);
                }
            }
        }
        if stop() {
            return Ok(None);
        }
        let found = releases.len();
        if !answered && found == 0 && !failures.is_empty() {
            let why = failures.into_iter().collect::<Vec<_>>().join("; ");
            return Err(Error::conflict(format!("No indexer could be searched. {why}")));
        }
        let known: HashMap<i64, IndexerResource> =
            indexers.for_use(&usage).await?.into_iter().map(|i| (i.id, i)).collect();
        let minimums = app_minimum_seeders(&indexers).await?;
        let names = self.names.of(kind, &detail.title, planner.as_deref());
        let namesakes = self.namesakes(kind, &detail.title, &releases).await?;
        let mut decided = Vec::with_capacity(planned.len());
        for (ctx, scope, asked) in planned {
            let mut candidates = Vec::with_capacity(found);
            let mut unmapped = Vec::new();
            for resource in releases.iter().cloned() {
                match self.candidate(
                    &ctx,
                    detail,
                    &names,
                    &namesakes,
                    &scope,
                    &asked,
                    resource,
                    &known,
                    &minimums,
                    planner.as_deref(),
                ) {
                    Ok(candidate) => candidates.push(candidate),
                    Err(rejected) => unmapped.push(*rejected),
                }
            }
            let mut decisions = prioritize(evaluate(&ctx, candidates).await, &ctx);
            decisions.extend(unmapped);
            decided.push((ctx, decisions));
        }
        Ok(Some(Searched { decided, found }))
    }

    /// Everything the engine reads about the title.
    pub async fn context(
        &self,
        kind: ReleaseKind,
        detail: &TitleDetail,
        version: &Version,
        source: DecisionSource,
        search: Option<SearchCriteria>,
    ) -> Result<DecisionContext> {
        let media_type = detail.title.media_type.as_str();
        let profile = match version.profile_id {
            Some(id) => self.releases.quality_profile(id).await?,
            None => self
                .releases
                .quality_profiles(media_type)
                .await?
                .into_iter()
                .next()
                .ok_or_else(|| Error::invalid(format!("{media_type} has no quality profile")))?,
        };
        let mut tags: Vec<i64> = detail.title.tags.clone();
        tags.extend(version.tags.iter().copied());
        tags.sort_unstable();
        tags.dedup();
        let release_profiles = self
            .releases
            .release_profiles(media_type)
            .await?
            .into_iter()
            .filter(|p| p.tags.is_empty() || p.tags.iter().any(|t| tags.contains(t)))
            .collect();
        let handling =
            self.downloads().map(|d| d.handling().enable_completed_download_handling).unwrap_or(true);
        let custom_formats = self.releases.custom_formats(media_type).await?;
        let file_formats = FileFormats::new(kind, custom_formats.iter().cloned());
        let files = self.core.files().of_version(version.id).await?;
        let with_file: HashSet<i64> = files.iter().flat_map(|f| f.item_ids.iter().copied()).collect();
        Ok(DecisionContext {
            kind,
            media_type: media_type.to_string(),
            profile,
            definitions: self.releases.definitions(media_type).await?,
            custom_formats,
            release_profiles,
            delay_profiles: self.releases.delay_profiles(media_type).await?,
            settings: DecisionSettings {
                // Whether what a deleted file held stops being wanted is one setting, of media
                // management, for the scan of the library and for this.
                auto_unmonitor_previously_downloaded: self
                    .core
                    .settings()
                    .get::<MediaManagementSettings>()
                    .auto_unmonitor_previously_downloaded,
                ..self.core.settings().get::<DecisionSettings>()
            },
            completed_download_handling: handling,
            target: target_of(kind, detail, version, tags, &with_file),
            files: files_with_formats(kind, detail, files, file_formats).await?,
            pending: self
                .pending
                .for_title(detail.title.id)
                .await?
                .into_iter()
                .filter(|p| p.version_id == version.id)
                .map(|p| crate::decision::PendingRelease {
                    item_ids: p.item_ids,
                    published_at: p.published_at,
                })
                .collect(),
            source,
            search,
            now: Utc::now(),
            lookups: downloads::lookups(&self.core, Arc::new(TitleParser))?,
        })
    }

    /// A release mapped to the title, or the decision that it is not of the title.
    #[allow(clippy::too_many_arguments)]
    fn candidate(
        &self,
        ctx: &DecisionContext,
        detail: &TitleDetail,
        names: &TitleNames,
        namesakes: &[Namesake],
        scope: &SearchScope,
        asked: &[i64],
        resource: ReleaseResource,
        known: &HashMap<i64, IndexerResource>,
        minimums: &HashMap<i64, i32>,
        planner: Option<&dyn SearchPlanner>,
    ) -> std::result::Result<Candidate, Box<Decision>> {
        let title = resource.release.title.clone().unwrap_or_default();
        let parsed = read_title(ctx.kind, &title);
        let mut parsed = read_again(ctx.kind, detail, names, &parsed).unwrap_or(parsed);
        let indexer = candidate_indexer(ctx.kind, &resource, known.get(&resource.indexer_id), minimums);
        let languages = languages_of(&parsed, &resource, known.get(&resource.indexer_id));
        let mut mapped =
            match planner.and_then(|p| p.map_items(detail, scope, asked, &parsed, &resource.release)) {
                Some(mapped) => mapped,
                None => map_items(ctx.kind, detail, &ctx.target, names, scope, asked, &parsed, &resource)
                    .map(|items| (items, None)),
            };
        // Not the title of a season after all: the release does not say what it holds.
        if mapped.is_err() && parsed.episode.as_ref().is_some_and(|e| e.is_season_title) {
            parsed.episode = None;
        }
        if mapped.is_ok()
            && let Some(movie) = &parsed.movie
            && let Some((year, _)) = namesakes.iter().find(|(year, other)| {
                movie.year == Some(*year) && movie.titles.iter().any(|name| other.has(ctx.kind, name))
            })
        {
            mapped = Err(format!("This is the film of that name from {year}, which is in the library too"));
        }
        let candidate =
            Candidate::new(ctx, resource.release, indexer, resource.protocol, parsed, languages, Vec::new());
        match mapped {
            Ok((items, scene_mapping)) => Ok(Candidate { item_ids: items, scene_mapping, ..candidate }),
            Err(reason) => Err(Box::new(Decision {
                candidate,
                rejections: vec![Rejection {
                    reason,
                    kind: RejectionKind::Permanent,
                    spec: "ParsingService",
                    code: match ctx.kind {
                        ReleaseKind::Movie => "UnknownMovie",
                        ReleaseKind::Episode => "UnknownSeries",
                        ReleaseKind::Music => "UnknownArtist",
                    },
                }],
            })),
        }
    }
}

/// The download service's re-search after a failed download.
#[derive(Debug, Clone)]
pub struct SearchRedownload(pub ReleaseSearch);

#[async_trait::async_trait]
impl mediarr_downloads::service::Redownload for SearchRedownload {
    async fn search(
        &self,
        _media_type: &str,
        title_id: i64,
        version_id: Option<i64>,
        item_ids: &[i64],
    ) -> std::result::Result<(), String> {
        let request = SearchRequest { title_id, version_id, item_ids: item_ids.to_vec(), protocol: None };
        let result = self.0.automatic(&request, DecisionSource::Search).await.map_err(|e| e.to_string())?;
        tracing::info!(
            title_id,
            found = result.found,
            grabbed = result.grabbed.len(),
            "searched again after a failed download"
        );
        Ok(())
    }
}

/// Whether a release that could not be grabbed never can be: its indexer has it no more, or its
/// torrent is on the blocklist. Anything else may pass, such as an indexer that is away for an
/// hour or whose grab limit is reached until tomorrow.
fn gone_for_good(error: &mediarr_downloads::Error) -> bool {
    use mediarr_downloads::Error;
    matches!(error, Error::ReleaseRejected(_) | Error::ReleaseGone(_))
}

/// What a found release is grabbed by. It names what the search was for as well: another
/// search, for another version, may find the same release while this list is still open.
fn cache_key(candidate: &Candidate, target: &GrabTarget) -> String {
    let id = candidate
        .release
        .guid
        .clone()
        .or_else(|| candidate.release.download_url.clone())
        .unwrap_or_else(|| candidate.title().to_string());
    let items: Vec<String> = target.item_ids.iter().map(i64::to_string).collect();
    format!(
        "{}:{}:{}:{}:{id}",
        target.title_id.unwrap_or_default(),
        target.version_id.unwrap_or_default(),
        items.join(","),
        candidate.indexer.id
    )
}

fn pick_version(detail: &TitleDetail, version_id: Option<i64>) -> Result<&Version> {
    match version_id {
        Some(id) => detail
            .title
            .versions
            .iter()
            .find(|v| v.id == id)
            .ok_or_else(|| Error::invalid(format!("version {id} is not of title {}", detail.title.id))),
        None => detail
            .title
            .versions
            .iter()
            .min_by_key(|v| v.position)
            .ok_or_else(|| Error::invalid("the title has no version")),
    }
}

/// The versions a search that grabs is for: the one named, else every monitored one (of those,
/// for a single item, the ones that monitor it, when any does), else the first.
fn versions_to_grab<'a>(detail: &'a TitleDetail, request: &SearchRequest) -> Result<Vec<&'a Version>> {
    if request.version_id.is_none() {
        let mut versions: Vec<&Version> = detail.title.versions.iter().filter(|v| v.monitored).collect();
        if let [id] = request.item_ids.as_slice()
            && let Some(item) = detail.items.iter().find(|i| i.id == *id)
            && versions.iter().any(|v| item.monitored_in.contains(&v.id))
        {
            versions.retain(|v| item.monitored_in.contains(&v.id));
        }
        if !versions.is_empty() {
            versions.sort_by_key(|v| v.position);
            return Ok(versions);
        }
    }
    Ok(vec![pick_version(detail, request.version_id)?])
}

// ----- the title as the engine reads it -------------------------------------------------------

fn text(data: &Value, key: &str) -> Option<String> {
    data.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn number(data: &Value, key: &str) -> Option<i64> {
    data.get(key).and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
}

fn date(data: &Value, key: &str) -> Option<DateTime<Utc>> {
    let raw = text(data, key)?;
    if let Ok(full) = DateTime::parse_from_rfc3339(&raw) {
        return Some(full.with_timezone(&Utc));
    }
    let day = raw.get(..10).unwrap_or(&raw);
    NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(|d| d.and_utc())
}

/// The ids a title has at its sources: from its data, else from its foreign id
/// (`tmdb:603`, `tvdb:81189`, `tt0133093`, or a bare number for the kind's usual source).
struct ExternalIds {
    imdb: Option<String>,
    tmdb: Option<i64>,
    tvdb: Option<i64>,
}

fn external_ids(kind: ReleaseKind, detail: &TitleDetail) -> ExternalIds {
    let data = &detail.title.data;
    let mut ids = ExternalIds {
        imdb: text(data, "imdbId"),
        tmdb: number(data, "tmdbId"),
        tvdb: number(data, "tvdbId"),
    };
    let foreign = detail.title.foreign_id.trim();
    let (source, value) = foreign.split_once(':').map_or(("", foreign), |(s, v)| (s, v));
    let source = source.to_ascii_lowercase();
    if value.starts_with("tt") && value.len() > 2 && value[2..].chars().all(|c| c.is_ascii_digit()) {
        ids.imdb.get_or_insert_with(|| value.to_string());
    } else if let Ok(n) = value.parse::<i64>() {
        match (source.as_str(), kind) {
            ("tmdb", _) | ("", ReleaseKind::Movie) => {
                ids.tmdb.get_or_insert(n);
            }
            ("tvdb", _) | ("", ReleaseKind::Episode) => {
                ids.tvdb.get_or_insert(n);
            }
            _ => {}
        }
    }
    ids
}

fn season_of(detail: &TitleDetail, item: &Item) -> i32 {
    item.parent_id
        .and_then(|p| detail.items.iter().find(|i| i.id == p))
        .and_then(|season| season.number)
        .unwrap_or(0)
}

/// The title as the engine reads it. `with_file` holds the items the version has a file for.
fn target_of(
    kind: ReleaseKind,
    detail: &TitleDetail,
    version: &Version,
    tags: Vec<i64>,
    with_file: &HashSet<i64>,
) -> DecisionTarget {
    let title = &detail.title;
    let data = &title.data;
    let item_kind = match kind {
        ReleaseKind::Movie => None,
        ReleaseKind::Episode => Some("episode"),
        ReleaseKind::Music => Some("album"),
    };
    let mut inside: HashMap<i64, Vec<&Item>> = HashMap::new();
    for item in &detail.items {
        inside.entry(item.parent_id.unwrap_or(0)).or_default().push(item);
    }
    let inside = |parent: i64, kind: &str| -> Vec<&Item> {
        inside.get(&parent).into_iter().flatten().copied().filter(|i| i.kind == kind).collect()
    };
    let items = detail
        .items
        .iter()
        .filter(|i| Some(i.kind.as_str()) == item_kind)
        .map(|item| {
            let monitored = item.monitored_in.contains(&version.id);
            match kind {
                ReleaseKind::Episode => TargetItem {
                    id: item.id,
                    season_number: season_of(detail, item),
                    number: item.number.unwrap_or(0),
                    title: Some(item.name.clone()),
                    monitored,
                    air_date: date(&item.data, "airDate"),
                    runtime: number(&item.data, "runtime").unwrap_or(0) as i32,
                    ..Default::default()
                },
                _ => {
                    let releases = inside(item.id, "release");
                    // The release that is wanted: the monitored one, else the one with the most
                    // tracks, as the album's own page counts them.
                    let wanted =
                        releases.iter().find(|r| r.monitored_in.contains(&version.id)).or_else(|| {
                            releases.iter().max_by_key(|r| number(&r.data, "trackCount").unwrap_or(0))
                        });
                    let mut release_dates: Vec<DateTime<Utc>> =
                        releases.iter().filter_map(|r| date(&r.data, "releaseDate")).collect();
                    release_dates.extend(date(&item.data, "releaseDate"));
                    // The size limits go by the releases that would be taken: where one was
                    // chosen and no other will do, a longer edition must not widen them.
                    let any = item.data.get("anyReleaseOk").and_then(Value::as_bool).unwrap_or(true);
                    let chosen = !any && releases.iter().any(|r| r.monitored_in.contains(&version.id));
                    let durations: Vec<i64> = releases
                        .iter()
                        .filter(|r| !chosen || r.monitored_in.contains(&version.id))
                        .filter_map(|r| album_duration(&inside(r.id, "track")))
                        .collect();
                    let secondary_types = item
                        .data
                        .get("secondaryTypes")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                        .unwrap_or_default();
                    TargetItem {
                        id: item.id,
                        title: Some(item.name.clone()),
                        monitored,
                        air_date: date(&item.data, "releaseDate"),
                        min_duration: durations.iter().copied().min().unwrap_or(0),
                        max_duration: durations.iter().copied().max().unwrap_or(0),
                        release_dates,
                        secondary_types,
                        has_missing_files: wanted
                            .is_none_or(|r| inside(r.id, "track").iter().any(|t| !with_file.contains(&t.id))),
                        ..Default::default()
                    }
                }
            }
        })
        .collect();
    let availability = (kind == ReleaseKind::Movie).then(|| MovieAvailability {
        minimum: match text(&version.data, "minimumAvailability").as_deref() {
            Some("announced") => MinimumAvailability::Announced,
            Some("inCinemas") => MinimumAvailability::InCinemas,
            _ => MinimumAvailability::Released,
        },
        in_cinemas: date(data, "inCinemas"),
        physical_release: date(data, "physicalRelease"),
        digital_release: date(data, "digitalRelease"),
    });
    DecisionTarget {
        title_id: title.id,
        version_id: Some(version.id),
        name: title.name.clone(),
        tags,
        monitored: version.monitored,
        year: title.year,
        original_language: original_language_of(title),
        runtime: number(data, "runtime").unwrap_or(0) as i32,
        series_type: match text(data, "seriesType").as_deref() {
            Some("daily") => SeriesType::Daily,
            Some("anime") => SeriesType::Anime,
            _ => SeriesType::Standard,
        },
        path: Some(version.path.clone()).filter(|p| !p.is_empty()),
        availability,
        items,
    }
}

/// Seconds of an album release: the sum of its tracks.
fn album_duration(tracks: &[&Item]) -> Option<i64> {
    let total: i64 = tracks.iter().filter_map(|t| number(&t.data, "duration")).sum();
    (total > 0).then_some(total)
}

/// The release a decision was about, as the indexer gave it, to be decided on again later.
fn resource_of(
    candidate: &Candidate,
    privacy: &HashMap<i64, mediarr_indexers::model::Privacy>,
    now: DateTime<Utc>,
) -> ReleaseResource {
    let age = candidate.release.publish_date.map(|p| now - p).unwrap_or_else(Duration::zero);
    ReleaseResource {
        release: candidate.release.clone(),
        indexer_id: candidate.indexer.id,
        indexer: candidate.indexer.name.clone(),
        protocol: candidate.protocol,
        privacy: privacy
            .get(&candidate.indexer.id)
            .copied()
            .unwrap_or(mediarr_indexers::model::Privacy::Public),
        indexer_priority: candidate.indexer.priority,
        age: age.num_days().max(0),
        age_hours: (age.num_minutes().max(0) as f64) / 60.0,
        leechers: candidate.release.peers.zip(candidate.release.seeders).map(|(p, s)| (p - s).max(0)),
        proxied_download_url: None,
        file_name: candidate.title().to_string(),
    }
}

/// Whether what a release holds came out lately enough for the client's recent priority
/// (upstream's `IsRecentEpisode`, `IsRecentAlbum` and `IsRecentMovie`). A date still to come
/// counts as well.
fn is_recent(ctx: &DecisionContext, item_ids: &[i64]) -> bool {
    let within = |date: Option<DateTime<Utc>>, days: i64| {
        date.is_some_and(|date| ctx.now - date <= Duration::days(days))
    };
    match ctx.kind {
        ReleaseKind::Movie => ctx.target.availability.is_some_and(|a| {
            within(a.in_cinemas, 120) || within(a.physical_release, 21) || within(a.digital_release, 21)
        }),
        _ => ctx.target.items.iter().any(|i| item_ids.contains(&i.id) && within(i.air_date, RECENT_DAYS)),
    }
}

fn grab_target(ctx: &DecisionContext, item_ids: Vec<i64>) -> GrabTarget {
    GrabTarget {
        media_type: Some(ctx.media_type.clone()),
        title_id: Some(ctx.target.title_id),
        version_id: ctx.target.version_id,
        recent: is_recent(ctx, &item_ids),
        item_ids,
        tags: ctx.target.tags.clone(),
    }
}

// ----- the search -----------------------------------------------------------------------------

/// What a set of asked-for items amounts to.
fn scope_of(kind: ReleaseKind, detail: &TitleDetail, asked: &[i64]) -> SearchScope {
    let items: Vec<&Item> = detail.items.iter().filter(|i| asked.contains(&i.id)).collect();
    match kind {
        ReleaseKind::Movie => SearchScope::Title,
        ReleaseKind::Episode => {
            let episodes: Vec<&Item> = items.iter().copied().filter(|i| i.kind == "episode").collect();
            let seasons: BTreeSet<i32> = items
                .iter()
                .map(|i| if i.kind == "season" { i.number.unwrap_or(0) } else { season_of(detail, i) })
                .collect();
            let anime = text(&detail.title.data, "seriesType").as_deref() == Some("anime");
            match (items.len(), episodes.as_slice(), seasons.len()) {
                (0, _, _) => SearchScope::Title,
                (1, [_], _) if anime => SearchScope::AnimeEpisode { is_season_search: false },
                (1, [episode], _) => SearchScope::Episode {
                    season_number: season_of(detail, episode),
                    episode_number: episode.number.unwrap_or(0),
                },
                (_, _, 1) => {
                    let season_number = seasons.into_iter().next().unwrap_or(0);
                    if anime {
                        SearchScope::AnimeEpisode { is_season_search: true }
                    } else {
                        SearchScope::Season { season_number }
                    }
                }
                _ => SearchScope::Title,
            }
        }
        ReleaseKind::Music => match items.as_slice() {
            [album] if album.kind == "album" => SearchScope::Album { album_title: album.name.clone() },
            _ => SearchScope::Title,
        },
    }
}

fn query_of(
    kind: ReleaseKind,
    detail: &TitleDetail,
    scope: &SearchScope,
    asked: &[i64],
    interactive: bool,
) -> SearchQuery {
    let title = &detail.title;
    let ids = external_ids(kind, detail);
    let mut query = SearchQuery { interactive, ..Default::default() };
    match kind {
        ReleaseKind::Movie => {
            query.kind = SearchType::Movie;
            query.term = Some(title.name.clone());
            query.year = title.year;
            query.imdb_id = ids.imdb;
            query.tmdb_id = ids.tmdb;
        }
        ReleaseKind::Episode => {
            query.kind = SearchType::Tv;
            query.term = Some(title.name.clone());
            query.tvdb_id = ids.tvdb;
            query.imdb_id = ids.imdb;
            query.tmdb_id = ids.tmdb;
            match scope {
                SearchScope::Season { season_number } => query.season = Some(*season_number),
                SearchScope::Episode { season_number, episode_number } => {
                    query.season = Some(*season_number);
                    let item = detail.items.iter().find(|i| asked.contains(&i.id));
                    let daily = text(&title.data, "seriesType").as_deref() == Some("daily");
                    match item.and_then(|i| text(&i.data, "airDate")).filter(|_| daily) {
                        // Daily shows are searched by air date: season is the year, episode
                        // the month and day.
                        Some(air) if air.len() >= 10 => {
                            query.season = air[..4].parse().ok();
                            query.episode = Some(format!("{}/{}", &air[5..7], &air[8..10]));
                        }
                        _ => query.episode = Some(episode_number.to_string()),
                    }
                }
                SearchScope::AnimeEpisode { is_season_search: false } => {
                    // Anime is searched by name and absolute number.
                    query.anime = true;
                    query.tvdb_id = None;
                    query.imdb_id = None;
                    query.tmdb_id = None;
                    if let Some(abs) = detail
                        .items
                        .iter()
                        .find(|i| asked.contains(&i.id))
                        .and_then(|i| number(&i.data, "absoluteNumber"))
                    {
                        query.term = Some(format!("{} {abs:02}", title.name));
                    }
                }
                _ => {}
            }
        }
        ReleaseKind::Music => {
            query.kind = SearchType::Music;
            query.artist = Some(title.name.clone());
            if let SearchScope::Album { album_title } = scope {
                query.album = Some(album_title.clone());
                query.term = Some(format!("{} {album_title}", title.name));
            } else {
                query.term = Some(title.name.clone());
            }
        }
    }
    query
}

/// A name as it is typed into an indexer's search (upstream's `GetCleanSceneTitle` and
/// `GetQueryTitle`): releases are named without accents or punctuation, and indexers look for
/// the words as they stand. An apostrophe stays part of the word in names of music, and is left
/// out of those of films and series.
fn search_words(kind: ReleaseKind, name: &str) -> String {
    let mut text = name.trim();
    if kind == ReleaseKind::Music && text == "Various Artists" {
        return "VA".to_string();
    }
    if text.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("the ")) {
        text = &text[4..];
    }
    // Releases of films and series spell the sign out; those of music leave it out.
    let text =
        if kind == ReleaseKind::Music { Cow::Borrowed(text) } else { Cow::Owned(text.replace('&', "and")) };
    let mut out = String::new();
    let mut latin = false;
    for c in text.nfd() {
        if is_combining_mark(c) {
            // Accents of Latin letters only: elsewhere a mark makes another letter.
            if !latin {
                out.push(c);
            }
            continue;
        }
        latin = c.is_ascii_alphabetic();
        match c {
            '\'' | '`' | '\u{b4}' | '\u{2018}' | '\u{2019}' if kind == ReleaseKind::Music => out.push('\''),
            '\'' | '.' | '`' | '\u{b4}' | '\u{2018}' | '\u{2019}' if kind != ReleaseKind::Music => {}
            c if c.is_alphanumeric() || c == '_' => out.push(c),
            _ => out.push(' '),
        }
    }
    let words: String = out.split_whitespace().collect::<Vec<_>>().join(" ").nfc().collect();
    if words.is_empty() { name.to_string() } else { words }
}

fn field_i64(indexer: Option<&IndexerResource>, names: &[&str]) -> Option<i64> {
    let indexer = indexer?;
    indexer
        .fields
        .iter()
        .find(|f| names.iter().any(|n| f.name.eq_ignore_ascii_case(n)))
        .and_then(|f| f.value.as_i64().or_else(|| f.value.as_str().and_then(|s| s.trim().parse().ok())))
}

/// The fewest seeders each app profile asks for, by the profile's id.
async fn app_minimum_seeders(indexers: &Indexers) -> Result<HashMap<i64, i32>> {
    Ok(indexers.profiles().await?.into_iter().map(|p| (p.id, p.minimum_seeders)).collect())
}

/// `minimums` are those of the app profiles: one applies to an indexer that sets none itself, as
/// the automatic search and the RSS sync leave out what is below it.
fn candidate_indexer(
    kind: ReleaseKind,
    resource: &ReleaseResource,
    indexer: Option<&IndexerResource>,
    minimums: &HashMap<i64, i32>,
) -> CandidateIndexer {
    // Flags are chosen by name, the same for every kind of media, and checked as the kind's bits.
    let bits = crate::custom_formats::indexer_flags(kind);
    let bit_of = |value: &Value| -> Option<i32> {
        if let Some(n) = value.as_i64() {
            return i32::try_from(n).ok();
        }
        let name = value.as_str()?.trim();
        if let Ok(n) = name.parse::<i32>() {
            return Some(n);
        }
        bits.iter()
            .find(|(_, known)| {
                known.eq_ignore_ascii_case(name)
                    || (kind == ReleaseKind::Movie && known.eq_ignore_ascii_case(&format!("G_{name}")))
            })
            .map(|(bit, _)| *bit)
    };
    let required_flags = indexer
        .and_then(|i| i.fields.iter().find(|f| f.name.eq_ignore_ascii_case("requiredFlags")))
        .and_then(|f| f.value.as_array())
        .map(|a| a.iter().filter_map(bit_of).collect())
        .unwrap_or_default();
    CandidateIndexer {
        id: resource.indexer_id,
        name: resource.indexer.clone(),
        priority: resource.indexer_priority,
        tags: indexer.map(|i| i.tags.clone()).unwrap_or_default(),
        minimum_seeders: field_i64(indexer, &["minimumSeeders", "torrentBaseSettings.appMinimumSeeders"])
            .and_then(|v| i32::try_from(v).ok())
            .or_else(|| indexer.and_then(|i| minimums.get(&i.app_profile_id).copied())),
        required_flags,
        early_release_limit: field_i64(indexer, &["earlyReleaseLimit", "earlyReleaseLimitDays"])
            .and_then(|v| i32::try_from(v).ok()),
        season_search_maximum_single_episode_age: field_i64(
            indexer,
            &["seasonSearchMaximumSingleEpisodeAge", "seasonPackOnlyAge"],
        )
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0),
        blocked_till: indexer.and_then(|i| i.status.as_ref()).and_then(|s| s.disabled_till),
    }
}

/// The parsed languages, with the indexer's word when the title names none.
fn languages_of(
    parsed: &ParsedRelease,
    resource: &ReleaseResource,
    indexer: Option<&IndexerResource>,
) -> Vec<Language> {
    // A release marked MULTI holds the languages its indexer is set to say (upstream's
    // `MultiLanguages`), besides those its title names.
    static MULTI: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)[_. ]multi[_. ]").unwrap_or_else(|e| panic!("{e}"))
    });
    let multi: Vec<Language> = indexer
        .and_then(|i| i.fields.iter().find(|f| f.name.eq_ignore_ascii_case("multiLanguages")))
        .and_then(|f| f.value.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|v| match v {
                    Value::Number(n) => {
                        n.as_i64().and_then(|id| i32::try_from(id).ok()).and_then(Language::find)
                    }
                    Value::String(name) => Language::by_name(name),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let title = resource.release.title.as_deref().unwrap_or_default();
    let named: Vec<Language> = parsed.languages.iter().copied().filter(|l| *l != Language::UNKNOWN).collect();
    if !multi.is_empty() && MULTI.is_match(title) {
        let mut out = named;
        for language in multi {
            if !out.contains(&language) {
                out.push(language);
            }
        }
        return out;
    }
    if !named.is_empty() {
        return parsed.languages.clone();
    }
    let from_indexer: Vec<Language> =
        resource.release.languages.iter().filter_map(|name| Language::by_name(name)).collect();
    if from_indexer.is_empty() { parsed.languages.clone() } else { from_indexer }
}

/// Why a release that names another year than the title's is not taken for it.
fn of_another_year(title: &Title, parsed: &ParsedRelease) -> String {
    let film = parsed.movie.as_ref().and_then(|movie| movie.year);
    let year = film.or_else(|| parsed.episode.as_ref()?.series_title_info.year).unwrap_or_default();
    let of = title.year.map_or("has no year".to_string(), |of| format!("is from {of}"));
    format!(
        "The name of this download gives the year {year}, but {} in the library {of}. Import it by hand if it belongs there, or remove it from the queue.",
        title.name
    )
}

fn same_title(kind: ReleaseKind, a: &str, b: &str) -> bool {
    let a = clean_title_for(kind, a);
    !a.is_empty() && a == clean_title_for(kind, b)
}

/// The title's items the release holds; an error saying why it is not of the title. `names` are
/// those of the title.
#[allow(clippy::too_many_arguments)]
fn map_items(
    kind: ReleaseKind,
    detail: &TitleDetail,
    target: &DecisionTarget,
    names: &TitleNames,
    scope: &SearchScope,
    asked: &[i64],
    parsed: &ParsedRelease,
    resource: &ReleaseResource,
) -> std::result::Result<Vec<i64>, String> {
    let title = &detail.title;
    let ids = external_ids(kind, detail);
    match kind {
        ReleaseKind::Movie => {
            let movie = parsed.movie.as_ref().ok_or("Unable to parse release")?;
            let by_id = ids.tmdb.is_some_and(|t| t != 0 && resource.release.tmdb_id == t)
                || ids.imdb.as_deref().is_some_and(|i| {
                    let n: i64 = i.trim_start_matches("tt").parse().unwrap_or(0);
                    n != 0 && resource.release.imdb_id == n
                });
            let by_title = movie.titles.iter().any(|t| names.has(kind, t));
            if (by_id || by_title) && year_fits(movie.year, title.year, &title.name) {
                Ok(Vec::new())
            } else {
                Err(format!(
                    "Unknown Movie. Unable to identify correct movie using release name: {}",
                    parsed.release_title
                ))
            }
        }
        ReleaseKind::Episode => {
            let episode =
                parsed.episode.as_ref().filter(|e| !e.is_season_title).ok_or("Unable to parse release")?;
            let by_id = ids.tvdb.is_some_and(|t| t != 0 && resource.release.tvdb_id == t);
            if !by_id && !names.has(kind, &episode.series_title) {
                return Err(format!("Unknown Series: {}", episode.series_title));
            }
            let episodes: Vec<&Item> = detail.items.iter().filter(|i| i.kind == "episode").collect();
            let found: Vec<i64> = if episode.full_season {
                episodes
                    .iter()
                    .filter(|e| season_of(detail, e) == episode.season_number)
                    .map(|e| e.id)
                    .collect()
            } else if let Some(air) = episode.air_date.as_deref() {
                episodes
                    .iter()
                    .filter(|e| text(&e.data, "airDate").is_some_and(|d| d.starts_with(air)))
                    .map(|e| e.id)
                    .collect()
            } else if !episode.episode_numbers.is_empty() {
                episodes
                    .iter()
                    .filter(|e| {
                        season_of(detail, e) == episode.season_number
                            && e.number.is_some_and(|n| episode.episode_numbers.contains(&n))
                    })
                    .map(|e| e.id)
                    .collect()
            } else if !episode.absolute_episode_numbers.is_empty() {
                episodes
                    .iter()
                    .filter(|e| {
                        number(&e.data, "absoluteNumber")
                            .and_then(|n| i32::try_from(n).ok())
                            .is_some_and(|n| episode.absolute_episode_numbers.contains(&n))
                    })
                    .map(|e| e.id)
                    .collect()
            } else {
                Vec::new()
            };
            if found.is_empty() {
                return Err(format!("Unable to identify episodes in {}", parsed.release_title));
            }
            // A search for some episodes wants releases holding them, not others.
            if !asked.is_empty() && !matches!(scope, SearchScope::Title) {
                let wanted: Vec<i64> = asked
                    .iter()
                    .flat_map(|id| {
                        let item = detail.items.iter().find(|i| i.id == *id);
                        match item {
                            Some(season) if season.kind == "season" => episodes
                                .iter()
                                .filter(|e| e.parent_id == Some(season.id))
                                .map(|e| e.id)
                                .collect::<Vec<_>>(),
                            Some(_) => vec![*id],
                            None => Vec::new(),
                        }
                    })
                    .collect();
                if !found.iter().any(|f| wanted.contains(f)) {
                    return Err("Episode wasn't requested".to_string());
                }
            }
            Ok(found)
        }
        ReleaseKind::Music => {
            let album = parsed.album.as_ref().ok_or("Unable to parse release")?;
            if !names.has(kind, &album.artist_name) {
                return Err(format!("Unknown Artist: {}", album.artist_name));
            }
            let albums: Vec<&Item> = detail.items.iter().filter(|i| i.kind == "album").collect();
            let found: Vec<i64> = if album.discography {
                albums
                    .iter()
                    .filter(|a| {
                        let year = date(&a.data, "releaseDate").map(|d| d.format("%Y").to_string());
                        let year: Option<i32> = year.and_then(|y| y.parse().ok());
                        match (year, album.discography_start, album.discography_end) {
                            (Some(y), Some(s), Some(e)) => y >= s && y <= e,
                            _ => true,
                        }
                    })
                    .map(|a| a.id)
                    .collect()
            } else {
                let mut named: Vec<&Item> =
                    albums.into_iter().filter(|a| same_title(kind, &a.name, &album.album_title)).collect();
                let said = said_short(&parsed.release_title, &album.album_title);
                if said.is_some() {
                    named.retain(|a| short_of(a).is_some());
                    // What one calls an EP is a single to another.
                    if named.iter().any(|a| short_of(a) == said) {
                        named.retain(|a| short_of(a) == said);
                    }
                }
                if named.is_empty() {
                    let what = match said {
                        Some(Short::Ep) => " (EP)",
                        Some(Short::Single) => " (single)",
                        None => "",
                    };
                    return Err(format!("Unknown Album: {}{what}", album.album_title));
                }
                one_of_that_name(named, album.release_year, asked, target)
            };
            if found.is_empty() {
                return Err(format!("Unknown Album: {}", album.album_title));
            }
            if !asked.is_empty() && !found.iter().any(|f| asked.contains(f)) {
                return Err("Album wasn't requested".to_string());
            }
            Ok(found)
        }
    }
}

/// The release's name read again with the artist it is of, for a music release the patterns read
/// as of nobody or of another artist, or as an album that the artist does not have. They end a
/// name at the first bracket, so an album whose name goes on in brackets is read again too:
/// `Lover (Live From Paris)` is not `Lover`.
fn read_again(
    kind: ReleaseKind,
    detail: &TitleDetail,
    names: &TitleNames,
    parsed: &ParsedRelease,
) -> Option<ParsedRelease> {
    if kind != ReleaseKind::Music {
        return None;
    }
    let mut albums: Vec<&str> =
        detail.items.iter().filter(|i| i.kind == "album").map(|i| i.name.as_str()).collect();
    // The album the patterns read, when the artist has it.
    let mut read = None;
    if let Some(ParsedAlbum { artist_name, album_title, discography, .. }) = &parsed.album {
        if *discography {
            return None;
        }
        if names.has(kind, artist_name) && albums.iter().any(|name| same_title(kind, name, album_title)) {
            albums = that_go_on(&albums, album_title);
            if albums.is_empty() {
                return None;
            }
            albums.push(album_title);
            read = Some(album_title);
        }
    }
    let album = read_album(&parsed.release_title, |name| names.has(kind, name), &albums)?;
    if read == Some(&album.album_title) {
        return None;
    }
    Some(ParsedRelease { album: Some(album), ..parsed.clone() })
}

/// What an album of the library is when it is no whole album.
fn short_of(album: &Item) -> Option<Short> {
    match album.data.get("albumType").and_then(Value::as_str) {
        Some(kind) if kind.eq_ignore_ascii_case("EP") => Some(Short::Ep),
        Some(kind) if kind.eq_ignore_ascii_case("Single") => Some(Short::Single),
        _ => None,
    }
}

/// Several albums of an artist can have one name, as self-titled ones do, and a release is of
/// one of them: that of the year it names, else one that was asked for, else the album before
/// the EP or single of its name, and of those a monitored one that lacks files.
fn one_of_that_name(
    named: Vec<&Item>,
    year: Option<i32>,
    asked: &[i64],
    target: &DecisionTarget,
) -> Vec<i64> {
    let short: Vec<i64> = named.iter().filter(|a| short_of(a).is_some()).map(|a| a.id).collect();
    let mut named: Vec<i64> = named.iter().map(|a| a.id).collect();
    if named.len() < 2 {
        return named;
    }
    let of = |id: i64| target.items.iter().find(|i| i.id == id);
    if let Some(year) = year {
        // The year an album came out counts before the years it was released again.
        for first in [true, false] {
            let away = |id: &i64| {
                let album = of(*id)?;
                let dates = if first { album.air_date.as_slice() } else { &album.release_dates };
                dates.iter().map(|d| (d.year() - year).abs()).min()
            };
            if let Some(closest) = named.iter().filter_map(away).min().filter(|years| *years <= 1) {
                named.retain(|id| away(id) == Some(closest));
                break;
            }
        }
    }
    if named.iter().any(|id| asked.contains(id)) {
        named.retain(|id| asked.contains(id));
    }
    let wanted = |id: &i64| {
        let state = of(*id).map_or((true, true), |a| (!a.monitored, !a.has_missing_files));
        (short.contains(id), state)
    };
    named.into_iter().min_by_key(wanted).into_iter().collect()
}

/// Name of the command that reads the indexers' newest releases.
pub const RSS_SYNC: &str = "RssSync";

/// Reads the indexers' newest releases and grabs what the library wants.
#[derive(Debug, Clone)]
pub struct RssSyncCommand(pub ReleaseSearch);

#[async_trait::async_trait]
impl mediarr_core::commands::CommandHandler for RssSyncCommand {
    fn name(&self) -> &'static str {
        RSS_SYNC
    }

    fn exclusivity(&self) -> mediarr_core::commands::Exclusivity {
        mediarr_core::commands::Exclusivity::Type
    }

    /// An indexer lists its newest releases only, so what comes out while this waits is missed.
    fn takes_worker(&self) -> bool {
        false
    }

    async fn run(
        &self,
        ctx: &mediarr_core::commands::CommandContext,
        _body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let result = self.0.rss_sync(ctx).await.map_err(|e| e.to_string())?;
        let mut said = format!(
            "{} releases listed, {} of the library, {} grabbed",
            result.found,
            result.mapped,
            result.grabbed.len()
        );
        if result.stopped {
            said.push_str(", stopped before all were looked at");
        }
        Ok(Some(said))
    }
}

/// The protocol of a pushed release that did not give one, as its links tell it: a magnet link
/// or an info hash is a torrent, and so is a link to a `.torrent` file; a link to an `.nzb` file
/// is usenet. None when they do not tell.
fn pushed_protocol(
    pushed: &PushedRelease,
    download_url: Option<&str>,
    magnet: bool,
) -> Option<mediarr_indexers::model::Protocol> {
    use mediarr_indexers::model::Protocol;
    if magnet || pushed.info_hash.as_deref().is_some_and(|h| !h.trim().is_empty()) {
        return Some(Protocol::Torrent);
    }
    let url = download_url?.trim();
    if url.to_ascii_lowercase().starts_with("magnet:") {
        return Some(Protocol::Torrent);
    }
    let path = url.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    if path.ends_with(".torrent") {
        Some(Protocol::Torrent)
    } else if path.ends_with(".nzb") {
        Some(Protocol::Usenet)
    } else {
        None
    }
}
