//! The rules (upstream's `IDownloadDecisionEngineSpecification`s), each ported from the kind's
//! upstream application, with upstream's reasons and reason codes.

use std::sync::{Arc, OnceLock};

use chrono::{DateTime, Datelike, Duration, Utc};
use mediarr_indexers::cardigann::regexes;
use mediarr_indexers::model::{IndexerFlag, Protocol};
use unicode_normalization::UnicodeNormalization;

use super::upgradable::{Upgradable, UpgradeRejection};
use super::{
    Candidate, DecisionContext, DecisionSource, ExistingFile, GrabRecord, Rejection, RejectionKind,
    SearchCriteria, SearchScope, SeriesType, SpecPriority, TargetItem, settled_languages, terms,
};
use crate::custom_formats::{FormatInput, indexer_flag_bits, matching};
use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::quality::{self, ProperDownloadType, QualityModel};

const MEGABYTE: i64 = 1024 * 1024;

/// What a rule found wrong: upstream's reason code and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reject {
    pub code: &'static str,
    pub reason: String,
}

/// What a rule says: nothing, a rejection, or that it could not tell (a lookup failed).
pub type Check = Result<Option<Reject>, String>;

fn reject(code: &'static str, reason: impl Into<String>) -> Check {
    Ok(Some(Reject { code, reason: reason.into() }))
}

fn accept() -> Check {
    Ok(None)
}

/// Upstream's `SizeSuffix`: `1.5 GB`.
pub fn size_suffix(bytes: i64) -> String {
    const UNITS: [&str; 7] = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 0 {
        return format!("-{}", size_suffix(bytes.saturating_neg()));
    }
    if bytes == 0 {
        return "0 B".into();
    }
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    format!("{size:.1} {}", UNITS[unit])
}

fn revision_text(q: &QualityModel) -> String {
    if q.revision.real > 0 {
        format!("v{} Real:{}", q.revision.version, q.revision.real)
    } else {
        format!("v{}", q.revision.version)
    }
}

fn languages_text(languages: &[Language]) -> String {
    languages.iter().map(|l| l.name()).collect::<Vec<_>>().join(", ")
}

/// A queued or grabbed release, read again: its quality and custom formats.
#[derive(Debug, Clone)]
pub struct KnownRelease {
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    pub quality: QualityModel,
    pub score: i32,
    pub format_names: String,
    pub failed_pending: bool,
    pub grab: Option<GrabRecord>,
}

/// The queue and the grab history of the title, fetched once per evaluation.
#[derive(Debug, Clone)]
pub struct Known {
    pub queue: Result<Vec<KnownRelease>, String>,
    pub grabs: Result<Vec<KnownRelease>, String>,
}

/// Reads a release known only by its title and what was stored with it.
fn resolve(
    ctx: &DecisionContext,
    title: &str,
    stored_quality: Option<&str>,
    size: i64,
    language_names: &[String],
    flag_names: &[String],
) -> (QualityModel, Vec<i64>, String) {
    let kind = ctx.kind;
    let parsed = ctx.lookups.parser.parse(kind, title);
    let mut model = parsed.as_ref().map_or_else(|| QualityModel::unknown(kind), |p| p.quality);
    if let Some(found) = stored_quality
        .and_then(|name| quality::catalog(kind).iter().find(|q| q.name.eq_ignore_ascii_case(name)))
    {
        model.quality = *found;
    }
    let mut languages: Vec<Language> = language_names.iter().filter_map(|n| Language::by_name(n)).collect();
    if languages.is_empty()
        && let Some(p) = &parsed
    {
        languages = p.languages.clone();
    }
    let languages = settled_languages(languages, ctx.target.original_language);
    let flags: Vec<IndexerFlag> = flag_names.iter().filter_map(|n| IndexerFlag::by_name(n)).collect();
    let bits = indexer_flag_bits(kind, &flags, None, None);
    let mut input = match &parsed {
        Some(p) => FormatInput::from_release(
            p,
            size,
            bits,
            &languages,
            ctx.target.original_language,
            ctx.target.year,
        ),
        None => FormatInput {
            release_title: title.to_string(),
            filename: None,
            original_filename: None,
            size,
            indexer_flags: bits,
            languages,
            original_language: ctx.target.original_language,
            year: ctx.target.year,
            quality: None,
            release_group: None,
            edition: None,
            release_type: Default::default(),
        },
    };
    input.quality = Some(model.quality);
    let formats = matching(&ctx.custom_formats, &input, kind);
    let names = formats.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ");
    (model, formats.iter().map(|f| f.id).collect(), names)
}

impl Known {
    pub async fn fetch(ctx: &DecisionContext) -> Self {
        let title_id = ctx.target.title_id;
        let queue = ctx
            .lookups
            .queue
            .queued(&ctx.media_type, title_id)
            .await
            .map(|items| {
                items
                    .into_iter()
                    .map(|q| {
                        let (quality, formats, format_names) = resolve(
                            ctx,
                            &q.title,
                            q.quality.as_deref(),
                            q.size,
                            &q.languages,
                            &q.indexer_flags,
                        );
                        KnownRelease {
                            version_id: q.version_id,
                            item_ids: q.item_ids,
                            quality,
                            score: ctx.profile.format_score(&formats),
                            format_names,
                            failed_pending: q.failed_pending,
                            grab: None,
                        }
                    })
                    .collect()
            })
            .map_err(|e| e.to_string());
        let grabs = ctx
            .lookups
            .history
            .grabs(&ctx.media_type, title_id)
            .await
            .map(|items| {
                items
                    .into_iter()
                    .map(|g| {
                        let (quality, formats, format_names) = resolve(
                            ctx,
                            &g.source_title,
                            g.quality.as_deref(),
                            g.size,
                            &g.languages,
                            &g.indexer_flags,
                        );
                        KnownRelease {
                            version_id: g.version_id,
                            item_ids: g.item_ids.clone(),
                            quality,
                            score: ctx.profile.format_score(&formats),
                            format_names,
                            failed_pending: false,
                            grab: Some(g),
                        }
                    })
                    .collect()
            })
            .map_err(|e| e.to_string());
        Self { queue, grabs }
    }
}

/// Files a release would replace that are compared with it as one.
struct Replaced<'a> {
    files: Vec<&'a ExistingFile>,
    qualities: Vec<QualityModel>,
    score: i32,
}

/// One candidate under the rules.
#[derive(Debug)]
pub struct Subject<'a> {
    pub ctx: &'a DecisionContext,
    pub c: &'a Candidate,
    pub known: &'a Known,
}

impl Subject<'_> {
    fn kind(&self) -> ReleaseKind {
        self.ctx.kind
    }

    fn quality(&self) -> &QualityModel {
        &self.c.parsed.quality
    }

    fn upg(&self) -> Upgradable<'_> {
        self.ctx.upgradable()
    }

    fn propers(&self) -> ProperDownloadType {
        self.ctx.settings.download_propers_and_repacks
    }

    fn covers(&self, item_ids: &[i64]) -> bool {
        item_ids.iter().any(|i| self.c.item_ids.contains(i))
    }

    /// The files the release would replace: the film's file, or the files holding its items.
    fn files(&self) -> Vec<&ExistingFile> {
        match self.kind() {
            ReleaseKind::Movie => self.ctx.files.iter().collect(),
            _ => self.ctx.files.iter().filter(|f| self.covers(&f.item_ids)).collect(),
        }
    }

    /// What the release is compared with to tell whether it is an upgrade: each file by itself,
    /// and for music all files of an album together. An album that lacks tracks is left out,
    /// because a release that completes it is wanted.
    fn replaced(&self) -> Vec<Replaced<'_>> {
        if self.kind() != ReleaseKind::Music {
            return self
                .files()
                .into_iter()
                .map(|file| Replaced {
                    qualities: vec![file.quality],
                    score: self.file_score(file),
                    files: vec![file],
                })
                .collect();
        }
        let mut out = Vec::new();
        for album in self.covered().into_iter().filter(|a| !a.has_missing_files) {
            let files: Vec<&ExistingFile> =
                self.ctx.files.iter().filter(|f| f.item_ids.contains(&album.id)).collect();
            let mut qualities: Vec<QualityModel> = Vec::new();
            for file in &files {
                if !qualities.iter().any(|q| q.same(&file.quality)) {
                    qualities.push(file.quality);
                }
            }
            // The score in the middle is the album's. One track whose own name matches a format,
            // or misses one, must not decide: the album would be fetched for it again and again.
            let mut scores: Vec<i32> = files.iter().map(|f| self.file_score(f)).collect();
            scores.sort_unstable();
            if let Some(score) = scores.get(scores.len() / 2).copied() {
                out.push(Replaced { files, qualities, score });
            }
        }
        out
    }

    /// The items the release holds, in order.
    fn covered(&self) -> Vec<&TargetItem> {
        let mut items: Vec<&TargetItem> =
            self.ctx.target.items.iter().filter(|i| self.c.item_ids.contains(&i.id)).collect();
        items.sort_by_key(|i| (i.season_number, i.number, i.id));
        items
    }

    fn file_score(&self, file: &ExistingFile) -> i32 {
        self.ctx.profile.format_score(&file.formats)
    }

    fn file_format_names(&self, file: &ExistingFile) -> String {
        self.ctx
            .custom_formats
            .iter()
            .filter(|f| file.formats.contains(&f.id))
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn title_word(&self) -> &'static str {
        match self.kind() {
            ReleaseKind::Movie => "movie",
            ReleaseKind::Episode => "series",
            ReleaseKind::Music => "artist",
        }
    }

    /// Whether a known release is for the same thing as the candidate.
    fn same_target(&self, known: &KnownRelease) -> bool {
        let same_version = match (known.version_id, self.ctx.target.version_id) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        same_version && (self.kind() == ReleaseKind::Movie || self.covers(&known.item_ids))
    }
}

