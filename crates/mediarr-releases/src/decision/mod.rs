//! The decision engine: whether a release is wanted for a title, and in what order. A port of
//! upstream's `DownloadDecisionMaker`, its `IDownloadDecisionEngineSpecification`s and its
//! `DownloadDecisionComparer` (reference/*/src/NzbDrone.Core/DecisionEngine), for every kind.

pub mod compare;
pub mod downloads;
pub mod lookups;
pub mod settings;
pub mod specs;
pub mod terms;
pub mod upgradable;

use chrono::{DateTime, Duration, Utc};
use mediarr_indexers::model::{Protocol, Release};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub use compare::prioritize;
pub use lookups::{
    BlocklistLookup, DecisionLookups, DiskLookup, GrabRecord, HistoryLookup, QueueLookup, QueuedRelease,
    ReleaseParsing,
};
pub use settings::DecisionSettings;
pub use upgradable::{Upgradable, UpgradeRejection};

use crate::custom_formats::{CustomFormat, FormatInput, indexer_flag_bits, matching};
use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::parser::model::ParsedRelease;
use crate::profiles::{DelayProfile, QualityDefinition, QualityProfile, ReleaseProfile};
use crate::quality::{self, QualityModel};

/// Whether a rejected release may be taken later (upstream's `RejectionType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionRejectionKind)]
pub enum RejectionKind {
    /// The release will not be wanted as things stand.
    Permanent,
    /// The release may be wanted later: it is delayed, or something stands in the way for now.
    Temporary,
}

/// Why a release is not wanted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionRejection)]
pub struct Rejection {
    pub reason: String,
    pub kind: RejectionKind,
    /// The rule that rejected it, as upstream names its specification.
    #[schema(value_type = String)]
    pub spec: &'static str,
    /// Upstream's reason code (`DownloadRejectionReason`).
    #[schema(value_type = String)]
    pub code: &'static str,
}

/// When a rule runs: rules of a later group run only when the earlier groups rejected nothing
/// (upstream's `SpecificationPriority`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpecPriority {
    Default,
    Parsing,
    Database,
    Disk,
}

impl SpecPriority {
    /// The group: Default, Parsing and Database run together (all 0 upstream), Disk after.
    pub fn group(self) -> u8 {
        match self {
            SpecPriority::Default | SpecPriority::Parsing | SpecPriority::Database => 0,
            SpecPriority::Disk => 1,
        }
    }
}

/// How the releases being decided on were found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionSource)]
pub enum DecisionSource {
    /// The indexers' lists of new releases.
    Rss,
    /// A search Mediarr started on its own.
    Search,
    /// A search a person started.
    UserInvokedSearch,
    /// A search whose results a person picks from.
    InteractiveSearch,
    /// Sent to Mediarr from outside.
    ReleasePush,
}

/// What a search looked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", tag = "type")]
#[schema(as = DecisionSearchScope)]
pub enum SearchScope {
    /// The whole title (a film, a series, an artist), or some of its items.
    Title,
    /// One season of a series.
    #[serde(rename_all = "camelCase")]
    Season { season_number: i32 },
    /// One episode.
    #[serde(rename_all = "camelCase")]
    Episode { season_number: i32, episode_number: i32 },
    /// One episode of an anime, by absolute number; a season search asks for whole seasons.
    #[serde(rename_all = "camelCase")]
    AnimeEpisode { is_season_search: bool },
    /// One album.
    #[serde(rename_all = "camelCase")]
    Album { album_title: String },
}

/// The search the releases came from (upstream's `SearchCriteriaBase`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionSearch)]
pub struct SearchCriteria {
    pub title_id: i64,
    pub scope: SearchScope,
    /// A person started it.
    pub user_invoked: bool,
    /// A person picks from its results.
    pub interactive: bool,
    /// Only monitored items are wanted.
    pub monitored_only: bool,
    /// The items searched for.
    pub item_ids: Vec<i64>,
}

/// How a series numbers its episodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionSeriesType)]
pub enum SeriesType {
    #[default]
    Standard,
    Daily,
    Anime,
}

/// From when a film counts as available.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionMinimumAvailability)]
pub enum MinimumAvailability {
    Announced,
    InCinemas,
    Released,
}

