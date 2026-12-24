//! The import decisions: whether a file may go into the library (upstream's
//! `MovieImport/Specifications`, run by `ImportDecisionMaker`).

use std::path::Path;
use std::sync::LazyLock;

use mediarr_core::files::MediaFile;
use mediarr_core::history::{HistoryEventType, HistoryRecord};
use mediarr_fs::{Fs, FsError};
use mediarr_releases::ReleaseKind;
use mediarr_releases::profiles::QualityProfile;
use mediarr_releases::quality::{ProperDownloadType, QualityModel, StoredQuality};
use regex::Regex;

use crate::local::{LocalFile, Rejection};

/// Everything the decisions read besides the file.
#[derive(Debug)]
pub struct SpecContext<'a> {
    pub kind: ReleaseKind,
    pub fs: &'a Fs,
    pub profile: Option<&'a QualityProfile>,
    pub propers: ProperDownloadType,
    /// The files of the version the file would join, holding the same items.
    pub existing: Vec<&'a MediaFile>,
    /// The history of the title, newest first.
    pub history: &'a [HistoryRecord],
    pub working_folders: Vec<String>,
    /// The folder the file would go into.
    pub destination_folder: &'a Path,
    pub skip_free_space_check: bool,
    /// Megabytes to leave free.
    pub minimum_free_space: i64,
    /// Minutes the title's content runs, when known.
    pub runtime: Option<i64>,
    /// The title and items the release was grabbed for.
    pub grabbed_for: Option<(i64, Vec<i64>)>,
    pub title_id: i64,
    pub item_ids: &'a [i64],
    /// The import was asked for by a person who already chose the title.
    pub manual: bool,
    /// What is in a video can be read here, so one without media info is broken or is none.
    pub can_analyze: bool,
}

static MULTI_PART: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?i)(?:^|[^\w])(?P<identifier>[ _.-]*(?:cd|dvd|p(?:(?:ar)?t)?|dis[ck])[ _.-]*[0-9]+)",
        r"(?i)(?:^|[^\w])(?P<identifier>[ _.-]*(?:cd|dvd|p(?:(?:ar)?t)?|dis[ck])[ _.-]*[a-d]+)",
    ]
    .iter()
    .filter_map(|p| Regex::new(p).ok())
    .collect()
});

pub(crate) fn stored_quality(kind: ReleaseKind, file: &MediaFile) -> QualityModel {
    serde_json::from_value::<StoredQuality>(file.quality.clone())
        .map(|q| q.resolve(kind))
        .unwrap_or_else(|_| QualityModel::unknown(kind))
}

/// Upstream's `DetectSample`: too short for what the title runs.
fn is_sample(local: &LocalFile, runtime: Option<i64>) -> Option<bool> {
    let ext = local.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if ["flv", "strm", "iso", "img", "m2ts"].contains(&ext.as_str()) {
        return Some(false);
    }
    let seconds = local.media_info.as_ref().and_then(|m| m.run_time)?;
    if seconds <= 0.0 {
        return Some(true);
    }
    let runtime = runtime.unwrap_or(0);
    let minimum = match runtime {
        r if r <= 3 => 15.0,
        r if r <= 10 => 90.0,
        r if r <= 30 => 300.0,
        _ => 600.0,
    };
    Some(seconds < minimum)
}

async fn not_sample(local: &LocalFile, ctx: &SpecContext<'_>) -> Option<Rejection> {
    if local.existing_file || ctx.kind == ReleaseKind::Music {
        return None;
    }
    match is_sample(local, ctx.runtime) {
        Some(true) => Some(Rejection::permanent("sample", "Sample")),
        Some(false) => None,
        // Its size says nothing, and it must not replace a file that plays. It is asked for again
        // later, because a disk that is slow or away has the same effect.
        None if ctx.can_analyze && local.media_info.is_none() => Some(match ctx.fs.open(&local.path).await {
            Ok(_) => Rejection::temporary("sampleIndeterminate", "Unable to determine if file is a sample"),
            // Such as a download folder whose files another user owns, which only a person can change.
            Err(error) => {
                let why = match &error {
                    FsError::Io { source, .. } => source.to_string(),
                    FsError::SafeMode { .. } => error.to_string(),
                };
                Rejection::temporary("unreadable", format!("The file cannot be read: {why}"))
            }
        }),
        None => {
            // Without media analysis the name decides, as upstream's sample detection falls
            // back on the file name.
            let name = local.file_name().to_ascii_lowercase();
            let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
            let named = stem == "sample"
                || stem.ends_with("-sample")
                || stem.ends_with(".sample")
                || stem.starts_with("sample-")
                || local.path.components().any(|c| c.as_os_str().eq_ignore_ascii_case("sample"));
            named.then(|| Rejection::permanent("sample", "Sample"))
        }
    }
}