/// One rule.
pub struct Spec {
    pub name: &'static str,
    pub priority: SpecPriority,
    pub kind: RejectionKind,
    /// The kinds it applies to; empty for all.
    pub kinds: &'static [ReleaseKind],
    pub check: fn(&Subject<'_>) -> Check,
}

impl std::fmt::Debug for Spec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spec").field("name", &self.name).field("priority", &self.priority).finish()
    }
}

const MOVIE: &[ReleaseKind] = &[ReleaseKind::Movie];
const EPISODE: &[ReleaseKind] = &[ReleaseKind::Episode];
const MUSIC: &[ReleaseKind] = &[ReleaseKind::Music];
const VIDEO: &[ReleaseKind] = &[ReleaseKind::Movie, ReleaseKind::Episode];
const ALL: &[ReleaseKind] = &[];

use RejectionKind::{Permanent, Temporary};
use SpecPriority::{Database, Default as Normal};

/// Every rule that needs no lookup of its own, of every kind.
pub const SPECS: &[Spec] = &[
    Spec {
        name: "AcceptableSizeSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: ALL,
        check: acceptable_size,
    },
    Spec {
        name: "AlreadyImportedSpecification",
        priority: Database,
        kind: Permanent,
        kinds: ALL,
        check: already_imported,
    },
    Spec {
        name: "BlockedIndexerSpecification",
        priority: Database,
        kind: Temporary,
        kinds: ALL,
        check: blocked_indexer,
    },
    Spec {
        name: "CustomFormatAllowedbyProfileSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: ALL,
        check: custom_format_allowed,
    },
    Spec { name: "DelaySpecification", priority: Database, kind: Temporary, kinds: ALL, check: delay },
    Spec { name: "HistorySpecification", priority: Database, kind: Permanent, kinds: ALL, check: history },
    Spec {
        name: "IndexerTagSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: ALL,
        check: indexer_tag,
    },
    Spec {
        name: "MaximumSizeSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: ALL,
        check: maximum_size,
    },
    Spec {
        name: "MinimumAgeSpecification",
        priority: Normal,
        kind: Temporary,
        kinds: ALL,
        check: minimum_age,
    },
    Spec { name: "MonitoredSpecification", priority: Normal, kind: Permanent, kinds: ALL, check: monitored },
    Spec { name: "NotSampleSpecification", priority: Normal, kind: Permanent, kinds: ALL, check: not_sample },
    Spec { name: "ProperSpecification", priority: Normal, kind: Permanent, kinds: ALL, check: proper },
    Spec { name: "ProtocolSpecification", priority: Normal, kind: Permanent, kinds: ALL, check: protocol },
    Spec {
        name: "QualityAllowedByProfileSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: ALL,
        check: quality_allowed,
    },
    Spec { name: "QueueSpecification", priority: Normal, kind: Permanent, kinds: ALL, check: queue },
    Spec { name: "RawDiskSpecification", priority: Normal, kind: Permanent, kinds: ALL, check: raw_disk },
    Spec {
        name: "ReleaseRestrictionsSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: ALL,
        check: release_restrictions,
    },
    Spec { name: "RepackSpecification", priority: Database, kind: Permanent, kinds: ALL, check: repack },
    Spec { name: "RetentionSpecification", priority: Normal, kind: Permanent, kinds: ALL, check: retention },
    Spec {
        name: "TorrentSeedingSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: ALL,
        check: torrent_seeding,
    },
    Spec {
        name: "UpgradeAllowedSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: ALL,
        check: upgrade_allowed,
    },
    Spec {
        name: "UpgradeDiskSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: ALL,
        check: upgrade_disk,
    },
    // Films and episodes.
    Spec { name: "PendingSpecification", priority: Database, kind: Temporary, kinds: VIDEO, check: pending },
    // Films.
    Spec {
        name: "AvailabilitySpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MOVIE,
        check: availability,
    },
    Spec {
        name: "HardcodeSubsSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MOVIE,
        check: hardcode_subs,
    },
    Spec { name: "LanguageSpecification", priority: Normal, kind: Permanent, kinds: MOVIE, check: language },
    Spec { name: "MovieSpecification", priority: Normal, kind: Permanent, kinds: MOVIE, check: same_title },
    Spec {
        name: "RequiredIndexerFlagsSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MOVIE,
        check: required_indexer_flags,
    },
    // Episodes.
    Spec {
        name: "AnimeVersionUpgradeSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: anime_version_upgrade,
    },
    Spec {
        name: "EpisodeRequestedSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: episode_requested,
    },
    Spec {
        name: "FullSeasonSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: full_season,
    },
    Spec {
        name: "MultiSeasonSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: multi_season,
    },
    Spec {
        name: "SameEpisodesGrabSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: same_items_grab,
    },
    Spec {
        name: "SceneMappingSpecification",
        priority: Normal,
        kind: Temporary,
        kinds: EPISODE,
        check: scene_mapping,
    },
    Spec {
        name: "SeasonMatchSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: season_match,
    },
    Spec {
        name: "SeasonPackOnlySpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: season_pack_only,
    },
    Spec {
        name: "SeriesSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: same_title,
    },
    Spec {
        name: "SingleEpisodeSearchMatchSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: single_episode_search_match,
    },
    Spec {
        name: "SplitEpisodeSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: EPISODE,
        check: split_episode,
    },
    // Music.
    Spec {
        name: "AlbumRequestedSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MUSIC,
        check: album_requested,
    },
    Spec { name: "ArtistSpecification", priority: Normal, kind: Permanent, kinds: MUSIC, check: same_title },
    Spec {
        name: "CutoffSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MUSIC,
        check: album_cutoff,
    },
    Spec {
        name: "DiscographySpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MUSIC,
        check: discography,
    },
    Spec {
        name: "EarlyReleaseSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MUSIC,
        check: early_release,
    },
    Spec {
        name: "SameTracksGrabSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MUSIC,
        check: same_items_grab,
    },
    Spec {
        name: "SingleAlbumSearchMatchSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MUSIC,
        check: single_album_search_match,
    },
    Spec {
        name: "YearMatchSpecification",
        priority: Normal,
        kind: Permanent,
        kinds: MUSIC,
        check: year_match,
    },
];

fn applies(spec_kinds: &[ReleaseKind], kind: ReleaseKind) -> bool {
    spec_kinds.is_empty() || spec_kinds.contains(&kind)
}

fn rejection(name: &'static str, kind: RejectionKind, check: Check) -> Option<Rejection> {
    match check {
        Ok(None) => None,
        Ok(Some(r)) => Some(Rejection { reason: r.reason, kind, spec: name, code: r.code }),
        Err(error) => {
            tracing::warn!(spec = name, %error, "a decision rule could not run");
            Some(Rejection {
                reason: format!("Unexpected error processing release: {error}"),
                kind: RejectionKind::Temporary,
                spec: name,
                code: "Error",
            })
        }
    }
}