impl MinimumAvailability {
    pub fn label(self) -> &'static str {
        match self {
            MinimumAvailability::Announced => "Announced",
            MinimumAvailability::InCinemas => "InCinemas",
            MinimumAvailability::Released => "Released",
        }
    }
}

/// A film's dates, for its availability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovieAvailability {
    pub minimum: MinimumAvailability,
    pub in_cinemas: Option<DateTime<Utc>>,
    pub physical_release: Option<DateTime<Utc>>,
    pub digital_release: Option<DateTime<Utc>>,
}

impl MovieAvailability {
    /// Upstream's `Movie.IsAvailable(delay)`.
    pub fn is_available(&self, now: DateTime<Utc>, delay_days: i32) -> bool {
        let date = match self.minimum {
            MinimumAvailability::Announced => return true,
            MinimumAvailability::InCinemas if self.in_cinemas.is_some() => self.in_cinemas,
            _ => match (self.physical_release, self.digital_release) {
                (Some(p), Some(d)) => Some(p.min(d)),
                (Some(p), None) => Some(p),
                (None, Some(d)) => Some(d),
                (None, None) => self.in_cinemas.map(|c| c + Duration::days(90)),
            },
        };
        match date {
            None => false,
            Some(date) => now >= date + Duration::days(i64::from(delay_days)),
        }
    }
}

/// One item of the title: an episode, an album.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TargetItem {
    pub id: i64,
    /// The season of an episode; 0 for specials and for other kinds.
    pub season_number: i32,
    /// The episode's number within its season.
    pub number: i32,
    /// The album's title.
    pub title: Option<String>,
    pub monitored: bool,
    /// When the episode aired or the album came out.
    pub air_date: Option<DateTime<Utc>>,
    /// Minutes, for an episode; 0 when unknown.
    pub runtime: i32,
    /// Seconds of the shortest and longest of an album's wanted releases; 0 when unknown.
    pub min_duration: i64,
    pub max_duration: i64,
    /// The dates of an album's wanted releases.
    pub release_dates: Vec<DateTime<Utc>>,
    /// The album's secondary types (Compilation, Live, ...).
    pub secondary_types: Vec<String>,
    /// Some of the album's tracks have no file.
    pub has_missing_files: bool,
}

/// The title releases are decided for.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DecisionTarget {
    pub title_id: i64,
    /// The tracked version of the title releases are for.
    pub version_id: Option<i64>,
    pub name: String,
    pub tags: Vec<i64>,
    pub monitored: bool,
    pub year: Option<i32>,
    pub original_language: Option<Language>,
    /// Minutes: the film's runtime, or the usual runtime of the series' episodes; 0 when unknown.
    pub runtime: i32,
    pub series_type: SeriesType,
    /// Where the title's files are.
    pub path: Option<String>,
    /// A film's dates.
    pub availability: Option<MovieAvailability>,
    /// Every item of the title.
    pub items: Vec<TargetItem>,
}

/// A file of the title already in the library.
#[derive(Debug, Clone, PartialEq)]
pub struct ExistingFile {
    pub id: i64,
    /// The items it holds; empty for a film.
    pub item_ids: Vec<i64>,
    pub quality: QualityModel,
    /// The custom formats it matches.
    pub formats: Vec<i64>,
    pub languages: Vec<Language>,
    pub release_group: Option<String>,
    pub date_added: DateTime<Utc>,
    /// Its full path.
    pub path: Option<String>,
}

/// A release held back by a delay profile.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingRelease {
    pub item_ids: Vec<i64>,
    pub published_at: Option<DateTime<Utc>>,
}

/// The indexer a release came from, with the settings the rules read.
#[derive(Debug, Clone, PartialEq, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionIndexer)]
pub struct CandidateIndexer {
    pub id: i64,
    pub name: String,
    /// Lower is preferred.
    pub priority: i32,
    pub tags: Vec<i64>,
    pub minimum_seeders: Option<i32>,
    /// Upstream flag bits of which a release needs at least one.
    pub required_flags: Vec<i32>,
    /// Days before an album's release date a release may be grabbed.
    pub early_release_limit: Option<i32>,
    /// Days after which a season's episodes are only taken as a season pack; 0 turns it off.
    pub season_search_maximum_single_episode_age: i32,
    /// The indexer is failing and is not used until then.
    pub blocked_till: Option<DateTime<Utc>>,
}