async fn not_unpacking(local: &LocalFile, ctx: &SpecContext<'_>) -> Option<Rejection> {
    if local.existing_file {
        return None;
    }
    let mut parent = local.path.parent();
    while let Some(folder) = parent {
        let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if ctx.working_folders.iter().any(|w| !w.is_empty() && name.starts_with(w.as_str())) {
            return Some(Rejection::temporary("unpacking", "File is still being unpacked"));
        }
        parent = folder.parent();
    }
    None
}

async fn not_multi_part(local: &LocalFile, ctx: &SpecContext<'_>) -> Option<Rejection> {
    if ctx.kind != ReleaseKind::Movie {
        return None;
    }
    let path = local.path.to_string_lossy().into_owned();
    if !MULTI_PART.iter().any(|r| r.is_match(&path)) {
        return None;
    }
    let parent = local.path.parent()?;
    let siblings: Vec<String> = ctx
        .fs
        .read_dir_through_links(parent)
        .await
        .ok()?
        .into_iter()
        .filter(|e| e.is_file)
        .map(|e| e.path.to_string_lossy().into_owned())
        .collect();
    for regex in MULTI_PART.iter() {
        let me = regex.replace_all(&path, "");
        if siblings.iter().filter(|s| regex.replace_all(s, "") == me).count() > 1 {
            return Some(Rejection::permanent(
                "multiPartMovie",
                "File is suspected multi-part file, Mediarr doesn't support this",
            ));
        }
    }
    None
}

async fn has_audio_track(local: &LocalFile, ctx: &SpecContext<'_>) -> Option<Rejection> {
    if ctx.kind == ReleaseKind::Music {
        return None;
    }
    let info = local.media_info.as_ref()?;
    (info.audio_stream_count == 0).then(|| Rejection::permanent("noAudio", "No audio tracks detected"))
}

async fn free_space(local: &LocalFile, ctx: &SpecContext<'_>) -> Option<Rejection> {
    if ctx.skip_free_space_check || local.existing_file {
        return None;
    }
    // The title's folder may not exist yet: its nearest existing parent is on the same disk.
    let mut probe = Some(ctx.destination_folder);
    while let Some(path) = probe {
        if ctx.fs.exists(path).await {
            break;
        }
        probe = path.parent();
    }
    let space = ctx.fs.disk_space(probe?).await.ok()?;
    let needed = u64::try_from(local.size.max(0)).unwrap_or(0)
        + u64::try_from(ctx.minimum_free_space.max(0)).unwrap_or(0) * 1024 * 1024;
    (space.free < needed).then(|| Rejection::temporary("minimumFreeSpace", "Not enough free space"))
}

async fn upgrade(local: &LocalFile, ctx: &SpecContext<'_>) -> Option<Rejection> {
    let profile = ctx.profile?;
    for file in &ctx.existing {
        let current = stored_quality(ctx.kind, file);
        let order = profile.compare_qualities(local.quality.quality.id, current.quality.id, false);
        if order == std::cmp::Ordering::Less {
            return Some(Rejection::permanent(
                "notQualityUpgrade",
                format!(
                    "Not an upgrade for existing file. Existing quality: {}. New Quality {}.",
                    current.quality.name, local.quality.quality.name
                ),
            ));
        }
        if order == std::cmp::Ordering::Equal
            && ctx.propers != ProperDownloadType::DoNotPrefer
            && local.quality.revision.compare(&current.revision) == std::cmp::Ordering::Less
        {
            return Some(Rejection::permanent(
                "notRevisionUpgrade",
                "Not a quality revision upgrade for existing file(s)",
            ));
        }
        let current_score = profile.format_score(&file.custom_formats);
        if order == std::cmp::Ordering::Equal && local.custom_format_score < current_score {
            return Some(Rejection::permanent(
                "notCustomFormatUpgrade",
                format!(
                    "Not a Custom Format upgrade for existing file(s). New: [{}] ({}) do not improve on Existing: ({})",
                    local.custom_format_names.join(", "),
                    local.custom_format_score,
                    current_score
                ),
            ));
        }
    }
    None
}