/// Runs every rule of the kind on a candidate, by priority group.
pub async fn run(ctx: &DecisionContext, c: &Candidate, known: &Known) -> Vec<Rejection> {
    // Upstream's DownloadDecisionMaker refuses a release it could not map before any rule runs.
    if c.item_ids.is_empty() {
        match ctx.kind {
            ReleaseKind::Episode => {
                return vec![Rejection {
                    reason: "Unable to identify correct episode(s) using release name and scene mappings"
                        .into(),
                    kind: RejectionKind::Permanent,
                    spec: "DownloadDecisionMaker",
                    code: "UnknownEpisode",
                }];
            }
            ReleaseKind::Music => {
                return vec![Rejection {
                    reason: "Unable to parse albums from release name".into(),
                    kind: RejectionKind::Permanent,
                    spec: "DownloadDecisionMaker",
                    code: "UnknownAlbum",
                }];
            }
            ReleaseKind::Movie => {}
        }
    }
    let subject = Subject { ctx, c, known };
    let mut rejections: Vec<Rejection> = SPECS
        .iter()
        .filter(|s| s.priority.group() == 0 && applies(s.kinds, ctx.kind))
        .filter_map(|s| rejection(s.name, s.kind, (s.check)(&subject)))
        .collect();
    if let Some(r) = rejection("BlocklistSpecification", RejectionKind::Permanent, blocklist(&subject).await)
    {
        rejections.push(r);
    }
    if !rejections.is_empty() {
        return rejections;
    }
    if let Some(r) = rejection("FreeSpaceSpecification", RejectionKind::Permanent, free_space(&subject).await)
    {
        rejections.push(r);
    }
    if let Some(r) =
        rejection("DeletedFileSpecification", RejectionKind::Temporary, deleted_file(&subject).await)
    {
        rejections.push(r);
    }
    rejections
}

// ----- rules with lookups -------------------------------------------------------------------

async fn blocklist(s: &Subject<'_>) -> Check {
    match s.ctx.lookups.blocklist.is_blocked(&s.ctx.media_type, s.ctx.target.title_id, s.c).await {
        Ok(true) => reject("Blocklisted", "Release is blocklisted"),
        Ok(false) => accept(),
        Err(e) => Err(e.to_string()),
    }
}

async fn free_space(s: &Subject<'_>) -> Check {
    if s.ctx.settings.skip_free_space_check {
        return accept();
    }
    let Some(path) = s.ctx.target.path.as_deref() else { return accept() };
    let Some(free) = s.ctx.lookups.disk.free_space(path).await else { return accept() };
    let minimum = s.ctx.settings.minimum_free_space.saturating_mul(MEGABYTE);
    let remaining = i64::try_from(free).unwrap_or(i64::MAX).saturating_sub(s.c.size());
    if remaining <= 0 {
        return reject("MinimumFreeSpace", "Importing after download will exceed available disk space");
    }
    if remaining < minimum {
        return reject(
            "MinimumFreeSpace",
            format!(
                "Not enough free space ({}) to import after download: {}. (Settings: Media Management: Minimum Free Space)",
                size_suffix(minimum),
                size_suffix(remaining)
            ),
        );
    }
    accept()
}

async fn deleted_file(s: &Subject<'_>) -> Check {
    if !s.ctx.settings.auto_unmonitor_previously_downloaded || s.ctx.search.is_some() {
        return accept();
    }
    let mut missing = false;
    for file in s.files() {
        if let Some(path) = file.path.as_deref()
            && !s.ctx.lookups.disk.file_exists(path).await
        {
            tracing::debug!(path, "a file of the title is missing from disk");
            missing = true;
        }
    }
    if !missing {
        return accept();
    }
    match s.kind() {
        ReleaseKind::Movie => reject("MovieNotMonitored", "Movie is not monitored"),
        ReleaseKind::Episode => reject("SeriesNotMonitored", "Series is not monitored"),
        ReleaseKind::Music => reject("ArtistNotMonitored", "Artist is not monitored"),
    }
}

// ----- rules of every kind ------------------------------------------------------------------

fn acceptable_size(s: &Subject<'_>) -> Check {
    let size = s.c.size();
    if s.kind() == ReleaseKind::Episode && s.c.parsed.episode.as_ref().is_some_and(|e| e.special) {
        return accept();
    }
    if size == 0 {
        return accept();
    }
    let (min, max, _) = s.ctx.size_limits(s.quality().quality.id);
    match s.kind() {
        ReleaseKind::Movie => {
            let runtime = if s.ctx.target.runtime == 0 { 110 } else { s.ctx.target.runtime };
            check_size_per_minute(size, min, max, i64::from(runtime), &s.ctx.target.name)
        }
        ReleaseKind::Episode => {
            let covered = s.covered();
            let mut series_runtime = s.ctx.target.runtime;
            if series_runtime == 0
                && let Some(first_season) =
                    s.ctx.target.items.iter().map(|i| i.season_number).filter(|n| *n > 0).min()
                && let Some(pilot) = s
                    .ctx
                    .target
                    .items
                    .iter()
                    .filter(|i| i.season_number == first_season)
                    .min_by_key(|i| (i.number, i.id))
                && covered.first().is_some_and(|e| e.season_number == pilot.season_number)
            {
                let publish = s.c.release.publish_date.unwrap_or(s.ctx.now);
                let grace_end = pilot.air_date.unwrap_or(publish) + Duration::hours(24);
                if covered.iter().all(|e| e.air_date.is_none_or(|a| a < grace_end)) {
                    series_runtime = 45;
                }
            }
            let runtime: i64 = covered
                .iter()
                .map(|e| i64::from(if e.runtime > 0 { e.runtime } else { series_runtime }))
                .sum();
            if runtime == 0 {
                return reject(
                    "UnknownRuntime",
                    "Runtime of all episodes is 0, unable to validate size until it is available",
                );
            }
            let label = if covered.len() == 1 {
                format!("{runtime}min")
            } else {
                format!("{}x {runtime}min", covered.len())
            };
            check_size_per_minute(size, min, max, runtime, &label)
        }
        ReleaseKind::Music => {
            let covered = s.covered();
            let min_duration: i64 = covered.iter().map(|a| a.min_duration).sum();
            let max_duration: i64 = covered.iter().map(|a| a.max_duration).sum();
            // Kilobits per second, as bytes: 128 bytes a kilobit.
            if let Some(min) = min {
                if max_duration == 0 {
                    return reject(
                        "UnknownRuntime",
                        "Album duration is 0, unable to validate size until it is available",
                    );
                }
                let minimum = (min * 128.0) as i64 * min_duration;
                if size < minimum {
                    return reject(
                        "BelowMinimumSize",
                        format!(
                            "{} is smaller than minimum allowed {} (for {min_duration}sec)",
                            size_suffix(size),
                            size_suffix(minimum)
                        ),
                    );
                }
            }
            match max {
                None | Some(0.0) => accept(),
                Some(_) if max_duration == 0 => reject(
                    "UnknownRuntime",
                    "Album duration is 0, unable to validate size until it is available",
                ),
                Some(m) => {
                    let maximum = (m * 128.0) as i64 * max_duration;
                    if size > maximum {
                        return reject(
                            "AboveMaximumSize",
                            format!(
                                "{} is larger than maximum allowed {} (for {max_duration}sec)",
                                size_suffix(size),
                                size_suffix(maximum)
                            ),
                        );
                    }
                    accept()
                }
            }
        }
    }
}

/// Size against a quality definition in megabytes a minute.
fn check_size_per_minute(size: i64, min: Option<f64>, max: Option<f64>, runtime: i64, label: &str) -> Check {
    if let Some(min) = min {
        let minimum = ((min * MEGABYTE as f64) as i64).saturating_mul(runtime);
        if size < minimum {
            return reject(
                "BelowMinimumSize",
                format!(
                    "{} is smaller than minimum allowed {} (for {label})",
                    size_suffix(size),
                    size_suffix(minimum)
                ),
            );
        }
    }
    match max {
        Some(max) if max != 0.0 => {
            if runtime == 0 {
                return reject(
                    "UnknownRuntime",
                    "Movie runtime is 0, unable to validate size until it is available",
                );
            }
            let maximum = ((max * MEGABYTE as f64) as i64).saturating_mul(runtime);
            if size > maximum {
                return reject(
                    "AboveMaximumSize",
                    format!(
                        "{} is larger than maximum allowed {} (for {label})",
                        size_suffix(size),
                        size_suffix(maximum)
                    ),
                );
            }
            accept()
        }
        _ => accept(),
    }
}