/// Where a series' numbering in a release came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionSceneMapping)]
pub struct SceneMappingInfo {
    /// `scene`, `tvdb`, `mixed` or `unknown`, possibly with `:` and a type.
    pub origin: String,
    pub comment: Option<String>,
}

/// A release to decide on, mapped to the title.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionCandidate)]
pub struct Candidate {
    pub release: Release,
    pub indexer: CandidateIndexer,
    pub protocol: Protocol,
    pub parsed: ParsedRelease,
    /// The languages the release is in, after the indexer's word and the title's language.
    pub languages: Vec<Language>,
    /// Neither the release nor its indexer names a language: `languages` is taken from the title.
    #[serde(skip)]
    pub languages_assumed: bool,
    /// The items of the title the release holds.
    pub item_ids: Vec<i64>,
    /// The container the indexer named (`iso`, `m2ts`, ...).
    pub container: Option<String>,
    pub scene_mapping: Option<SceneMappingInfo>,
    /// The custom formats it matches, by name.
    pub formats: Vec<CustomFormat>,
    /// Their score in the profile.
    pub format_score: i32,
    /// The scores of the release profiles' preferred terms its name contains, added up.
    pub preferred_score: i32,
}

/// The languages of a release or file of a title, with what its name leaves open filled in
/// (upstream's `AggregateLanguages`): one that names none is taken to be in the title's original
/// language, and `Original` stands for that language.
pub(crate) fn settled_languages(mut languages: Vec<Language>, original: Option<Language>) -> Vec<Language> {
    let original = original.unwrap_or(Language::UNKNOWN);
    if languages.iter().all(|l| *l == Language::UNKNOWN) {
        return vec![original];
    }
    if let Some(place) = languages.iter().position(|l| *l == Language::ORIGINAL) {
        // Beside the original language itself it says that there is another one, not which.
        languages[place] = if languages.contains(&original) { Language::UNKNOWN } else { original };
    }
    languages
}

impl Candidate {
    /// A candidate with its languages settled, and its custom formats matched and scored against
    /// the context.
    pub fn new(
        ctx: &DecisionContext,
        release: Release,
        indexer: CandidateIndexer,
        protocol: Protocol,
        parsed: ParsedRelease,
        languages: Vec<Language>,
        item_ids: Vec<i64>,
    ) -> Self {
        let mut candidate = Self {
            container: release.container.clone(),
            release,
            indexer,
            protocol,
            parsed,
            languages_assumed: languages.iter().all(|l| *l == Language::UNKNOWN),
            languages: settled_languages(languages, ctx.target.original_language),
            item_ids,
            scene_mapping: None,
            formats: Vec::new(),
            format_score: 0,
            preferred_score: 0,
        };
        candidate.preferred_score = ctx
            .release_profiles_for(candidate.indexer.id)
            .into_iter()
            .map(|p| terms::preferred_score(std::slice::from_ref(p), candidate.title()))
            .sum();
        candidate.match_formats(ctx);
        candidate
    }

    /// What custom formats look at in this release.
    pub fn format_input(&self, ctx: &DecisionContext) -> FormatInput {
        let bits = indexer_flag_bits(
            ctx.kind,
            &self.release.indexer_flags,
            self.release.download_volume_factor,
            self.release.upload_volume_factor,
        );
        FormatInput::from_release(
            &self.parsed,
            self.size(),
            bits,
            &self.languages,
            ctx.target.original_language,
            ctx.target.year,
        )
    }

    /// Matches and scores the custom formats again.
    pub fn match_formats(&mut self, ctx: &DecisionContext) {
        let input = self.format_input(ctx);
        self.formats = matching(&ctx.custom_formats, &input, ctx.kind).into_iter().cloned().collect();
        let ids: Vec<i64> = self.formats.iter().map(|f| f.id).collect();
        self.format_score = ctx.profile.format_score(&ids);
    }

    pub fn title(&self) -> &str {
        self.release.title.as_deref().unwrap_or(&self.parsed.release_title)
    }

    /// Bytes; 0 when the indexer did not say.
    pub fn size(&self) -> i64 {
        self.release.size.unwrap_or(0)
    }

    pub fn age(&self, now: DateTime<Utc>) -> Duration {
        self.release.publish_date.map_or(Duration::zero(), |p| now - p)
    }