/// Whether a download was grabbed for more than one version of a title. Each of them is then
/// imported from it, and what came into one says nothing of the others.
pub(crate) fn grabbed_for_several_versions(history: &[HistoryRecord], download_id: &str) -> bool {
    let mut versions = history
        .iter()
        .filter(|h| h.event_type == HistoryEventType::Grabbed)
        .filter(|h| h.download_id.as_deref() == Some(download_id))
        .filter_map(|h| h.version_id);
    versions.next().is_some_and(|first| versions.any(|other| other != first))
}

async fn already_imported(local: &LocalFile, ctx: &SpecContext<'_>) -> Option<Rejection> {
    let download_id = local.grab.as_ref()?.download_id.as_deref()?;
    let version_id = ctx.existing.first()?.version_id;
    let several = grabbed_for_several_versions(ctx.history, download_id);
    let of_download = |kind: HistoryEventType| {
        ctx.history.iter().filter(move |h| {
            h.event_type == kind
                && h.download_id.as_deref() == Some(download_id)
                && (!several || h.version_id == Some(version_id))
        })
    };
    // A pack has a record for each of its files: the one that counts is of the same episode.
    let imported = of_download(HistoryEventType::DownloadFolderImported)
        .find(|h| ctx.item_ids.is_empty() || h.item_ids.iter().any(|i| ctx.item_ids.contains(i)))?;
    if of_download(HistoryEventType::Grabbed).any(|grabbed| grabbed.date > imported.date) {
        return None;
    }
    Some(Rejection::permanent(
        "alreadyImported",
        format!("File already imported at {}", imported.date.format("%Y-%m-%d %H:%M:%S UTC")),
    ))
}

async fn matches_grab(_local: &LocalFile, ctx: &SpecContext<'_>) -> Option<Rejection> {
    if ctx.manual {
        return None;
    }
    let (title_id, items) = ctx.grabbed_for.as_ref()?;
    if *title_id != ctx.title_id {
        return Some(Rejection::permanent(
            "movieNotFoundInRelease",
            "The file is not of the title the release was grabbed for",
        ));
    }
    // A grab of music names its albums, and the files are matched to the tracks of those alone.
    if ctx.kind == ReleaseKind::Music {
        return None;
    }
    if !items.is_empty() && !ctx.item_ids.is_empty() && !ctx.item_ids.iter().all(|i| items.contains(i)) {
        return Some(Rejection::permanent(
            "episodeNotFoundInRelease",
            "The file holds items the release was not grabbed for",
        ));
    }
    None
}

async fn matches_folder(local: &LocalFile, ctx: &SpecContext<'_>) -> Option<Rejection> {
    if local.existing_file || ctx.kind != ReleaseKind::Episode {
        return None;
    }
    // For episodes: a file whose name says other episodes than its folder does.
    let file = local.file_info.episode.as_ref()?;
    let folder = local.folder_info.as_ref()?.episode.as_ref()?;
    if folder.full_season || folder.episode_numbers.is_empty() || file.episode_numbers.is_empty() {
        return None;
    }
    // The folder of a batch names all its episodes and each file in it one.
    let unexpected = file.episode_numbers.iter().any(|e| !folder.episode_numbers.contains(e));
    (folder.season_number != file.season_number || unexpected).then(|| {
        Rejection::permanent("episodeMismatch", "File and folder name do not match the same episodes")
    })
}

/// The rejections of a file; empty when it may be imported.
pub async fn evaluate(local: &LocalFile, ctx: &SpecContext<'_>) -> Vec<Rejection> {
    let mut out = Vec::new();
    for rejection in [
        not_sample(local, ctx).await,
        not_unpacking(local, ctx).await,
        not_multi_part(local, ctx).await,
        has_audio_track(local, ctx).await,
        matches_folder(local, ctx).await,
        matches_grab(local, ctx).await,
        free_space(local, ctx).await,
        upgrade(local, ctx).await,
        already_imported(local, ctx).await,
    ]
    .into_iter()
    .flatten()
    {
        out.push(rejection);
    }
    out
}

/// Whether the grabbed release's quality differs from the file's (upstream only logs it).
pub fn grabbed_quality_differs(local: &LocalFile) -> bool {
    let Some(grab) = &local.grab_info else { return false };
    grab.quality.quality.id != 0 && grab.quality.quality.id != local.quality.quality.id
}