fn already_imported(s: &Subject<'_>) -> Check {
    if !s.ctx.completed_download_handling {
        return accept();
    }
    let grabs = s.known.grabs.as_ref().map_err(Clone::clone)?;
    // Per film, or per item the release holds that has a file.
    let scopes: Vec<Option<i64>> = match s.kind() {
        ReleaseKind::Movie => vec![None],
        _ => s
            .covered()
            .iter()
            .filter(|i| s.ctx.files.iter().any(|f| f.item_ids.contains(&i.id)))
            .map(|i| Some(i.id))
            .collect(),
    };
    for scope in scopes {
        let files: Vec<&ExistingFile> = match scope {
            None => s.ctx.files.iter().collect(),
            Some(item) => s.ctx.files.iter().filter(|f| f.item_ids.contains(&item)).collect(),
        };
        if files.is_empty() {
            continue;
        }
        let last = grabs.iter().find(|g| {
            s.same_target(g) && scope.is_none_or(|item| g.item_ids.contains(&item)) && g.grab.is_some()
        });
        let Some(last) = last else { continue };
        let Some(grab) = &last.grab else { continue };
        if !grab.imported {
            continue;
        }
        // Mediarr does not keep the imported quality apart from the file's: when a file holds
        // the quality the grab claimed, the import matched it.
        if files.iter().any(|f| f.quality.quality.id == last.quality.quality.id) {
            continue;
        }
        if s.c.protocol == Protocol::Torrent
            && let Some(hash) = s.c.release.info_hash.as_deref().filter(|h| !h.is_empty())
        {
            let same = grab.download_id.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(hash))
                || grab.info_hash.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(hash));
            if same {
                return reject(
                    "AlreadyImportedSameHash",
                    "Has same torrent hash as a grabbed and imported release",
                );
            }
        }
        if s.c.title().to_lowercase() == grab.source_title.to_lowercase() {
            return reject(
                "AlreadyImportedSameName",
                "Has same release name as a grabbed and imported release",
            );
        }
    }
    accept()
}

fn blocked_indexer(s: &Subject<'_>) -> Check {
    match s.c.indexer.blocked_till {
        Some(till) if till > s.ctx.now => reject(
            "IndexerDisabled",
            format!(
                "Indexer {} is blocked till {} due to failures, cannot grab release.",
                s.c.indexer.name,
                till.format("%Y-%m-%d %H:%M:%S")
            ),
        ),
        _ => accept(),
    }
}

fn custom_format_allowed(s: &Subject<'_>) -> Check {
    let min = s.ctx.profile.min_format_score;
    if s.c.format_score < min {
        let what = match s.kind() {
            ReleaseKind::Movie => "Movie's",
            ReleaseKind::Episode => "Series'",
            ReleaseKind::Music => "Artist's",
        };
        return reject(
            "CustomFormatMinimumScore",
            format!(
                "Custom Formats {} have score {} below {what} profile minimum {min}",
                s.c.format_names(),
                s.c.format_score
            ),
        );
    }
    accept()
}

fn delay(s: &Subject<'_>) -> Check {
    if s.ctx.user_invoked() {
        return accept();
    }
    let profile = s.ctx.delay_profile();
    let delay = profile.delay(s.c.protocol);
    let preferred = s.c.protocol == profile.preferred_protocol;
    if delay == 0 {
        return accept();
    }
    let upg = s.upg();
    if preferred {
        match s.kind() {
            ReleaseKind::Movie => {
                if let Some(file) = s.files().first()
                    && upg
                        .is_upgradable(&file.quality, s.file_score(file), s.quality(), s.c.format_score)
                        .is_none()
                    && upg.is_revision_upgrade(&file.quality, s.quality())
                {
                    return accept();
                }
            }
            // For episodes this is only so where propers are to be preferred and upgraded to;
            // for albums it always is.
            kind if kind == ReleaseKind::Music || s.propers() == ProperDownloadType::PreferAndUpgrade => {
                for file in s.files() {
                    let same_quality = s.ctx.profile.compare_qualities(
                        s.quality().quality.id,
                        file.quality.quality.id,
                        false,
                    ) == std::cmp::Ordering::Equal;
                    if same_quality && s.quality().revision.compare(&file.quality.revision).is_gt() {
                        return accept();
                    }
                }
            }
            _ => {}
        }
    }
    if profile.bypass_if_highest_quality
        && let Some(best) = s.ctx.profile.last_allowed()
        && s.ctx.profile.compare_qualities(s.quality().quality.id, best, false).is_ge()
        && preferred
    {
        return accept();
    }
    if profile.bypass_if_above_custom_format_score
        && s.c.format_score >= profile.minimum_custom_format_score
        && preferred
    {
        return accept();
    }
    let delay_minutes = f64::from(delay);
    let oldest = s
        .ctx
        .pending
        .iter()
        .filter(|p| s.kind() == ReleaseKind::Movie || s.covers(&p.item_ids))
        .filter_map(|p| p.published_at)
        .min();
    if let Some(oldest) = oldest
        && (s.ctx.now - oldest).num_milliseconds() as f64 / 60_000.0 > delay_minutes
    {
        return accept();
    }
    if s.c.age_minutes(s.ctx.now) < delay_minutes {
        return reject("MinimumAgeDelay", "Waiting for better quality release");
    }
    accept()
}

fn history(s: &Subject<'_>) -> Check {
    if s.ctx.search.is_some() {
        return accept();
    }
    let grabs = s.known.grabs.as_ref().map_err(Clone::clone)?;
    let cdh = s.ctx.completed_download_handling;
    let upg = s.upg();
    let scopes: Vec<Option<i64>> = match s.kind() {
        ReleaseKind::Movie => vec![None],
        _ => s.c.item_ids.iter().copied().map(Some).collect(),
    };
    for scope in scopes {
        let most_recent =
            grabs.iter().find(|g| s.same_target(g) && scope.is_none_or(|i| g.item_ids.contains(&i)));
        let Some(recent_grab) = most_recent else { continue };
        let Some(grab) = &recent_grab.grab else { continue };
        // The most recent event is the grab only while nothing happened after it.
        if grab.finished {
            continue;
        }
        let recent = grab.grabbed_at > s.ctx.now - Duration::hours(12);
        if !recent && cdh {
            continue;
        }
        let q = &recent_grab.quality;
        let cutoff_unmet = upg.cutoff_not_met(q, recent_grab.score, Some(s.quality()));
        if !cutoff_unmet {
            if recent {
                return reject(
                    "HistoryRecentCutoffMet",
                    format!("Recent grab event in history already meets cutoff: {q}"),
                );
            }
            return reject(
                "HistoryCdhDisabledCutoffMet",
                format!("CDH is disabled and grab event in history already meets cutoff: {q}"),
            );
        }
        let who = if recent { "Recent" } else { "CDH is disabled and" };
        let profile = &s.ctx.profile;
        let verdict = match upg.is_upgradable(q, recent_grab.score, s.quality(), s.c.format_score) {
            None => continue,
            Some(UpgradeRejection::BetterQuality) => (
                "HistoryHigherPreference",
                format!("{who} grab event in history is of equal or higher preference: {q}"),
            ),
            Some(UpgradeRejection::BetterRevision) => (
                "HistoryHigherRevision",
                format!("{who} grab event in history is of equal or higher revision: {}", revision_text(q)),
            ),
            Some(UpgradeRejection::QualityCutoff) => (
                "HistoryCutoffMet",
                format!("{who} grab event in history meets quality cutoff: {}", upg.cutoff_name()),
            ),
            Some(UpgradeRejection::CustomFormatCutoff) => (
                "HistoryCustomFormatCutoffMet",
                format!(
                    "{who} grab event in history meets Custom Format cutoff: {}",
                    profile.cutoff_format_score
                ),
            ),
            Some(UpgradeRejection::CustomFormatScore) => (
                "HistoryCustomFormatScore",
                format!(
                    "{who} grab event in history has an equal or higher Custom Format score: {}",
                    recent_grab.score
                ),
            ),
            Some(UpgradeRejection::MinCustomFormatScore) => (
                "HistoryCustomFormatScoreIncrement",
                format!(
                    "{who} grab event in history has Custom Format score within Custom Format score increment: {}",
                    profile.min_upgrade_format_score
                ),
            ),
            Some(UpgradeRejection::UpgradesNotAllowed) => (
                "HistoryUpgradesNotAllowed",
                format!(
                    "{who} grab event in history and Quality Profile '{}' does not allow upgrades",
                    profile.name
                ),
            ),
        };
        return reject(verdict.0, verdict.1);
    }
    accept()
}