    pub fn age_minutes(&self, now: DateTime<Utc>) -> f64 {
        self.age(now).num_milliseconds() as f64 / 60_000.0
    }

    pub fn format_names(&self) -> String {
        self.formats.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ")
    }
}

/// A release with what the engine decided.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DecisionOutcome)]
pub struct Decision {
    pub candidate: Candidate,
    pub rejections: Vec<Rejection>,
}

impl Decision {
    pub fn approved(&self) -> bool {
        self.rejections.is_empty()
    }

    /// Rejected, but only for now.
    pub fn temporarily_rejected(&self) -> bool {
        !self.rejections.is_empty() && self.rejections.iter().all(|r| r.kind == RejectionKind::Temporary)
    }

    pub fn permanently_rejected(&self) -> bool {
        self.rejections.iter().any(|r| r.kind == RejectionKind::Permanent)
    }
}

/// Everything the rules read about the title and its surroundings.
#[derive(Debug, Clone)]
pub struct DecisionContext {
    pub kind: ReleaseKind,
    pub media_type: String,
    pub profile: QualityProfile,
    pub definitions: Vec<QualityDefinition>,
    pub custom_formats: Vec<CustomFormat>,
    /// The release profiles for the title's tags.
    pub release_profiles: Vec<ReleaseProfile>,
    /// The delay profiles for the title's tags; the best one applies.
    pub delay_profiles: Vec<DelayProfile>,
    pub settings: DecisionSettings,
    /// Finished downloads are imported by themselves.
    pub completed_download_handling: bool,
    pub target: DecisionTarget,
    /// The title's files in the library (of the target version).
    pub files: Vec<ExistingFile>,
    /// Releases of the title held back by a delay profile.
    pub pending: Vec<PendingRelease>,
    pub source: DecisionSource,
    /// The search the releases came from; none for RSS and pushed releases.
    pub search: Option<SearchCriteria>,
    pub now: DateTime<Utc>,
    pub lookups: DecisionLookups,
}

impl DecisionContext {
    /// Upstream's `DelayProfileService.BestForTags`: the first by order of the profiles with a
    /// tag of the title or without tags.
    pub fn delay_profile(&self) -> DelayProfile {
        self.delay_profiles
            .iter()
            .filter(|d| d.tags.is_empty() || d.tags.iter().any(|t| self.target.tags.contains(t)))
            .min_by_key(|d| d.order)
            .cloned()
            .unwrap_or_else(|| DelayProfile::default_for(&self.media_type))
    }

    /// The enabled release profiles that apply to an indexer.
    pub fn release_profiles_for(&self, indexer_id: i64) -> Vec<&ReleaseProfile> {
        self.release_profiles
            .iter()
            .filter(|p| p.enabled && p.indexer_id.is_none_or(|i| i == 0 || i == indexer_id))
            .collect()
    }

    /// The minimum, maximum and preferred size of a quality (MB per minute, or kbps for
    /// music), from the definitions or else the kind's defaults.
    pub fn size_limits(&self, quality_id: i32) -> (Option<f64>, Option<f64>, Option<f64>) {
        if let Some(d) = self.definitions.iter().find(|d| d.quality == quality_id) {
            return (d.min_size, d.max_size, d.preferred_size);
        }
        quality::default_definitions(self.kind)
            .into_iter()
            .find(|d| d.quality.id == quality_id)
            .map_or((None, None, None), |d| (Some(d.min_size), d.max_size, d.preferred_size))
    }

    pub fn upgradable(&self) -> Upgradable<'_> {
        Upgradable::new(self.kind, &self.profile, self.settings.download_propers_and_repacks)
    }

    pub fn user_invoked(&self) -> bool {
        self.search.as_ref().is_some_and(|s| s.user_invoked)
    }
}

/// Decides on each candidate: every rule of the kind runs, in groups by priority; a group
/// runs only when the ones before it rejected nothing.
pub async fn evaluate(ctx: &DecisionContext, candidates: Vec<Candidate>) -> Vec<Decision> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let known = specs::Known::fetch(ctx).await;
    let mut decisions = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let rejections = specs::run(ctx, &candidate, &known).await;
        decisions.push(Decision { candidate, rejections });
    }
    decisions
}