fn indexer_tag(s: &Subject<'_>) -> Check {
    let tags = &s.c.indexer.tags;
    if s.c.indexer.id == 0 || tags.is_empty() {
        return accept();
    }
    if !tags.iter().any(|t| s.ctx.target.tags.contains(t)) {
        let what = match s.kind() {
            ReleaseKind::Movie => "Movie",
            ReleaseKind::Episode => "Series",
            ReleaseKind::Music => "Artist",
        };
        return reject("NoMatchingTag", format!("{what} tags do not match any of the indexer tags"));
    }
    accept()
}

fn maximum_size(s: &Subject<'_>) -> Check {
    let maximum = s.ctx.settings.maximum_size.saturating_mul(MEGABYTE);
    let size = s.c.size();
    if maximum == 0 || size == 0 {
        return accept();
    }
    if size > maximum {
        return reject(
            "MaximumSizeExceeded",
            format!(
                "{} is too big, maximum size is {} (Settings->Indexers->Maximum Size)",
                size_suffix(size),
                size_suffix(maximum)
            ),
        );
    }
    accept()
}

fn minimum_age(s: &Subject<'_>) -> Check {
    if s.c.protocol != Protocol::Usenet {
        return accept();
    }
    let minimum = s.ctx.settings.minimum_age;
    if minimum == 0 {
        return accept();
    }
    let age = s.c.age_minutes(s.ctx.now);
    if age < f64::from(minimum) {
        return reject(
            "MinimumAge",
            format!("Only {:.1} minutes old, minimum age is {minimum} minutes", (age * 10.0).round() / 10.0),
        );
    }
    accept()
}

fn monitored(s: &Subject<'_>) -> Check {
    match s.kind() {
        ReleaseKind::Movie => {
            if s.ctx.user_invoked() {
                return accept();
            }
            if !s.ctx.target.monitored {
                return reject("MovieNotMonitored", "Movie is not monitored");
            }
            accept()
        }
        kind => {
            if s.ctx.search.as_ref().is_some_and(|c| !c.monitored_only) {
                return accept();
            }
            let (title_code, title_text, item_code, item, items) = if kind == ReleaseKind::Episode {
                (
                    "SeriesNotMonitored",
                    "Series is not monitored",
                    "EpisodeNotMonitored",
                    "Episode is not monitored",
                    "One or more episodes is not monitored",
                )
            } else {
                (
                    "ArtistNotMonitored",
                    "Artist is not monitored",
                    "AlbumNotMonitored",
                    "Album is not monitored",
                    "Album is not monitored",
                )
            };
            if !s.ctx.target.monitored {
                return reject(title_code, title_text);
            }
            let covered = s.covered();
            let monitored = covered.iter().filter(|i| i.monitored).count();
            if monitored == covered.len() {
                return accept();
            }
            if covered.len() == 1 {
                return reject(item_code, item);
            }
            reject(item_code, items)
        }
    }
}

fn not_sample(s: &Subject<'_>) -> Check {
    // An EP or a label's sampler as MP3 is far smaller than any video that is not a sample.
    let limit = if s.kind() == ReleaseKind::Music { 20 } else { 70 };
    if s.c.title().to_lowercase().contains("sample") && s.c.size() < limit * MEGABYTE {
        return reject("Sample", "Sample");
    }
    accept()
}

fn proper(s: &Subject<'_>) -> Check {
    if s.ctx.search.is_some() {
        return accept();
    }
    let propers = s.propers();
    if propers == ProperDownloadType::DoNotPrefer {
        return accept();
    }
    let upg = s.upg();
    let today = s.ctx.now.date_naive().and_hms_opt(0, 0, 0).map_or(s.ctx.now, |d| d.and_utc());
    for file in s.files() {
        if upg.is_revision_upgrade(&file.quality, s.quality()) {
            if propers == ProperDownloadType::DoNotUpgrade {
                return reject("PropersDisabled", "Proper downloading is disabled");
            }
            if file.date_added < today - Duration::days(7) {
                return reject("ProperForOldFile", "Proper for old file");
            }
        }
    }
    accept()
}

fn protocol(s: &Subject<'_>) -> Check {
    let profile = s.ctx.delay_profile();
    let word = s.title_word();
    match s.c.protocol {
        Protocol::Usenet if !profile.enable_usenet => {
            reject("ProtocolDisabled", format!("Usenet is not enabled for this {word}"))
        }
        Protocol::Torrent if !profile.enable_torrent => {
            reject("ProtocolDisabled", format!("Torrent is not enabled for this {word}"))
        }
        _ => accept(),
    }
}

fn quality_allowed(s: &Subject<'_>) -> Check {
    if !s.ctx.profile.allows(s.quality().quality.id) {
        return reject("QualityNotWanted", format!("{} is not wanted in profile", s.quality().quality.name));
    }
    accept()
}

fn queue(s: &Subject<'_>) -> Check {
    let queue = s.known.queue.as_ref().map_err(Clone::clone)?;
    let upg = s.upg();
    let profile = &s.ctx.profile;
    for item in queue.iter().filter(|q| s.same_target(q)) {
        if item.failed_pending {
            continue;
        }
        let q = &item.quality;
        if !upg.cutoff_not_met(q, item.score, Some(s.quality())) {
            return reject(
                "QueueCutoffMet",
                format!("Quality for release in queue already meets cutoff: {q}"),
            );
        }
        let verdict = match upg.is_upgradable(q, item.score, s.quality(), s.c.format_score) {
            None => None,
            Some(UpgradeRejection::BetterQuality) => Some((
                "QueueHigherPreference",
                format!("Release in queue is of equal or higher preference: {q}"),
            )),
            Some(UpgradeRejection::BetterRevision) => Some((
                "QueueHigherRevision",
                format!("Release in queue is of equal or higher revision: {}", revision_text(q)),
            )),
            Some(UpgradeRejection::QualityCutoff) => Some((
                "QueueCutoffMet",
                format!("Release in queue meets quality cutoff: {}", upg.cutoff_name()),
            )),
            Some(UpgradeRejection::CustomFormatCutoff) => Some((
                "QueueCustomFormatCutoffMet",
                format!("Release in queue meets Custom Format cutoff: {}", profile.cutoff_format_score),
            )),
            Some(UpgradeRejection::CustomFormatScore) => Some((
                "QueueCustomFormatScore",
                format!("Release in queue has an equal or higher Custom Format score: {}", item.score),
            )),
            Some(UpgradeRejection::MinCustomFormatScore) => Some((
                "QueueCustomFormatScoreIncrement",
                format!(
                    "Release in queue has Custom Format score within Custom Format score increment: {}",
                    profile.min_upgrade_format_score
                ),
            )),
            Some(UpgradeRejection::UpgradesNotAllowed) => Some((
                "QueueUpgradesNotAllowed",
                format!("Release in queue and Quality Profile '{}' does not allow upgrades", profile.name),
            )),
        };
        if let Some((code, reason)) = verdict {
            return reject(code, reason);
        }
        if upg.is_revision_upgrade(q, s.quality()) && s.propers() == ProperDownloadType::DoNotUpgrade {
            return reject("QueuePropersDisabled", "Proper downloading is disabled");
        }
    }
    accept()
}

fn disc_regexes() -> &'static [Arc<regexes::Regex>] {
    static DISC: OnceLock<Vec<Arc<regexes::Regex>>> = OnceLock::new();
    DISC.get_or_init(|| {
        [
            r"(?i)(?:dis[ck])(?:[-_. ]\d+[-_. ])(?:(?:(?:480|720|1080|2160)[ip]|)[-_. ])?(?:Blu\-?ray)",
            r"(?i)(?:(?:480|720|1080|2160)[ip]|)[-_. ](?:full)[-_. ](?:Blu\-?ray)",
            r"(?i)(?:\d?x?M?DVD-?[R59])(?:[ ._]|$)",
        ]
        .iter()
        .filter_map(|p| regexes::compile(p).ok())
        .collect()
    })
}

fn raw_disk(s: &Subject<'_>) -> Check {
    let container = s.c.container.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(str::to_lowercase);
    if s.kind() == ReleaseKind::Music {
        return match container.as_deref() {
            Some("vob" | "iso") => reject("Raw", "Raw CD release"),
            _ => accept(),
        };
    }
    let title = s.c.title();
    if disc_regexes().iter().any(|re| re.is_match(title).unwrap_or(false)) {
        return reject("Raw", "Raw Bluray/DVD release");
    }
    match container.as_deref() {
        Some("vob" | "iso") => reject("Raw", "Raw DVD release"),
        Some("m2ts") => reject("Raw", "Raw Bluray release"),
        _ => accept(),
    }
}

fn release_restrictions(s: &Subject<'_>) -> Check {
    let title = s.c.title();
    let profiles = s.ctx.release_profiles_for(s.c.indexer.id);
    for p in profiles.iter().filter(|p| !p.required.is_empty()) {
        if terms::contains_any(&p.required, title).is_empty() {
            return reject(
                "MustContainMissing",
                format!("Does not contain one of the required terms: {}", p.required.join(", ")),
            );
        }
    }
    for p in profiles.iter().filter(|p| !p.ignored.is_empty()) {
        let found = terms::contains_any(&p.ignored, title);
        if !found.is_empty() {
            return reject(
                "MustNotContainPresent",
                format!("Contains these ignored terms: {}", found.join(", ")),
            );
        }
    }
    accept()
}

fn blank(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim().is_empty())
}

fn repack(s: &Subject<'_>) -> Check {
    if !s.quality().revision.is_repack {
        return accept();
    }
    let propers = s.propers();
    if propers == ProperDownloadType::DoNotPrefer {
        return accept();
    }
    let upg = s.upg();
    let group = s.c.parsed.release_group.as_deref();
    for file in s.files() {
        if !upg.is_revision_upgrade(&file.quality, s.quality()) {
            continue;
        }
        if propers == ProperDownloadType::DoNotUpgrade {
            return reject("RepackDisabled", "Repack downloading is disabled");
        }
        let file_group = file.release_group.as_deref();
        if blank(file_group) {
            return reject(
                "RepackUnknownReleaseGroup",
                "Unable to determine release group for the existing file",
            );
        }
        if blank(group) {
            return reject("RepackUnknownReleaseGroup", "Unable to determine release group for this release");
        }
        let (g, fg) = (group.unwrap_or_default(), file_group.unwrap_or_default());
        if g.to_lowercase() != fg.to_lowercase() {
            return reject(
                "RepackReleaseGroupDoesNotMatch",
                format!(
                    "Release is a repack for a different release group. Release Group: {g}. File release group: {fg}"
                ),
            );
        }
    }
    accept()
}

fn retention(s: &Subject<'_>) -> Check {
    if s.c.protocol != Protocol::Usenet {
        return accept();
    }
    let retention = i64::from(s.ctx.settings.retention);
    if retention > 0 && s.c.age(s.ctx.now).num_days() > retention {
        return reject("MaximumAge", "Older than configured retention");
    }
    accept()
}

fn torrent_seeding(s: &Subject<'_>) -> Check {
    if s.c.protocol != Protocol::Torrent || s.c.indexer.id == 0 {
        return accept();
    }
    if let (Some(minimum), Some(seeders)) = (s.c.indexer.minimum_seeders, s.c.release.seeders)
        && seeders < minimum
    {
        return reject(
            "MinimumSeeders",
            format!("Not enough seeders: {seeders}. Minimum seeders: {minimum}"),
        );
    }
    accept()
}

fn upgrade_allowed(s: &Subject<'_>) -> Check {
    let upg = s.upg();
    for old in s.replaced() {
        let allowed = |q| upg.is_upgrade_allowed(q, old.score, s.quality(), s.c.format_score);
        if !old.qualities.iter().all(allowed) {
            return reject(
                "QualityUpgradesDisabled",
                "Existing file and the Quality profile does not allow upgrades",
            );
        }
    }
    accept()
}

fn upgrade_disk(s: &Subject<'_>) -> Check {
    let upg = s.upg();
    let profile = &s.ctx.profile;
    for old in s.replaced() {
        let score = old.score;
        // For music the rule on the cutoff says so.
        if s.kind() != ReleaseKind::Music && !upg.any_cutoff_not_met(&old.qualities, score, Some(s.quality()))
        {
            let reason = match old.files.first() {
                Some(file) if s.kind() == ReleaseKind::Movie => format!(
                    "Existing file meets cutoff: {} [{}]",
                    upg.effective_cutoff_name(),
                    s.file_format_names(file)
                ),
                _ => format!("Existing file meets cutoff: {}", upg.effective_cutoff_name()),
            };
            return reject("DiskCutoffMet", reason);
        }
        let Some((why, q)) = upg.is_upgradable_over(&old.qualities, score, s.quality(), s.c.format_score)
        else {
            continue;
        };
        let verdict = match why {
            UpgradeRejection::BetterQuality => (
                "DiskHigherPreference",
                format!("Existing file on disk is of equal or higher preference: {q}"),
            ),
            UpgradeRejection::BetterRevision => (
                "DiskHigherRevision",
                format!("Existing file on disk is of equal or higher revision: {}", revision_text(&q)),
            ),
            UpgradeRejection::QualityCutoff => (
                "DiskCutoffMet",
                format!("Existing file on disk meets quality cutoff: {}", upg.cutoff_name()),
            ),
            UpgradeRejection::CustomFormatCutoff => (
                "DiskCustomFormatCutoffMet",
                format!("Existing file on disk meets Custom Format cutoff: {}", profile.cutoff_format_score),
            ),
            UpgradeRejection::CustomFormatScore => (
                "DiskCustomFormatScore",
                format!("Existing file on disk has a equal or higher Custom Format score: {score}"),
            ),
            UpgradeRejection::MinCustomFormatScore => (
                "DiskCustomFormatScoreIncrement",
                format!(
                    "Existing file on disk has Custom Format score within Custom Format score increment: {}",
                    profile.min_upgrade_format_score
                ),
            ),
            UpgradeRejection::UpgradesNotAllowed => (
                "DiskUpgradesNotAllowed",
                format!(
                    "Existing file on disk and Quality Profile '{}' does not allow upgrades",
                    profile.name
                ),
            ),
        };
        return reject(verdict.0, verdict.1);
    }
    accept()
}

// ----- films ---------------------------------------------------------------------------------

fn availability(s: &Subject<'_>) -> Check {
    if s.ctx.user_invoked() {
        return accept();
    }
    let delay = s.ctx.settings.availability_delay;
    match s.ctx.target.availability {
        Some(a) if !a.is_available(s.ctx.now, delay) => reject(
            "Availability",
            format!(
                "Movie {} will only be considered available {delay} days after {}",
                s.ctx.target.name,
                a.minimum.label()
            ),
        ),
        _ => accept(),
    }
}

fn hardcode_subs(s: &Subject<'_>) -> Check {
    let Some(subs) = s.c.parsed.details.hardcoded_subs.as_deref().filter(|h| !h.trim().is_empty()) else {
        return accept();
    };
    if s.ctx.settings.allow_hardcoded_subs {
        return accept();
    }
    let lowered = subs.to_lowercase();
    if s.ctx.settings.whitelisted_subs().iter().any(|t| lowered.contains(&t.to_lowercase())) {
        return accept();
    }
    reject("HardcodeSubtitles", format!("Hardcode subs found: {subs}"))
}

fn language(s: &Subject<'_>) -> Check {
    let Some(wanted) = s.ctx.profile.language else { return accept() };
    if wanted == Language::ANY {
        return accept();
    }
    let found = languages_text(&s.c.languages);
    if wanted == Language::ORIGINAL {
        let original = s.ctx.target.original_language.unwrap_or(Language::UNKNOWN);
        if !s.c.languages.contains(&original) {
            return reject(
                "WantedLanguage",
                format!("Original Language ({original}) is wanted, but found {found}"),
            );
        }
        return accept();
    }
    if !s.c.languages.contains(&wanted) {
        return reject("WantedLanguage", format!("{wanted} is wanted, but found {found}"));
    }
    accept()
}

fn same_title(s: &Subject<'_>) -> Check {
    let Some(search) = &s.ctx.search else { return accept() };
    if search.title_id != s.ctx.target.title_id {
        return match s.kind() {
            ReleaseKind::Movie => reject("WrongMovie", "Wrong movie"),
            ReleaseKind::Episode => reject("WrongSeries", "Wrong series"),
            ReleaseKind::Music => reject("WrongArtist", "Wrong artist"),
        };
    }
    accept()
}

fn pending(s: &Subject<'_>) -> Check {
    if s.ctx.source == DecisionSource::Rss || s.ctx.user_invoked() {
        return accept();
    }
    let movie = s.kind() == ReleaseKind::Movie;
    if s.ctx.pending.iter().any(|p| movie || s.covers(&p.item_ids)) {
        let what = if movie { "movie" } else { "episode" };
        return reject(
            "MinimumAgeDelayPushed",
            format!(
                "Release containing at least one matching {what} is already pending, delaying pushed release"
            ),
        );
    }
    accept()
}

fn required_indexer_flags(s: &Subject<'_>) -> Check {
    if s.c.protocol != Protocol::Torrent || s.c.indexer.required_flags.is_empty() {
        return accept();
    }
    let bits = indexer_flag_bits(
        s.kind(),
        &s.c.release.indexer_flags,
        s.c.release.download_volume_factor,
        s.c.release.upload_volume_factor,
    );
    let mut required = 0;
    for flag in &s.c.indexer.required_flags {
        if bits & flag == *flag {
            return accept();
        }
        required |= flag;
    }
    let names = |mask: i32| {
        let list: Vec<&str> = crate::custom_formats::indexer_flags(s.kind())
            .into_iter()
            .filter(|(b, _)| mask & b == *b)
            .map(|(_, n)| n)
            .collect();
        if list.is_empty() { "0".to_string() } else { list.join(", ") }
    };
    reject(
        "RequiredFlags",
        format!(
            "None of the required indexer flags {} where found. Found flags: {}",
            names(required),
            names(bits)
        ),
    )
}

// ----- episodes ------------------------------------------------------------------------------

fn anime_version_upgrade(s: &Subject<'_>) -> Check {
    if s.ctx.target.series_type != SeriesType::Anime || s.propers() == ProperDownloadType::DoNotPrefer {
        return accept();
    }
    let upg = s.upg();
    let group = s.c.parsed.release_group.as_deref();
    for file in s.files() {
        if !upg.is_revision_upgrade(&file.quality, s.quality()) {
            continue;
        }
        if blank(file.release_group.as_deref()) {
            return reject("UnknownReleaseGroup", "Existing release group is unknown");
        }
        if blank(group) {
            return reject("UnknownReleaseGroup", "Release group is unknown");
        }
        let (g, fg) = (group.unwrap_or_default(), file.release_group.as_deref().unwrap_or_default());
        if g != fg {
            return reject(
                "ReleaseGroupDoesNotMatch",
                format!("{g} does not match existing release group {fg}"),
            );
        }
    }
    accept()
}

fn episode_requested(s: &Subject<'_>) -> Check {
    let Some(search) = &s.ctx.search else { return accept() };
    if s.c.item_ids.iter().any(|i| search.item_ids.contains(i)) {
        return accept();
    }
    let covered = s.covered();
    match (covered.first(), covered.last()) {
        (Some(first), Some(last)) if covered.len() > 1 => reject(
            "WrongEpisode",
            format!("Episode wasn't requested: {}x{}-{}", first.season_number, first.number, last.number),
        ),
        (Some(first), _) => reject(
            "WrongEpisode",
            format!("Episode wasn't requested: {}x{}", first.season_number, first.number),
        ),
        _ => reject("WrongEpisode", "Episode wasn't requested"),
    }
}

fn full_season(s: &Subject<'_>) -> Check {
    if s.c.parsed.episode.as_ref().is_some_and(|e| e.full_season) {
        let limit = s.ctx.now + Duration::hours(24);
        if s.covered().iter().any(|e| e.air_date.is_none_or(|a| a > limit)) {
            return reject(
                "FullSeasonNotAired",
                "Full season release rejected. All episodes haven't aired yet.",
            );
        }
    }
    accept()
}

fn multi_season(s: &Subject<'_>) -> Check {
    if s.c.parsed.episode.as_ref().is_some_and(|e| e.is_multi_season) {
        return reject("MultiSeason", "Multi-season releases are not supported");
    }
    accept()
}

fn same_items_grab(s: &Subject<'_>) -> Check {
    for file in s.files() {
        if file.item_ids.iter().any(|i| !s.c.item_ids.contains(i)) {
            return if s.kind() == ReleaseKind::Episode {
                reject(
                    "ExistingFileHasMoreEpisodes",
                    "Episode file on disk contains more episodes than this release contains",
                )
            } else {
                reject(
                    "ExistingFileHasMoreTracks",
                    "Track file on disk contains more tracks than this release contains",
                )
            };
        }
    }
    accept()
}

fn scene_mapping(s: &Subject<'_>) -> Check {
    let Some(mapping) = &s.c.scene_mapping else { return accept() };
    let origin = mapping.origin.trim();
    if origin.is_empty() {
        return accept();
    }
    let kind = origin.split(':').next().unwrap_or_default();
    if kind == "mixed" {
        return match mapping.comment.as_deref().filter(|c| !c.trim().is_empty()) {
            Some(comment) => reject("AmbiguousNumbering", format!("{comment} has ambiguous numbering")),
            None => reject("AmbiguousNumbering", "Ambiguous numbering"),
        };
    }
    if kind == "unknown" {
        let assumed = origin.split(':').nth(1).unwrap_or("scene");
        tracing::debug!(assumed, "scene mapping origin is unknown; its numbering is assumed");
    }
    accept()
}

/// Whether a release holds an episode that was searched for, and nothing of another season. A
/// name the scene uses for one season only counts its seasons on its own, so the number in such a
/// release is not the one searched for although its episodes are.
fn is_of_searched_season(s: &Subject<'_>, search: &SearchCriteria) -> bool {
    let seasons_of = |ids: &[i64]| -> Vec<i32> {
        s.ctx.target.items.iter().filter(|e| ids.contains(&e.id)).map(|e| e.season_number).collect()
    };
    let searched = seasons_of(&search.item_ids);
    s.c.item_ids.iter().any(|i| search.item_ids.contains(i))
        && seasons_of(&s.c.item_ids).iter().all(|season| searched.contains(season))
}

fn season_match(s: &Subject<'_>) -> Check {
    let Some(search) = &s.ctx.search else { return accept() };
    if let SearchScope::Season { season_number } = search.scope
        && s.c.parsed.episode.as_ref().map_or(-1, |e| e.season_number) != season_number
        && !is_of_searched_season(s, search)
    {
        return reject("WrongSeason", "Wrong season");
    }
    accept()
}

fn season_pack_only(s: &Subject<'_>) -> Check {
    let Some(search) = &s.ctx.search else { return accept() };
    // An RSS sync decides only on what waits since a search as that search did, and this rule
    // was applied then, to what was asked for together.
    if search.item_ids.len() == 1 || s.ctx.source == DecisionSource::Rss {
        return accept();
    }
    let days = s.c.indexer.season_search_maximum_single_episode_age;
    if days <= 0 || s.ctx.target.series_type != SeriesType::Standard {
        return accept();
    }
    if s.c.parsed.episode.as_ref().is_some_and(|e| e.full_season) {
        return accept();
    }
    let Some(first) = s.covered().first().map(|e| e.season_number) else { return accept() };
    let last_aired = s
        .ctx
        .target
        .items
        .iter()
        .filter(|e| search.item_ids.contains(&e.id) && e.season_number == first)
        .filter_map(|e| e.air_date)
        .max();
    if let Some(last) = last_aired
        && last < s.ctx.now - Duration::days(i64::from(days))
    {
        return reject(
            "NotSeasonPack",
            format!("Last episode in this season aired more than {days} days ago, season pack required."),
        );
    }
    accept()
}

fn single_episode_search_match(s: &Subject<'_>) -> Check {
    let Some(search) = &s.ctx.search else { return accept() };
    let Some(parsed) = s.c.parsed.episode.as_ref() else { return accept() };
    match search.scope {
        SearchScope::Episode { season_number, episode_number } => {
            if parsed.season_number != season_number && !is_of_searched_season(s, search) {
                return reject("WrongSeason", "Wrong season");
            }
            if parsed.episode_numbers.is_empty() {
                return reject("FullSeason", "Full season pack");
            }
            if !parsed.episode_numbers.contains(&episode_number) {
                return reject("WrongEpisode", "Wrong episode");
            }
            accept()
        }
        SearchScope::AnimeEpisode { is_season_search } => {
            if parsed.full_season && !is_season_search {
                return reject("FullSeason", "Full season pack");
            }
            accept()
        }
        _ => accept(),
    }
}

fn split_episode(s: &Subject<'_>) -> Check {
    if s.c.parsed.episode.as_ref().is_some_and(|e| e.is_split_episode) {
        return reject("SplitEpisode", "Split episode releases are not supported");
    }
    accept()
}

// ----- music ---------------------------------------------------------------------------------

fn album_requested(s: &Subject<'_>) -> Check {
    let Some(search) = &s.ctx.search else { return accept() };
    if !s.c.item_ids.iter().any(|i| search.item_ids.contains(i)) {
        return reject("WrongAlbum", "Album wasn't requested");
    }
    accept()
}

fn album_cutoff(s: &Subject<'_>) -> Check {
    let upg = s.upg();
    for album in s.replaced() {
        if !upg.any_cutoff_not_met(&album.qualities, album.score, Some(s.quality())) {
            return reject("DiskCutoffMet", format!("Existing files meets cutoff: {}", upg.cutoff_name()));
        }
    }
    accept()
}

fn discography(s: &Subject<'_>) -> Check {
    if s.c.parsed.album.as_ref().is_some_and(|a| a.discography) {
        let limit = s.ctx.now + Duration::hours(24);
        if s.covered().iter().any(|a| a.air_date.is_none_or(|d| d > limit)) {
            return reject(
                "DiscographyNotReleased",
                "Discography release rejected. All albums haven't released yet.",
            );
        }
    }
    accept()
}

fn early_release(s: &Subject<'_>) -> Check {
    let Some(limit) = s.c.indexer.early_release_limit else { return accept() };
    if s.c.indexer.id == 0 || s.c.item_ids.len() != 1 {
        return accept();
    }
    let Some(release_date) = s.covered().first().and_then(|a| a.air_date) else { return accept() };
    let published = s.c.release.publish_date.unwrap_or(s.ctx.now);
    if release_date > published + Duration::days(i64::from(limit)) {
        return reject(
            "EarlyRelease",
            format!(
                "Release published date, {}, is outside of {limit} day early grab limit allowed by user",
                published.format("%Y-%m-%d")
            ),
        );
    }
    accept()
}

/// Lidarr's `CleanArtistName`: lower case, without accents, articles and joining words,
/// spaces and punctuation.
pub fn clean_name(name: &str) -> String {
    if name.trim().parse::<i64>().is_ok() {
        return name.to_string();
    }
    static NORMALIZE: OnceLock<Option<Arc<regexes::Regex>>> = OnceLock::new();
    static PERCENT: OnceLock<Option<Arc<regexes::Regex>>> = OnceLock::new();
    let percent = PERCENT.get_or_init(|| regexes::compile(r"(?<=\b\d+)%").ok());
    let normalize = NORMALIZE
        .get_or_init(|| regexes::compile(r"(?i)((?:\b|_)(?<!^)(a(?!$)|an|the|and|or|of)(?:\b|_))|\W|_").ok());
    let mut text = match percent {
        Some(re) => re.replace_all(name, "percent").into_owned(),
        None => name.replace('%', "percent"),
    };
    text = match normalize {
        Some(re) => re.replace_all(&text, "").into_owned(),
        None => text.chars().filter(|c| c.is_alphanumeric()).collect(),
    };
    text.to_lowercase().nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).collect()
}

fn single_album_search_match(s: &Subject<'_>) -> Check {
    let Some(search) = &s.ctx.search else { return accept() };
    let SearchScope::Album { album_title } = &search.scope else { return accept() };
    let parsed = s.c.parsed.album.as_ref().map_or("", |a| a.album_title.as_str());
    if clean_name(album_title) != clean_name(parsed) {
        return reject("WrongAlbum", "Wrong album");
    }
    if parsed.is_empty() {
        return reject("FullArtistPack", "Full artist pack");
    }
    accept()
}

/// The result of matching a release's year against an album (Lidarr's `AlbumYearMatchResult`).
#[derive(Debug, Clone, PartialEq)]
pub struct YearMatch {
    pub is_match: bool,
    pub year_difference: i32,
    pub score_adjustment: f64,
    pub reason: Option<String>,
}

const EXACT_TOLERANCE: i32 = 1;
const FUZZY_MAX: i32 = 3;
const HARD_REJECT: i32 = 5;

fn year_match_date(date: Option<DateTime<Utc>>, parsed_year: i32) -> YearMatch {
    let matched = |diff: i32, score: f64| YearMatch {
        is_match: true,
        year_difference: diff,
        score_adjustment: score,
        reason: None,
    };
    let Some(date) = date else { return matched(0, 0.0) };
    let album_year = date.year();
    let diff = (album_year - parsed_year).abs();
    if diff == 0 {
        return matched(0, 0.20);
    }
    if diff <= EXACT_TOLERANCE {
        return matched(diff, 0.10);
    }
    if diff <= HARD_REJECT {
        return matched(diff, -0.05 * f64::from(diff - EXACT_TOLERANCE));
    }
    YearMatch {
        is_match: false,
        year_difference: diff,
        score_adjustment: 0.0,
        reason: Some(format!(
            "Release year {parsed_year} does not match album year {album_year} ({diff} years apart)"
        )),
    }
}

/// Lidarr's `AlbumYearMatcher.Match(album, year)`: the album's date, else one of its
/// releases, with leeway for compilations and live albums.
pub fn year_match_album(album: &TargetItem, parsed_year: i32) -> YearMatch {
    let primary = year_match_date(album.air_date, parsed_year);
    if primary.is_match && primary.year_difference <= EXACT_TOLERANCE {
        return primary;
    }
    for date in &album.release_dates {
        let result = year_match_date(Some(*date), parsed_year);
        if result.is_match && result.year_difference <= EXACT_TOLERANCE {
            return result;
        }
    }
    if album.secondary_types.iter().any(|t| t == "Compilation" || t == "Live")
        && primary.year_difference <= HARD_REJECT
    {
        return YearMatch {
            is_match: true,
            year_difference: primary.year_difference,
            score_adjustment: -0.05,
            reason: None,
        };
    }
    primary
}

/// The average year score of the albums a release holds, for ranking.
pub fn year_score(s_ctx: &DecisionContext, c: &Candidate) -> f64 {
    let Some(year) = c.parsed.album.as_ref().and_then(|a| a.release_year) else { return 0.0 };
    let albums: Vec<&TargetItem> = s_ctx.target.items.iter().filter(|i| c.item_ids.contains(&i.id)).collect();
    if albums.is_empty() {
        return 0.0;
    }
    let total: f64 = albums.iter().map(|a| year_match_date(a.air_date, year).score_adjustment).sum();
    total / albums.len() as f64
}

fn year_match(s: &Subject<'_>) -> Check {
    let Some(year) = s.c.parsed.album.as_ref().and_then(|a| a.release_year) else { return accept() };
    for album in s.covered() {
        let result = year_match_album(album, year);
        if !result.is_match {
            return reject(
                "YearMismatch",
                result.reason.unwrap_or_else(|| "Release year does not match".into()),
            );
        }
        if result.year_difference > FUZZY_MAX {
            tracing::debug!(
                year,
                difference = result.year_difference,
                "release year is far from the album's"
            );
        }
    }
    accept()
}
