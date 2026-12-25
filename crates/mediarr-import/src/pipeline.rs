//! The import pipeline: from a file somewhere to a file of the library (upstream's
//! `ImportDecisionMaker`, `ImportApprovedMovie`, `MovieFileMovingService`,
//! `UpgradeMediaFileService` and `ImportScriptService`, for every media type).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use mediarr_core::announce::{Body, DeleteReason, FileInfo, TitleInfo};
use mediarr_core::commands::{Priority, Trigger};
use mediarr_core::files::{MediaFile, MediaFiles, NewMediaFile, join_path, relative_to};
use mediarr_core::folders::{Folders, Relation};
use mediarr_core::history::{HistoryEventType, HistoryRecord, NewHistory};
use mediarr_core::host::HostSettings;
use mediarr_core::media::library::{Item, TitleDetail, Version};
use mediarr_core::media_info::{MediaAnalyzer, MediaInfo};
use mediarr_core::media_settings::MediaManagementSettings;
use mediarr_core::{Core, Error, Result};
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use mediarr_downloads::Downloads;
use mediarr_downloads::import::{self, ImportJob, ImportOutcome, ImportedFile, Importer};
use mediarr_fs::{Fs, Program};
use mediarr_mediaservers::model::MediaServerLibraryKind;
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::{CustomFormat, FileFormats, original_language_of};
use mediarr_releases::decision::{DecisionSettings, terms};
use mediarr_releases::language::Language;
use mediarr_releases::naming::build::{MAX_FILE_NAME_LENGTH, ROOM_FOR_LONGER_ENDINGS};
use mediarr_releases::naming::text::file_stem;
use mediarr_releases::naming::{NamingCustomFormat, NamingFile, NamingMediaInfo, build_file_name};
use mediarr_releases::profiles::{QualityProfile, ReleaseProfile};
use mediarr_releases::quality::{QualityModel, StoredQuality};
use mediarr_releases::search::{NamedRelease, ReleaseSearch};
use mediarr_releases::service::Releases;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::announce::{client_type, file_info, item_infos, release_info, title_info};
use crate::group::{ByAlbum, GroupContext, GroupImport, Identified};
use crate::kind::MediaImport;
use crate::local::{GrabInfo, LocalFile, Rejection, is_media, three_letter_code};
use crate::script::{self, Status};
use crate::specs::{self, SpecContext};
use crate::transfer::{self, ImportMode};
use crate::turns::{BUSY, Turns};
use crate::whose::KnownFolders;

/// One file to import.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportFile)]
pub struct ImportItem {
    pub path: String,
    /// The name of the release's folder the file came in.
    #[serde(default)]
    pub folder_name: Option<String>,
    pub title_id: i64,
    /// The version it goes to. When left out it is the one its release was grabbed for, else the
    /// one whose quality profile allows the file.
    #[serde(default)]
    pub version_id: Option<i64>,
    /// The items it holds; read from its name when left out or empty.
    #[serde(default)]
    pub item_ids: Option<Vec<i64>>,
    /// The quality to record instead of the one read from its name.
    #[serde(default)]
    pub quality: Option<StoredQuality>,
    /// Language names to record instead of those read from its name.
    #[serde(default)]
    pub languages: Option<Vec<String>>,
    #[serde(default)]
    pub release_group: Option<String>,
    #[serde(default)]
    pub edition: Option<String>,
    /// The download it came from, to tie it to the grab.
    #[serde(default)]
    pub download_id: Option<String>,
}

/// What to import, and how.
#[derive(Debug, Clone)]
pub struct ImportRequest {
    pub items: Vec<ImportItem>,
    pub mode: ImportMode,
    /// The download client still needs the source (a seeding torrent, or a client that does
    /// not let go of its files).
    pub source_must_stay: bool,
    /// A person chose the titles.
    pub manual: bool,
    pub grab: Option<GrabInfo>,
}

/// What became of one file.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportFileResult)]
pub struct ImportResult {
    pub path: String,
    pub imported: bool,
    #[schema(required = true)]
    pub destination: Option<String>,
    #[schema(required = true)]
    pub file_id: Option<i64>,
    pub rejections: Vec<Rejection>,
    pub errors: Vec<String>,
}

impl ImportResult {
    fn failed(path: &str, error: impl ToString) -> Self {
        Self {
            path: path.to_string(),
            imported: false,
            destination: None,
            file_id: None,
            rejections: Vec::new(),
            errors: vec![error.to_string()],
        }
    }

    fn refused(path: &str, rejections: Vec<Rejection>) -> Self {
        Self {
            path: path.to_string(),
            imported: false,
            destination: None,
            file_id: None,
            rejections,
            errors: Vec::new(),
        }
    }

    /// Nobody can tell what the file holds.
    fn unmatched(path: &str, reason: String) -> Self {
        Self {
            rejections: vec![Rejection::permanent("unknownItems", reason)],
            ..Self::failed(path, "the file could not be matched")
        }
    }
}

/// A file with everything known about it but the decision.
struct Ready {
    local: LocalFile,
    version: Version,
    /// What it holds.
    items: Vec<i64>,
    /// The decisions of its group, for a media type that tells files apart in groups.
    rejections: Vec<Rejection>,
    /// What it is answered because of another file of the import, when nothing speaks against the
    /// file itself.
    instead: Option<Rejection>,
    /// The folder below the version's that it goes into under its own name.
    folder: Option<String>,
}

/// A file of which it cannot be told what it holds or which version it goes to.
struct Unplaced {
    answer: ImportResult,
    /// What it holds, when that is known.
    items: Vec<i64>,
    size: i64,
}

impl Unplaced {
    fn unmatched(path: &str, reason: String) -> Box<Self> {
        Box::new(Self { answer: ImportResult::unmatched(path, reason), items: Vec::new(), size: 0 })
    }
}

/// A file of an import that was looked at before the smaller ones with the same content. A
/// download can hold the same thing twice, or a second video beside the film, and one must not
/// replace the other.
struct Held {
    /// None when that cannot be told: it can be any version of the title.
    version_id: Option<i64>,
    items: Vec<i64>,
    size: i64,
    became: Became,
}

/// What became of a file, as far as it matters to the others with the same content.
enum Became {
    Imported,
    /// It could not be imported yet, or a person has to say what to do with it. Nothing else may
    /// take its place meanwhile: that could be a making-of.
    Waits,
    /// It was weighed against the library or the grab and turned down for good. Another copy of it
    /// can still do. A making-of cannot, although it passes for one: it has the quality and the
    /// formats of the release it came with.
    TurnedDown {
        run_time: Option<f64>,
    },
}

impl Became {
    fn of(kind: ReleaseKind, result: &ImportResult, run_time: Option<f64>) -> Option<Self> {
        let because = |reasons: &[&str]| result.rejections.iter().any(|r| reasons.contains(&&*r.reason));
        if result.imported {
            return Some(Self::Imported);
        }
        // Neither a clip nor a file named after a whole season stands for the film or the episode.
        if because(&["sample", "fullSeason"]) {
            return None;
        }
        // A film in two parts or without sound is the film all the same.
        if !result.errors.is_empty()
            || result.rejections.iter().any(|r| r.kind == "temporary")
            || because(&["multiPartMovie", "splitEpisode", "noAudio"])
        {
            return Some(Self::Waits);
        }
        // An album has no making-of.
        let another_did = because(&["alreadyInThisImport"]);
        (kind != ReleaseKind::Music && !another_did).then_some(Self::TurnedDown { run_time })
    }
}

impl Held {
    /// Whether nothing else that holds the same as `file` is to be imported.
    fn is_in(&self, kind: ReleaseKind, file: &Ready) -> bool {
        matches!(self.became, Became::Imported) && self.refuses(kind, file).is_some()
    }

    /// Why `file` is not imported, when it holds the same.
    fn refuses(&self, kind: ReleaseKind, file: &Ready) -> Option<Rejection> {
        let of_version = match self.version_id {
            Some(id) => id == file.version.id,
            None => file.local.size < self.size,
        };
        let shares = kind == ReleaseKind::Movie || self.items.iter().any(|item| file.items.contains(item));
        if !of_version || !shares {
            return None;
        }
        let what = match kind {
            ReleaseKind::Movie => "film",
            ReleaseKind::Episode => "episode",
            ReleaseKind::Music => "track",
        };
        let another = format!("Another file of this import holds the {what}");
        match self.became {
            Became::Imported => Some(Rejection::permanent("alreadyInThisImport", another)),
            Became::Waits => Some(Rejection::temporary(
                "waitsForAnotherFile",
                format!("{another} and could not be imported yet"),
            )),
            // One with more or fewer episodes in it was weighed against other files.
            Became::TurnedDown { .. } if self.items != file.items => None,
            Became::TurnedDown { run_time } if file.local.may_be_copy(run_time) => None,
            Became::TurnedDown { .. } => Some(Rejection::permanent("alreadyInThisImport", another)),
        }
    }
}

/// A new file on its way to its place in the library.
struct Placing<'a> {
    handler: &'a dyn MediaImport,
    detail: &'a TitleDetail,
    title: &'a TitleInfo,
    version: &'a Version,
    local: &'a LocalFile,
    /// What it holds.
    items: &'a [i64],
    /// The files it takes the place of.
    replaced: &'a [MediaFile],
    source: &'a Path,
    destination: &'a Path,
    request: &'a ImportRequest,
}

/// The library's files, for every media type that registered its part.
pub struct Pipeline {
    core: Core,
    folders: Folders,
    /// The folders of all versions, as the last scan read them.
    pub(crate) known_folders: KnownFolders,
    releases: Arc<Releases>,
    handlers: RwLock<HashMap<String, Arc<dyn MediaImport>>>,
    groups: RwLock<HashMap<String, Arc<dyn GroupImport>>>,
    turns: Arc<Turns>,
    /// What scans have matched again since Mediarr started; the same is not matched twice.
    pub(crate) looked_at: Mutex<HashSet<u64>>,
    /// Files the library does not know for which the folder of their title was scanned.
    scanned_for: Mutex<HashSet<PathBuf>>,
}

impl std::fmt::Debug for Pipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipeline").finish_non_exhaustive()
    }
}

/// The version of a title a request names, or its first.
pub fn pick_version(detail: &TitleDetail, version_id: Option<i64>) -> Result<Version> {
    match version_id {
        Some(id) => detail
            .title
            .versions
            .iter()
            .find(|v| v.id == id)
            .cloned()
            .ok_or_else(|| Error::invalid(format!("version {id} is not of title {}", detail.title.id))),
        None => detail
            .title
            .versions
            .iter()
            .min_by_key(|v| v.position)
            .cloned()
            .ok_or_else(|| Error::invalid("the title has no version")),
    }
}

/// The version files of a title go to, as far as that is said: the one the request names, else
/// the one the release was grabbed for, else the only one there is. `None` leaves it to the
/// quality of the files, see [`Pipeline::version_for`].
pub(crate) fn version_said(
    detail: &TitleDetail,
    version_id: Option<i64>,
    grab: Option<&GrabInfo>,
) -> Result<Option<Version>> {
    let versions = &detail.title.versions;
    if version_id.is_some() || versions.len() < 2 {
        return pick_version(detail, version_id).map(Some);
    }
    let grabbed = grab.filter(|g| g.title_id == Some(detail.title.id)).and_then(|g| g.version_id);
    Ok(versions.iter().find(|v| Some(v.id) == grabbed).cloned())
}

fn version_names<'a>(versions: impl IntoIterator<Item = &'a Version>) -> String {
    versions.into_iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(", ")
}

/// The recorded file that lies at `place`. On a disk that takes upper and lower case for one, its
/// name can be recorded in other letters.
async fn recorded_at<'a>(fs: &Fs, recorded: &'a [MediaFile], place: &Path) -> Option<&'a MediaFile> {
    if let Some(file) = recorded.iter().find(|file| Path::new(&file.path) == place) {
        return Some(file);
    }
    for file in recorded {
        if crate::moving::is_respelling(fs, Path::new(&file.path), place).await {
            return Some(file);
        }
    }
    None
}

/// Whether a recorded file of a version is one that a new file holding `items` takes the place
/// of. A film has one file. Of a series or an artist only a file that holds one of the items is:
/// one that is recorded without any, such as an episode the library did not know, is nobody's to
/// replace.
fn takes_the_place_of(kind: ReleaseKind, items: &[i64], file: &MediaFile) -> bool {
    kind == ReleaseKind::Movie || file.item_ids.iter().any(|item| items.contains(item))
}

/// The tracks of the releases that give way to `coming`: of each album of which every track of
/// a release in `coming` has a file among `coming` and `filed`, those of the releases of which
/// none comes.
fn superseded_tracks(items: &[Item], coming: &[i64], filed: &HashSet<i64>) -> HashSet<i64> {
    let parents: HashMap<i64, i64> = items.iter().filter_map(|i| Some((i.id, i.parent_id?))).collect();
    // A track is of a release, which is of an album.
    let release_of = |track: i64| {
        let release = *parents.get(&track)?;
        Some((*parents.get(&release)?, release))
    };
    let releases: HashSet<(i64, i64)> = coming.iter().filter_map(|&track| release_of(track)).collect();
    let whole = |release: i64| {
        let mut tracks = items.iter().filter(|i| i.parent_id == Some(release));
        tracks.all(|t| coming.contains(&t.id) || filed.contains(&t.id))
    };
    let albums: HashSet<i64> =
        releases.iter().filter(|(_, release)| whole(*release)).map(|(album, _)| *album).collect();
    items
        .iter()
        .filter(|i| i.kind == "track")
        .filter(|i| release_of(i.id).is_some_and(|of| albums.contains(&of.0) && !releases.contains(&of)))
        .map(|i| i.id)
        .collect()
}

/// The album named for each file of a request by its items: the item above the first of them
/// that has no parent.
fn albums_of<'a>(items: &[Item], named: impl Iterator<Item = &'a [i64]>) -> Vec<Option<i64>> {
    let find = |id: i64| items.iter().find(|item| item.id == id);
    let album = |ids: &[i64]| {
        let mut item = find(*ids.first()?)?;
        while let Some(parent) = item.parent_id.and_then(find) {
            item = parent;
        }
        Some(item.id)
    };
    named.map(album).collect()
}

/// The files of one folder, apart where a request says they are of different albums: those are
/// not matched as one release. Files with no album named go with the others when these name one,
/// else by themselves.
fn split_by<T>(albums: Vec<Option<i64>>, files: Vec<T>) -> Vec<Vec<T>> {
    if albums.iter().flatten().collect::<HashSet<_>>().len() < 2 {
        return vec![files];
    }
    let mut out: BTreeMap<Option<i64>, Vec<T>> = BTreeMap::new();
    for (album, file) in albums.into_iter().zip(files) {
        out.entry(album).or_default().push(file);
    }
    out.into_values().collect()
}

/// The items and the quality of each file that comes into a version of an artist.
type Coming = Vec<(Vec<i64>, i32)>;

/// What is known of a file whose media type tells files apart in groups.
struct InGroup {
    found: Identified,
    /// Where its group goes, or why that cannot be told.
    version: std::result::Result<Version, Rejection>,
}

/// What names show of media info.
pub fn naming_media_info(info: &MediaInfo) -> NamingMediaInfo {
    NamingMediaInfo {
        video_codec: info.video_codec.clone().unwrap_or_default(),
        video_bit_depth: info.video_bit_depth.unwrap_or(0),
        video_dynamic_range: info.video_dynamic_range.clone().unwrap_or_default(),
        video_dynamic_range_type: info.video_dynamic_range_type.clone().unwrap_or_default(),
        video_multi_view_count: info.video_multi_view_count,
        audio_codec: info.audio_codec.clone().unwrap_or_default(),
        audio_channels: info.audio_channels.unwrap_or(0.0),
        audio_languages: info.audio_languages.clone(),
        subtitle_languages: info.subtitles.clone(),
        audio_bitrate: info.audio_bitrate.and_then(|b| i32::try_from(b / 1000).ok()).unwrap_or(0),
        audio_bits_per_sample: info.audio_bits_per_sample.unwrap_or(0),
        audio_sample_rate: info.audio_sample_rate.unwrap_or(0),
    }
}

/// What is recorded of a file of a version, as far as the file itself says it.
pub(crate) fn record_of(
    local: &LocalFile,
    version: &Version,
    item_ids: Vec<i64>,
    relative_path: String,
) -> NewMediaFile {
    NewMediaFile {
        title_id: version.title_id,
        version_id: version.id,
        item_ids,
        relative_path,
        size: local.size,
        quality: serde_json::to_value(local.quality.stored()).unwrap_or_default(),
        quality_name: local.quality.quality.name.to_string(),
        languages: local.languages.iter().map(|l| l.name().to_string()).collect(),
        custom_formats: local.custom_formats.clone(),
        custom_format_score: local.custom_format_score,
        media_info: local.media_info.clone(),
        release_group: local.release_group.clone(),
        edition: local.edition.clone(),
        scene_name: local.scene_name.clone(),
        original_path: None,
        release_type: local.release_type.map(|t| t.as_str().to_string()),
        indexer_flags: local.grab.as_ref().map(|g| g.indexer_flags.clone()).unwrap_or_default(),
    }
}

fn extension_of(path: &Path) -> String {
    path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default()
}

fn grab_from_row(row: mediarr_downloads::entity::grab::Model) -> GrabInfo {
    let release: Option<mediarr_downloads::model::Release> = serde_json::from_value(row.release).ok();
    GrabInfo {
        grab_id: Some(row.id),
        title: row.source_title,
        download_id: row.download_id,
        client: Some(row.client_name),
        indexer: row.indexer,
        protocol: Some(row.protocol),
        quality: release.as_ref().and_then(|r| r.quality.clone()),
        languages: release.as_ref().map(|r| r.languages.clone()).unwrap_or_default(),
        indexer_flags: release.as_ref().map(|r| r.indexer_flags.clone()).unwrap_or_default(),
        size: release.as_ref().and_then(|r| r.size),
        title_id: row.title_id,
        version_id: row.version_id,
        item_ids: row
            .item_ids
            .as_array()
            .map(|a| a.iter().filter_map(serde_json::Value::as_i64).collect())
            .unwrap_or_default(),
    }
}

impl Pipeline {
    pub fn new(core: Core, releases: Arc<Releases>) -> Self {
        Self {
            folders: Folders::new(core.fs().clone()),
            known_folders: KnownFolders::default(),
            core,
            releases,
            handlers: RwLock::new(HashMap::new()),
            groups: RwLock::new(HashMap::new()),
            turns: Arc::default(),
            looked_at: Mutex::default(),
            scanned_for: Mutex::default(),
        }
    }

    pub(crate) fn turns(&self) -> &Arc<Turns> {
        &self.turns
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    pub(crate) fn folders(&self) -> &Folders {
        &self.folders
    }

    pub fn releases(&self) -> &Arc<Releases> {
        &self.releases
    }

    /// Takes over the imports of a media type, finished downloads included.
    pub fn register(self: &Arc<Self>, media_type: &str, handler: Arc<dyn MediaImport>) {
        self.handlers.write().unwrap_or_else(|e| e.into_inner()).insert(media_type.to_string(), handler);
        if let Some(downloads) = self.core.service::<Downloads>() {
            let importer = DownloadImporter {
                pipeline: self.clone(),
                told: Mutex::default(),
                unknown: Mutex::default(),
            };
            downloads.set_importer(media_type, Arc::new(importer));
        }
    }

    /// Has the files of a media type told apart in groups (see [`crate::group`]).
    pub fn register_group(&self, media_type: &str, group: Arc<dyn GroupImport>) {
        let group: Arc<dyn GroupImport> = Arc::new(ByAlbum::new(self.core.clone(), group));
        self.groups.write().unwrap_or_else(|e| e.into_inner()).insert(media_type.to_string(), group);
    }

    pub fn group_handler(&self, media_type: &str) -> Option<Arc<dyn GroupImport>> {
        self.groups.read().unwrap_or_else(|e| e.into_inner()).get(media_type).cloned()
    }

    /// Identifies those of the request's files whose media type tells files apart in groups,
    /// one group at a time; the answers by path.
    async fn identify_request(
        &self,
        request: &ImportRequest,
        detail: &TitleDetail,
        items: &[&ImportItem],
    ) -> HashMap<String, InGroup> {
        let mut out = HashMap::new();
        let Some(group) = self.group_handler(&detail.title.media_type) else { return out };
        let Ok(handler) = self.handler(&detail.title.media_type) else { return out };
        let title_id = detail.title.id;
        let mut entries = Vec::new();
        for item in items.iter().copied() {
            let grab = self.grab_of(request, item).await;
            // The error is found again, and told, when the file itself is looked at.
            let Ok(said) = version_said(detail, item.version_id, grab.as_ref()) else { continue };
            entries.push((title_id, said.map(|v| v.id), PathBuf::from(&item.path), (item, grab)));
        }
        let mut apart = Vec::new();
        for ((_, version_id, _), members) in crate::group::groups(entries) {
            let named = members.iter().map(|(item, _)| item.item_ids.as_deref().unwrap_or_default());
            let albums = albums_of(&detail.items, named);
            apart.extend(split_by(albums, members).into_iter().map(|members| (version_id, members)));
        }
        for (version_id, members) in apart {
            let mut locals = Vec::new();
            let mut given = Vec::new();
            for (item, grab) in members {
                let mut ids = item.item_ids.clone().unwrap_or_default();
                if ids.is_empty()
                    && let Some(grab) = grab.as_ref().filter(|g| g.title_id == Some(title_id))
                {
                    ids = grab.item_ids.clone();
                }
                let path = Path::new(&item.path);
                match self.local_file(handler.kind(), path, item.folder_name.clone(), grab, false).await {
                    Ok(mut local) => {
                        if let Some(quality) = item.quality {
                            local.quality = quality.resolve(handler.kind());
                        }
                        locals.push(local);
                        given.push(ids);
                    }
                    Err(error) => {
                        let found = Identified::unknown(error.to_string());
                        let version = Err(Rejection::temporary("unreadable", error.to_string()));
                        out.insert(item.path.clone(), InGroup { found, version });
                    }
                }
            }
            if locals.is_empty() {
                continue;
            }
            let context = GroupContext { new_download: !request.manual, manual: request.manual };
            let mut given: Vec<i64> = given.into_iter().flatten().collect();
            given.sort_unstable();
            given.dedup();
            // The last release named holds: one that is named itself, over that of a track.
            given.sort_by_key(|id| detail.items.iter().any(|i| i.id == *id && i.kind == "release"));
            let Ok((version, found)) =
                self.identify_group(group.as_ref(), detail, version_id, &locals, &given, context).await
            else {
                continue;
            };
            for (local, found) in locals.iter().zip(found) {
                out.insert(local.path.display().to_string(), InGroup { found, version: version.clone() });
            }
        }
        out
    }

    /// Identifies the files of one group for the version they go to, and says which that is.
    /// When nothing names it, the qualities found in the files decide, for all of them together.
    pub(crate) async fn identify_group(
        &self,
        group: &dyn GroupImport,
        detail: &TitleDetail,
        version_id: Option<i64>,
        locals: &[LocalFile],
        given: &[i64],
        context: GroupContext,
    ) -> Result<(std::result::Result<Version, Rejection>, Vec<Identified>)> {
        let first = pick_version(detail, version_id)?;
        let found = group.identify(detail, &first, locals, given, context).await;
        if version_id.is_some() || detail.title.versions.len() < 2 {
            return Ok((Ok(first), found));
        }
        let qualities: Vec<QualityModel> = locals
            .iter()
            .zip(&found)
            .map(|(local, found)| {
                found.quality.filter(|_| local.quality.quality.id == 0).unwrap_or(local.quality)
            })
            .collect();
        let version = self.version_for(detail, &qualities).await;
        let found = match &version {
            Ok(other) if other.id != first.id => group.identify(detail, other, locals, given, context).await,
            _ => found,
        };
        Ok((version, found))
    }

    /// Where files of a title with several versions go when nothing names the version: the one
    /// whose quality profile allows them. `Err` when that is none or more than one, because a
    /// guess could replace the file of the wrong version. A file of unknown quality goes with the
    /// others.
    pub(crate) async fn version_for(
        &self,
        detail: &TitleDetail,
        qualities: &[QualityModel],
    ) -> std::result::Result<Version, Rejection> {
        let mut quality: Vec<_> = qualities.iter().map(|q| q.quality).collect();
        if quality.iter().any(|q| q.id != 0) {
            quality.retain(|q| q.id != 0);
        }
        let mut allowing: Vec<&Version> = Vec::new();
        for version in &detail.title.versions {
            let profile = self.profile_of(&detail.title.media_type, version).await;
            if profile.is_none_or(|p| quality.iter().all(|q| p.allows(q.id))) {
                allowing.push(version);
            }
        }
        if let [only] = allowing.as_slice() {
            return Ok((*only).clone());
        }
        let mut quality: Vec<&str> = quality.iter().map(|q| q.name).collect();
        quality.sort_unstable();
        quality.dedup();
        let (name, quality) = (&detail.title.name, quality.join(", "));
        let message = if allowing.is_empty() {
            let versions = version_names(&detail.title.versions);
            format!(
                "{name} has several versions ({versions}), and the quality profile of none of them allows {quality}. Choose the version it goes to."
            )
        } else {
            let versions = version_names(allowing);
            format!(
                "{name} has several versions whose quality profile allows {quality} ({versions}). Choose the one it goes to."
            )
        };
        Err(Rejection::permanent("unknownVersion", message))
    }

    /// The grab a file of a request came from.
    async fn grab_of(&self, request: &ImportRequest, item: &ImportItem) -> Option<GrabInfo> {
        match (&request.grab, &item.download_id) {
            (Some(grab), _) => Some(grab.clone()),
            (None, Some(id)) => self.grab_by_download(id).await,
            (None, None) => None,
        }
    }

    pub fn handler(&self, media_type: &str) -> Result<Arc<dyn MediaImport>> {
        self.handlers.read().unwrap_or_else(|e| e.into_inner()).get(media_type).cloned().ok_or_else(|| {
            Error::invalid(format!("files of {media_type} are not imported by the library pipeline"))
        })
    }

    /// The media types whose files the pipeline handles.
    pub fn media_types(&self) -> Vec<String> {
        let mut out: Vec<String> =
            self.handlers.read().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
        out.sort();
        out
    }

    pub fn settings(&self) -> MediaManagementSettings {
        self.core.settings().get::<MediaManagementSettings>()
    }

    /// The grab a download came from, the newest when the client reused the id.
    pub async fn grab_by_download(&self, download_id: &str) -> Option<GrabInfo> {
        use mediarr_downloads::entity::grab;
        grab::Entity::find()
            .filter(grab::Column::DownloadId.eq(download_id))
            .order_by_desc(grab::Column::Id)
            .one(self.core.db().conn())
            .await
            .ok()
            .flatten()
            .map(grab_from_row)
    }

    pub async fn grab_by_id(&self, grab_id: i64) -> Option<GrabInfo> {
        use mediarr_downloads::entity::grab;
        grab::Entity::find_by_id(grab_id).one(self.core.db().conn()).await.ok().flatten().map(grab_from_row)
    }

    /// What is in a media file, when media analysis is turned on and ffprobe is found.
    pub async fn analyze(&self, path: &Path) -> Option<MediaInfo> {
        let settings = self.settings();
        if !settings.enable_media_info {
            return None;
        }
        self.core.media_analyzer().analyze(&settings.ffprobe_path, path).await
    }

    /// Whether media analysis works here at all: it is turned on, and ffprobe is there and runs.
    async fn can_analyze(&self) -> bool {
        let settings = self.settings();
        if !settings.enable_media_info {
            return false;
        }
        let Some(ffprobe) = MediaAnalyzer::locate(&settings.ffprobe_path) else { return false };
        let asked = Program::new().arg("-version").timeout(Duration::from_secs(30));
        self.core.fs().run_reader(&ffprobe, asked).await.is_ok_and(|answer| answer.success())
    }

    /// Whether the folder a file came in holds other videos that are no samples (upstream's
    /// `OtherVideoFiles`). A file that came without a folder is a download of its own.
    async fn has_other_videos(&self, kind: ReleaseKind, path: &Path, folder_name: Option<&str>) -> bool {
        if kind == ReleaseKind::Music || folder_name.is_none() {
            return false;
        }
        let mut pending = vec![download_folder(path, folder_name).to_path_buf()];
        while let Some(folder) = pending.pop() {
            // What cannot be read can hold anything, and taking a file for all episodes of a
            // release replaces them all.
            let Ok(entries) = self.core.fs().read_dir_through_links(&folder).await else { return true };
            for entry in entries {
                let name = entry.file_name.to_string_lossy();
                if entry.is_dir {
                    // Links to folders can lead round in a circle.
                    if !entry.is_symlink && !name.starts_with('.') && can_hold_media(kind, &name) {
                        pending.push(entry.path);
                    }
                } else if entry.path != path
                    && is_media(kind, &entry.path)
                    && !is_skipped_file(kind, &name)
                    && !name.to_ascii_lowercase().contains("sample")
                {
                    return true;
                }
            }
        }
        false
    }

    /// Everything known of a file before it is matched to a title.
    pub async fn local_file(
        &self,
        kind: ReleaseKind,
        path: &Path,
        folder_name: Option<String>,
        grab: Option<GrabInfo>,
        existing_file: bool,
    ) -> Result<LocalFile> {
        let meta = self.core.fs().metadata(path).await?;
        let size = i64::try_from(meta.len()).unwrap_or(i64::MAX);
        let other_videos = self.has_other_videos(kind, path, folder_name.as_deref()).await;
        let mut local = LocalFile::new(kind, path.to_path_buf(), size, folder_name, grab, existing_file);
        local.other_videos = other_videos;
        local.media_info = self.analyze(path).await;
        local.aggregate(kind);
        Ok(local)
    }

    /// The profile of a version, or the media type's first.
    pub async fn profile_of(&self, media_type: &str, version: &Version) -> Option<QualityProfile> {
        match version.profile_id {
            Some(id) => self.releases.quality_profile(id).await.ok(),
            None => self.releases.quality_profiles(media_type).await.ok()?.into_iter().next(),
        }
    }

    /// Fills in what a file's title and version say of it: its languages when nothing else does,
    /// and its formats and score.
    pub async fn score(
        &self,
        local: &mut LocalFile,
        detail: &TitleDetail,
        version: &Version,
    ) -> Vec<CustomFormat> {
        let media_type = &detail.title.media_type;
        let kind = local.file_info.kind;
        let formats = self.releases.custom_formats(media_type).await.unwrap_or_default();
        let profile = self.profile_of(media_type, version).await;
        let original = original_language_of(&detail.title);
        local.fill_in_languages(original);
        local.score(kind, &formats, profile.as_ref(), original, detail.title.year);
        formats
    }

    /// As [`Pipeline::score`], for a file about to be imported as `items`, which gets its name
    /// for the library first (upstream's `UpdateMovieCustomFormats`). That name can show what
    /// the names of the release and the file do not, such as the codec found in the file, and
    /// it counts once the file is in the library: without it, a file could be taken in as the
    /// better one and turn out to be the worse.
    pub async fn score_for_import(
        &self,
        local: &mut LocalFile,
        detail: &TitleDetail,
        version: &Version,
        items: &[i64],
    ) -> Vec<CustomFormat> {
        local.library_name = None;
        let formats = self.score(local, detail, version).await;
        if formats.is_empty() {
            return formats;
        }
        // The name can hold the names of formats, and those can match formats themselves.
        for _ in 0..3 {
            // What is wrong with a name that cannot be built, the import says.
            let Ok(name) = self.file_name_for(detail, version, items, local, &formats).await else { break };
            if local.library_name.as_ref() == Some(&name) {
                break;
            }
            local.library_name = Some(name);
            self.score(local, detail, version).await;
        }
        formats
    }

    /// The import decisions about a file for a title's version.
    #[allow(clippy::too_many_arguments)]
    pub async fn decide(
        &self,
        local: &LocalFile,
        detail: &TitleDetail,
        version: &Version,
        items: &[i64],
        existing: &[MediaFile],
        manual: bool,
    ) -> Vec<Rejection> {
        let handler = match self.handler(&detail.title.media_type) {
            Ok(handler) => handler,
            Err(error) => return vec![Rejection::permanent("unknownMediaType", error.to_string())],
        };
        let profile = self.profile_of(&detail.title.media_type, version).await;
        let history = self.core.history().of_title(detail.title.id, None).await.unwrap_or_default();
        let decision = self.core.settings().get::<DecisionSettings>();
        let settings = self.settings();
        let working_folders =
            self.core.service::<Downloads>().map(|d| d.handling().working_folders()).unwrap_or_default();
        let kind = handler.kind();
        let mut overlapping: Vec<MediaFile> =
            existing.iter().filter(|f| takes_the_place_of(kind, items, f)).cloned().collect();
        // What was noted of their formats is of the day they were imported; the new file is
        // scored with the formats there are now.
        if !overlapping.is_empty() {
            match FileFormats::load(&self.core, &detail.title.media_type).await {
                Ok(formats) => {
                    for file in &mut overlapping {
                        file.custom_formats = formats.ids(file, &detail.title);
                    }
                }
                Err(error) => {
                    let message =
                        format!("The custom formats of the existing files could not be read: {error}");
                    return vec![Rejection::temporary("customFormats", message)];
                }
            }
        }
        let folder = PathBuf::from(&version.path);
        // Only asked for a video that has none: it starts a program.
        let can_analyze = local.media_info.is_none()
            && !local.existing_file
            && kind != ReleaseKind::Music
            && self.can_analyze().await;
        let ctx = SpecContext {
            kind,
            fs: self.core.fs(),
            profile: profile.as_ref(),
            propers: decision.download_propers_and_repacks,
            existing: overlapping.iter().collect(),
            history: &history,
            working_folders,
            destination_folder: &folder,
            // The release setting of the same name is about grabbing.
            skip_free_space_check: settings.skip_free_space_check_when_importing,
            minimum_free_space: i64::from(settings.minimum_free_space_when_importing),
            runtime: handler.runtime(detail, items),
            grabbed_for: local.grab.as_ref().and_then(|g| g.title_id.map(|t| (t, g.item_ids.clone()))),
            title_id: detail.title.id,
            item_ids: items,
            manual,
            can_analyze,
        };
        if specs::grabbed_quality_differs(local) {
            tracing::debug!(file = %local.path.display(), "the quality of the grabbed release differs from the file's");
        }
        let mut rejections = specs::evaluate(local, &ctx).await;
        if !rejections.iter().any(|r| r.reason == "alreadyImported") {
            rejections.extend(
                self.refusal_of_leftover(local, version, items, &ctx.existing, &history, profile.as_ref())
                    .await,
            );
        }
        if !local.existing_file {
            match self.folder_refusal(version).await {
                Ok(refused) => rejections.extend(refused),
                Err(error) => rejections.push(Rejection::temporary("rootFolderUnknown", error.to_string())),
            }
            match self.place_in(version, &local.path).await {
                Ok(None) => {}
                Ok(Some(_)) if manual => rejections.push(Rejection::permanent(
                    "alreadyInLibrary",
                    "The file is in the title's folder already: importing it only changes what is recorded of it",
                )),
                Ok(Some(_)) => rejections.push(Rejection::permanent(
                    "alreadyInLibrary",
                    format!("The file is in the folder of {} already", detail.title.name),
                )),
                Err(error) => rejections.push(Rejection::permanent("alreadyInLibrary", error.to_string())),
            }
        }
        let naming = self.releases.naming(&detail.title.media_type).await.ok();
        rejections.extend(handler.reject(detail, local, items, &ctx.existing, naming.as_ref()));
        rejections
    }

    /// Where a file is below the folder of a version, if it is in it, whatever links or mounts
    /// its path goes through. Fails when it is in it by a path from which that cannot be told.
    async fn place_in(&self, version: &Version, file: &Path) -> Result<Option<String>> {
        let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else { return Ok(None) };
        if version.path.is_empty() {
            return Ok(None);
        }
        if !folder.components().any(|part| part == Component::ParentDir)
            && let Some(place) = relative_to(&version.path, file)
        {
            return Ok(Some(place));
        }
        let own = self.folders.real(Path::new(&version.path)).await;
        // The file can also be a link to one that is in the folder.
        let leads_to = self.folders.real(file).await;
        let mut ways = vec![(self.folders.real(folder).await, name.to_owned())];
        if let (Some(folder), Some(name)) = (leads_to.parent(), leads_to.file_name())
            && ways[0].0 != folder
        {
            ways.push((folder.to_path_buf(), name.to_owned()));
        }
        for (folder, name) in ways {
            for seen in self.folders.seen(&folder).await.into_iter().filter(|seen| !seen.part) {
                if let Some(place) = relative_to(&own.display().to_string(), &seen.path.join(&name)) {
                    return Ok(Some(place));
                }
            }
            if matches!(self.folders.relation(&folder, &own).await, Some(Relation::Is | Relation::IsInside)) {
                return Err(Error::conflict(format!(
                    "{} is in the folder {} already, under another path",
                    file.display(),
                    version.path
                )));
            }
        }
        Ok(None)
    }

    /// Why nothing can be put into the folder of a version, if so. While the disk of its root
    /// folder is away (upstream's "Root folder was not found") the import waits: files put there
    /// would lie on the disk below it, hidden once it is back.
    async fn folder_refusal(&self, version: &Version) -> Result<Option<Rejection>> {
        let root = self.core.root_folders().state_of(version.root_folder_id, &version.path).await?;
        // A title whose folder is no longer in a root folder Mediarr manages takes no files
        // (upstream Lidarr's `ArtistPathInRootFolderSpecification`).
        if version.path.is_empty() || (version.root_folder_id.is_some() && root.id.is_none()) {
            return Ok(Some(Rejection::permanent(
                "notInRootFolder",
                format!("Destination folder {} is not in a root folder", version.path),
            )));
        }
        let refusal = self.core.root_folders().refusal(version.root_folder_id, &version.path).await?;
        Ok(refusal
            .map(|why| Rejection::temporary("rootFolderNotFound", format!("Not imported for now: {why}"))))
    }

    /// The name a file of a title gets below its version's folder.
    pub async fn file_name_for(
        &self,
        detail: &TitleDetail,
        version: &Version,
        items: &[i64],
        local: &LocalFile,
        formats: &[CustomFormat],
    ) -> Result<String> {
        let handler = self.handler(&detail.title.media_type)?;
        let config = self.releases.naming(&detail.title.media_type).await?;
        let original = local.file_name();
        if !config.rename && local.existing_file {
            // Files are not renamed: one already in place stays where it is.
            return Ok(relative_to(&version.path, &local.path).unwrap_or(original));
        }
        let folder = handler.subfolder(detail, version, items, &config).filter(|f| !f.trim().is_empty());
        // Also a name with folders of its own goes into the season folder.
        let within = |name: String| match &folder {
            Some(folder) => format!("{folder}/{name}"),
            None => name,
        };
        // Without renaming a film or an episode is named after its release, where that is known,
        // else it keeps its name; the naming does that. It keeps its own name too where the
        // release was grabbed for something else, which a person can say of a file, and for a
        // track: all of an album share the name of their release.
        let grabbed_for_another = local.grab.as_ref().is_some_and(|grab| {
            grab.title_id.is_some_and(|title| title != detail.title.id)
                || (!grab.item_ids.is_empty() && !items.iter().all(|item| grab.item_ids.contains(item)))
        });
        if !config.rename && (handler.kind() == ReleaseKind::Music || grabbed_for_another) {
            return Ok(within(original));
        }
        // What the quality settings call the quality.
        let quality_title = self
            .releases
            .definitions(&detail.title.media_type)
            .await?
            .into_iter()
            .find(|definition| definition.quality == local.quality.quality.id)
            .map(|definition| definition.title);
        // A pack's name, recorded with each of its files, is no file's own: each was named at its
        // import by the name it had in the pack.
        let mut release_name = local.scene_name.clone();
        if local.existing_file && release_name.as_deref().is_some_and(|name| is_pack(handler.kind(), name)) {
            release_name = self.name_before_import(version, local).await;
        }
        let mut file = NamingFile {
            existing: local.existing_file,
            quality: Some(local.quality),
            quality_title,
            scene_name: release_name,
            relative_path: None,
            path: Some(local.path.display().to_string()),
            release_group: local.release_group.clone(),
            release_hash: local.release_hash.clone(),
            edition: local.edition.clone(),
            media_info: local.media_info.as_ref().map(naming_media_info),
            custom_formats: formats
                .iter()
                .filter(|f| local.custom_formats.contains(&f.id))
                .map(|f| NamingCustomFormat {
                    name: f.name.clone(),
                    include_when_renaming: f.include_custom_format_when_renaming,
                })
                .collect(),
            preferred_words: self.preferred_words(detail, version, local).await?,
        };
        let build = |file: NamingFile| {
            let subject = handler.naming_subject(detail, items, file);
            build_file_name(handler.kind(), &config, &subject, &extension_of(&local.path))
                .map_err(|e| Error::invalid(format!("the file name could not be built: {e}")))
        };
        let name = build(file.clone())?;
        // Trackers give releases whole sentences for titles, which can be longer than a file
        // name may be. The file's own name fits, since the file had it. Where the release alone
        // makes the name, subtitles beside the file need room for what they add to it.
        let room = if config.rename { 0 } else { ROOM_FOR_LONGER_ENDINGS };
        let fits = name.split('/').all(|part| part.len() + room <= MAX_FILE_NAME_LENGTH);
        let release = file.scene_name.as_deref().unwrap_or_default();
        if !fits
            && let Some(own) = self.name_before_import(version, local).await
            && own.len() < release.len()
        {
            file.scene_name = Some(own);
            return build(file).map(within);
        }
        Ok(within(name))
    }

    /// The preferred terms in the name of the release a file came from, of the release profiles
    /// for the title that ask for them in names.
    async fn preferred_words(
        &self,
        detail: &TitleDetail,
        version: &Version,
        local: &LocalFile,
    ) -> Result<Vec<String>> {
        let tagged = |tag: &i64| detail.title.tags.contains(tag) || version.tags.contains(tag);
        let profiles: Vec<ReleaseProfile> = self
            .releases
            .release_profiles(&detail.title.media_type)
            .await?
            .into_iter()
            .filter(|p| p.include_preferred_when_renaming && !p.preferred.is_empty())
            .filter(|p| p.tags.is_empty() || p.tags.iter().any(tagged))
            .collect();
        if profiles.is_empty() {
            return Ok(Vec::new());
        }
        let name = match &local.scene_name {
            Some(name) => name.clone(),
            None => match self.name_before_import(version, local).await {
                Some(name) => name,
                None => file_stem(&local.file_name()),
            },
        };
        Ok(terms::preferred_words(&profiles, &name))
    }

    /// The name of a file without its extension before it came into the library, where that is
    /// known.
    async fn name_before_import(&self, version: &Version, local: &LocalFile) -> Option<String> {
        use mediarr_core::entity::media_file;
        let path = if local.existing_file {
            let place = relative_to(&version.path, &local.path)?;
            let recorded = media_file::Entity::find()
                .filter(media_file::Column::VersionId.eq(version.id))
                .filter(media_file::Column::RelativePath.eq(place))
                .one(self.core.db().conn())
                .await;
            recorded.ok()??.original_path?
        } else {
            local.path.display().to_string()
        };
        Some(file_stem(&path)).filter(|name| !name.trim().is_empty())
    }

    /// Imports files; each is decided on, put in place and recorded on its own, and the
    /// results are in the order of the request. What a request holds twice for one version is
    /// imported once, from the largest file or a copy of it in a better quality. The files of one
    /// title are imported in one turn of that title (see [`crate::turns`]), so that nothing comes
    /// between those of a pack. When its files are being moved, scanned or otherwise worked on for
    /// longer than an import waits, all of them are turned down for the time being, with the
    /// reason [`BUSY`].
    pub async fn import(&self, request: ImportRequest) -> Vec<ImportResult> {
        let mut title_ids: Vec<i64> = Vec::new();
        for item in &request.items {
            if !title_ids.contains(&item.title_id) {
                title_ids.push(item.title_id);
            }
        }
        let mut results: Vec<Option<ImportResult>> = request.items.iter().map(|_| None).collect();
        for title_id in title_ids {
            let of_title = |item: &ImportItem| item.title_id == title_id;
            let imported = self
                .import_in_turn(title_id, async {
                    let items: Vec<&ImportItem> = request.items.iter().filter(|i| of_title(i)).collect();
                    self.import_of_title(&request, title_id, &items).await
                })
                .await;
            let mut imported = match imported {
                Ok(done) => done.into_iter(),
                Err(message) => {
                    tracing::debug!(title_id, %message, "files were not imported for the time being");
                    let refused = |item: &ImportItem| {
                        ImportResult::refused(&item.path, vec![Rejection::temporary(BUSY, message.clone())])
                    };
                    request.items.iter().filter(|i| of_title(i)).map(refused).collect::<Vec<_>>().into_iter()
                }
            };
            for (item, result) in request.items.iter().zip(&mut results) {
                if of_title(item) {
                    *result = imported.next();
                }
            }
        }
        let results: Vec<ImportResult> = results.into_iter().flatten().collect();
        self.settle_groups(&request.items, &results).await;
        self.scan_media_servers(&request.items, &results).await;
        results
    }

    /// Tells the group imports which items each group of imported files holds.
    async fn settle_groups(&self, items: &[ImportItem], results: &[ImportResult]) {
        let mut by_version: HashMap<(i64, Option<i64>), Vec<i64>> = HashMap::new();
        for (item, result) in items.iter().zip(results) {
            let Some(id) = result.file_id.filter(|_| result.imported) else { continue };
            let Ok(file) = self.core.files().get(id).await else { continue };
            by_version.entry((item.title_id, Some(file.version_id))).or_default().extend(file.item_ids);
        }
        for ((title_id, version_id), ids) in by_version {
            let Ok(detail) = self.core.library().get_title(title_id).await else { continue };
            let Some(group) = self.group_handler(&detail.title.media_type) else { continue };
            let Ok(version) = pick_version(&detail, version_id) else { continue };
            group.accepted(&detail, &version, &ids).await;
        }
    }

    /// Asks the media servers set to scan after imports to look at the folders that gained
    /// files (upstream's `MediaServerUpdate` on `DownloadedEpisodesImportedEvent`): the
    /// folder of each version a file went into, once. A server that sees the files under another
    /// path looks through its libraries of that kind instead.
    async fn scan_media_servers(&self, items: &[ImportItem], results: &[ImportResult]) {
        let Some(servers) = self.core.service::<mediarr_mediaservers::MediaServers>() else { return };
        let mut folders: Vec<(MediaServerLibraryKind, Vec<String>)> = Vec::new();
        for (item, result) in items.iter().zip(results) {
            if !result.imported {
                continue;
            }
            let Some(file_id) = result.file_id else { continue };
            let Ok(file) = self.core.files().get(file_id).await else { continue };
            let Ok(detail) = self.core.library().get_title(item.title_id).await else { continue };
            let Ok(version) = pick_version(&detail, Some(file.version_id)) else { continue };
            let Ok(handler) = self.handler(&detail.title.media_type) else { continue };
            let kind = match handler.kind() {
                ReleaseKind::Movie => MediaServerLibraryKind::Movie,
                ReleaseKind::Episode => MediaServerLibraryKind::Show,
                ReleaseKind::Music => MediaServerLibraryKind::Artist,
            };
            match folders.iter_mut().find(|(of, _)| *of == kind) {
                Some((_, of_kind)) if of_kind.contains(&version.path) => {}
                Some((_, of_kind)) => of_kind.push(version.path),
                None => folders.push((kind, vec![version.path])),
            }
        }
        if folders.is_empty() {
            return;
        }
        tokio::spawn(async move {
            for (kind, folders) in folders {
                let result = servers.scan_paths_for(&folders, Some(kind)).await;
                tracing::debug!(?kind, ?result, "media servers asked to scan after an import");
            }
        });
    }

    /// The files of a version that give way to another release of their album, once `coming` (the
    /// tracks and the quality of each new file) is there: upstream Lidarr removes an album's files
    /// before it imports a download of it, and both releases side by side would show the album
    /// twice. Files of a better quality than what comes stay. When a person chose the files, those of
    /// songs that are not among them stay too: Lidarr adds to what is there then, and nobody was
    /// told that anything else would go.
    async fn other_release_files(
        &self,
        detail: &TitleDetail,
        version: &Version,
        coming: &[(Vec<i64>, i32)],
        manual: bool,
    ) -> Result<Vec<MediaFile>> {
        let mut files = self.core.files().of_version(version.id).await?;
        let filed = files.iter().flat_map(|f| f.item_ids.iter().copied()).collect();
        let tracks: Vec<i64> = coming.iter().flat_map(|(tracks, _)| tracks.iter().copied()).collect();
        let superseded = superseded_tracks(&detail.items, &tracks, &filed);
        files.retain(|f| !f.item_ids.is_empty() && f.item_ids.iter().all(|t| superseded.contains(t)));
        if manual {
            // Each release has tracks of its own, and the same song is one recording on all of them.
            let recording = |track: &i64| {
                let item = detail.items.iter().find(|i| i.id == *track)?;
                item.data.get("recordingId")?.as_str().filter(|id| !id.is_empty())
            };
            let songs: HashSet<&str> = tracks.iter().filter_map(recording).collect();
            let comes = |track: &i64| recording(track).is_some_and(|song| songs.contains(song));
            files.retain(|f| f.item_ids.iter().all(comes));
        }
        if files.is_empty() {
            return Ok(files);
        }
        let Some(profile) = self.profile_of(&detail.title.media_type, version).await else {
            return Ok(Vec::new());
        };
        let worst = coming.iter().map(|(_, quality)| *quality);
        let Some(worst) = worst.min_by(|a, b| profile.compare_qualities(*a, *b, false)) else {
            return Ok(Vec::new());
        };
        files.retain(|file| {
            let quality = serde_json::from_value::<StoredQuality>(file.quality.clone())
                .map_or(0, |q| q.resolve(ReleaseKind::Music).quality.id);
            profile.compare_qualities(quality, worst, false) != std::cmp::Ordering::Greater
        });
        Ok(files)
    }

    /// The custom formats and score of files about to be replaced as they are now, which history
    /// and announcements tell, not those noted when they were imported.
    async fn score_as_now(
        &self,
        files: &mut [MediaFile],
        detail: &TitleDetail,
        version: &Version,
        formats: &[CustomFormat],
    ) {
        let Ok(handler) = self.handler(&detail.title.media_type) else { return };
        let current = FileFormats::new(handler.kind(), formats.iter().cloned());
        let profile = self.profile_of(&detail.title.media_type, version).await;
        for file in files {
            file.custom_formats = current.ids(file, &detail.title);
            file.custom_format_score = profile.as_ref().map_or(0, |p| p.format_score(&file.custom_formats));
        }
    }

    /// Imports the files of one title that `items` names; one result for each, in their order.
    /// The caller has the turn of the title.
    async fn import_of_title(
        &self,
        request: &ImportRequest,
        title_id: i64,
        items: &[&ImportItem],
    ) -> Vec<ImportResult> {
        let failed = |item: &ImportItem, error: Error| {
            tracing::warn!(file = %item.path, %error, "a file could not be imported");
            ImportResult::failed(&item.path, error)
        };
        let title = async {
            let mut detail = self.core.library().get_title(title_id).await?;
            let handler = self.handler(&detail.title.media_type)?;
            let (mut waits, mut scanned) = (None, false);
            for version in &detail.title.versions {
                if waits.is_some() || !self.is_folder_there(version).await {
                    continue;
                }
                waits = self.recover_from_script(version).await?;
                // An older program recorded the songs of live albums as those of the studio album,
                // which would have them deleted with its files, and some files without a quality.
                if waits.is_none() && self.has_records_to_check(&detail, version).await? {
                    self.scan_version(&detail, version, true).await?;
                    scanned = true;
                }
            }
            if scanned {
                detail = self.core.library().get_title(title_id).await?;
            }
            Ok::<_, Error>((detail, handler, waits))
        };
        let (detail, handler, waits) = match title.await {
            Ok(found) => found,
            Err(error) => {
                let message = error.to_string();
                return items.iter().map(|item| failed(item, Error::invalid(message.clone()))).collect();
            }
        };
        let kind = handler.kind();
        if let Some(why) = waits {
            let refused = |item: &&ImportItem| {
                ImportResult::refused(&item.path, vec![Rejection::temporary(BUSY, why.clone())])
            };
            return items.iter().map(refused).collect();
        }
        let identified = self.identify_request(request, &detail, items).await;
        let mut results: Vec<Option<ImportResult>> = items.iter().map(|_| None).collect();
        let mut ready = Vec::with_capacity(items.len());
        let mut held: Vec<Held> = Vec::new();
        for (place, item) in items.iter().enumerate() {
            let unplaced = match self
                .prepare(request, item, &detail, handler.as_ref(), identified.get(&item.path))
                .await
            {
                Ok(Ok(file)) => {
                    ready.push((place, file));
                    continue;
                }
                Ok(Err(unplaced)) => *unplaced,
                // One that cannot even be looked at can be the largest of all.
                Err(error) => Unplaced { answer: failed(item, error), items: Vec::new(), size: i64::MAX },
            };
            let Unplaced { answer, items, size } = unplaced;
            held.push(Held { version_id: None, items, size, became: Became::Waits });
            results[place] = Some(answer);
        }
        // In the order of the title, so that history and announcements follow the episodes. Of
        // several files with the same content the largest comes first: a making-of or a sample
        // is smaller than the film (upstream's `ImportApprovedMovie`).
        ready.sort_by_key(|(_, file)| {
            let first = detail.items.iter().position(|item| file.items.contains(&item.id));
            (first.unwrap_or(usize::MAX), std::cmp::Reverse(file.local.size))
        });
        if kind != ReleaseKind::Music {
            ready = self.better_copies_first(&detail, ready).await;
        }
        // What comes into each version of an artist, and which of its tracks give way to that.
        let mut coming: HashMap<i64, (Version, Coming)> = HashMap::new();
        if kind == ReleaseKind::Music {
            for (_, file) in &ready {
                let of_version = coming.entry(file.version.id);
                let (_, files) = of_version.or_insert_with(|| (file.version.clone(), Vec::new()));
                files.push((file.items.clone(), file.local.quality.quality.id));
            }
        }
        let mut outdated: HashSet<i64> = HashSet::new();
        for (version, files) in coming.values() {
            match self.other_release_files(&detail, version, files, request.manual).await {
                Ok(old) => outdated.extend(old.into_iter().flat_map(|f| f.item_ids)),
                Err(error) => tracing::warn!(%error, "the files of an artist could not be read"),
            }
        }
        if kind == ReleaseKind::Music
            && let Err(error) = self.set_albums_apart(&detail, &mut ready, &outdated).await
        {
            tracing::warn!(%error, "whether the names of the files are free could not be read");
        }
        let in_place = if request.manual { self.recorded_among(&detail, items).await } else { Vec::new() };
        // Those that did come in, from outside the library.
        let mut arrived: HashMap<i64, Coming> = HashMap::new();
        for (place, mut file) in ready {
            let item = items[place];
            if let Some(other) = held.iter().find(|other| other.is_in(kind, &file)) {
                let refused = other.refuses(kind, &file).into_iter().collect();
                results[place] = Some(ImportResult::refused(&item.path, refused));
                continue;
            }
            file.instead = held.iter().find_map(|other| other.refuses(kind, &file));
            let (version_id, held_items) = (file.version.id, file.items.clone());
            let (size, run_time) = (file.local.size, file.local.run_time());
            let quality = file.local.quality.quality.id;
            let from_outside = kind == ReleaseKind::Music
                && !(request.manual
                    && matches!(self.place_in(&file.version, Path::new(&item.path)).await, Ok(Some(_))));
            let imported = self.import_one(request, item, &detail, handler.as_ref(), file, &outdated).await;
            let result = match imported {
                Ok(result) => result,
                Err(error) => failed(item, error),
            };
            if result.imported && from_outside {
                arrived.entry(version_id).or_default().push((held_items.clone(), quality));
            }
            if let Some(became) = Became::of(kind, &result, run_time) {
                held.push(Held { version_id: Some(version_id), items: held_items, size, became });
            }
            results[place] = Some(result);
        }
        for (version_id, files) in arrived {
            let Some((version, _)) = coming.get(&version_id) else { continue };
            if let Err(error) = self.delete_other_releases(&detail, version, &files, request.manual).await {
                tracing::warn!(
                    title = %detail.title.name, %error,
                    "the files of an album's other release could not be deleted"
                );
            }
        }
        self.forget_emptied(&in_place).await;
        results.into_iter().flatten().collect()
    }

    /// The ids of the files among `items` that are recorded for an episode or a track already.
    async fn recorded_among(&self, detail: &TitleDetail, items: &[&ImportItem]) -> Vec<i64> {
        let mut out = Vec::new();
        for version in &detail.title.versions {
            let recorded = self.core.files().of_version(version.id).await.unwrap_or_default();
            let sent = |file: &MediaFile| items.iter().any(|item| item.path == file.path);
            out.extend(recorded.iter().filter(|f| !f.item_ids.is_empty() && sent(f)).map(|f| f.id));
        }
        out
    }

    /// Removes the records of those files that had to give all they were recorded for to another
    /// one, and got nothing of their own because their turn was refused: a record for nothing
    /// keeps the title from being renamed. The files stay on disk, where a scan looks at them.
    async fn forget_emptied(&self, ids: &[i64]) {
        for id in ids {
            let is_empty = self.core.files().get(*id).await.is_ok_and(|file| file.item_ids.is_empty());
            if is_empty && let Err(error) = self.core.files().remove(*id).await {
                tracing::warn!(%error, "the record of a file that is of no episode could not be removed");
            }
        }
    }

    /// Puts the copies of a film or an episode in a better quality before the largest one: a
    /// release can hold it as an x265 file in 1080p beside a larger x264 file in 720p. The quality
    /// alone does not say it, because a making-of has that of the release it came with.
    async fn better_copies_first(
        &self,
        detail: &TitleDetail,
        mut files: Vec<(usize, Ready)>,
    ) -> Vec<(usize, Ready)> {
        if files.len() < 2 {
            return files;
        }
        let mut profiles: HashMap<i64, Option<QualityProfile>> = HashMap::new();
        for version in &detail.title.versions {
            profiles.insert(version.id, self.profile_of(&detail.title.media_type, version).await);
        }
        let mut out = Vec::with_capacity(files.len());
        while let Some((_, largest)) = files.first() {
            let profile = profiles.get(&largest.version.id).and_then(Option::as_ref);
            let better = |file: &Ready, than: &Ready| {
                let quality = file.local.quality.quality.id;
                profile.is_some_and(|p| {
                    p.allows(quality)
                        && p.compare_qualities(quality, than.local.quality.quality.id, false)
                            == std::cmp::Ordering::Greater
                })
            };
            let mut next = 0;
            for (place, (_, file)) in files.iter().enumerate() {
                if file.version.id == largest.version.id
                    && file.items == largest.items
                    && file.local.may_be_copy(largest.local.run_time())
                    && better(file, &files[next].1)
                {
                    next = place;
                }
            }
            out.push(files.remove(next));
        }
        out
    }

    /// Deletes what [`Pipeline::other_release_files`] finds, now that the new files are in place.
    async fn delete_other_releases(
        &self,
        detail: &TitleDetail,
        version: &Version,
        coming: &[(Vec<i64>, i32)],
        manual: bool,
    ) -> Result<()> {
        let mut old = self.other_release_files(detail, version, coming, manual).await?;
        if old.is_empty() {
            return Ok(());
        }
        let formats = self.releases.custom_formats(&detail.title.media_type).await.unwrap_or_default();
        self.score_as_now(&mut old, detail, version, &formats).await;
        let title = title_info(&self.core, &detail.title, Some(version)).await;
        let recorded = self.core.files().of_version(version.id).await?;
        let stay = recorded.iter().filter(|file| !old.iter().any(|o| o.id == file.id));
        let stay: Vec<&Path> = stay.map(|file| Path::new(&file.path)).collect();
        self.delete_replaced(detail, version, &title, &old, &formats, &stay).await.map(|_| ())
    }

    /// Gathers what is known of a file: where it goes and what it holds. `Err` is the answer for
    /// a file of which that cannot be told.
    async fn prepare(
        &self,
        request: &ImportRequest,
        item: &ImportItem,
        detail: &TitleDetail,
        handler: &dyn MediaImport,
        in_group: Option<&InGroup>,
    ) -> Result<std::result::Result<Ready, Box<Unplaced>>> {
        let kind = handler.kind();
        let source = PathBuf::from(&item.path);
        let grab = self.grab_of(request, item).await;
        let said = version_said(detail, item.version_id, grab.as_ref())?;
        let identified = in_group.map(|g| &g.found);
        let mut local = self.local_file(kind, &source, item.folder_name.clone(), grab, false).await?;
        // For a download of the queue the decisions ask by its id what came in from it before.
        if request.manual || local.grab.is_none() {
            self.recall_other_videos(detail, &mut local).await?;
        }
        if let Some(quality) = item.quality {
            local.quality = quality.resolve(kind);
        }
        if let Some(languages) = &item.languages {
            local.languages = languages.iter().filter_map(|l| Language::by_name(l)).collect();
        }
        if let Some(group) = item.release_group.as_ref().filter(|g| !g.trim().is_empty()) {
            local.release_group = Some(group.trim().to_string());
        }
        if let Some(edition) = item.edition.as_ref().filter(|e| !e.trim().is_empty()) {
            local.edition = Some(edition.trim().to_string());
        }
        if let Some(found) = identified {
            if item.quality.is_none()
                && let Some(quality) = found.quality.filter(|_| local.quality.quality.id == 0)
            {
                local.quality = quality;
            }
            if local.media_info.is_none() {
                local.media_info = found.media_info.clone();
            }
        }
        // The tracks a person names are the ones, whatever the tags were matched to. Naming an
        // album only narrows the matching.
        let track = |id: &i64| detail.items.iter().any(|i| i.id == *id && i.kind == "track");
        let items = match (identified.map(|f| &f.items), &item.item_ids) {
            (Some(_), Some(ids)) if request.manual && !ids.is_empty() && ids.iter().all(track) => ids.clone(),
            (Some(Ok(ids)), _) => ids.clone(),
            (Some(Err(reason)), _) => return Ok(Err(Unplaced::unmatched(&item.path, reason.clone()))),
            // Only a film's file holds nothing in particular. For the others an empty list says that
            // whoever asks does not know, as the list of a manual import does.
            (None, Some(ids)) if !ids.is_empty() || kind == ReleaseKind::Movie => ids.clone(),
            (None, _) => match handler.items_of(detail, &local) {
                Ok(ids) => ids,
                Err(reason) => return Ok(Err(Unplaced::unmatched(&item.path, reason))),
            },
        };
        let version = match (said, in_group) {
            (Some(version), _) => Ok(version),
            (None, Some(group)) => group.version.clone(),
            (None, None) => self.version_for(detail, &[local.quality]).await,
        };
        let version = match version {
            Ok(version) => version,
            Err(unknown) => {
                let answer = ImportResult::refused(&item.path, vec![unknown]);
                return Ok(Err(Box::new(Unplaced { answer, items, size: local.size })));
            }
        };
        let rejections = identified.map(|found| found.rejections.clone()).unwrap_or_default();
        Ok(Ok(Ready { local, version, items, rejections, instead: None, folder: None }))
    }

    /// Without renaming all tracks of an artist go into one folder under the names they came
    /// with, and a name such as `01.flac` is that of many. An album whose files cannot all have
    /// theirs there goes into a folder of its own.
    async fn set_albums_apart(
        &self,
        detail: &TitleDetail,
        ready: &mut [(usize, Ready)],
        outdated: &HashSet<i64>,
    ) -> Result<()> {
        let media_type = &detail.title.media_type;
        let Some(group) = self.group_handler(media_type) else { return Ok(()) };
        if self.releases.naming(media_type).await?.rename {
            return Ok(());
        }
        let above = |id: i64| detail.items.iter().find(|i| i.id == id).and_then(|i| i.parent_id);
        let album_of = |file: &Ready| {
            let album = file.items.first().and_then(|track| above(*track)).and_then(above);
            (file.version.id, album)
        };
        let name_of = |file: &Ready| (file.version.id, file.local.file_name().to_lowercase());
        let mut names: HashMap<(i64, String), usize> = HashMap::new();
        let mut recorded: HashMap<i64, Vec<MediaFile>> = HashMap::new();
        for (_, file) in ready.iter() {
            *names.entry(name_of(file)).or_default() += 1;
            if let std::collections::hash_map::Entry::Vacant(place) = recorded.entry(file.version.id) {
                place.insert(self.core.files().of_version(file.version.id).await?);
            }
        }
        let mut apart = HashSet::new();
        for (_, file) in ready.iter() {
            let place = PathBuf::from(join_path(&file.version.path, &file.local.file_name()));
            let holder = recorded_at(self.core.fs(), &recorded[&file.version.id], &place).await;
            let taken = match holder {
                _ if place == file.local.path => false,
                Some(old) => {
                    let is_outdated = |track: &i64| outdated.contains(track);
                    !takes_the_place_of(ReleaseKind::Music, &file.items, old)
                        && (old.item_ids.is_empty() || !old.item_ids.iter().all(is_outdated))
                }
                None => self.core.fs().symlink_metadata(&place).await.is_ok(),
            };
            if taken || names[&name_of(file)] > 1 {
                apart.insert(album_of(file));
            }
        }
        for (_, file) in ready.iter_mut().filter(|(_, file)| apart.contains(&album_of(file))) {
            file.folder = group.folder_apart(detail, &file.items);
        }
        Ok(())
    }

    /// Decides on one file, puts it in place and records it. The caller has the turn of its
    /// title.
    async fn import_one(
        &self,
        request: &ImportRequest,
        item: &ImportItem,
        detail: &TitleDetail,
        handler: &dyn MediaImport,
        file: Ready,
        outdated: &HashSet<i64>,
    ) -> Result<ImportResult> {
        let source = PathBuf::from(&item.path);
        if request.manual
            && file.instead.is_none()
            && let Some(place) = self.place_in(&file.version, &source).await?
        {
            return self.record_in_place(request, item, detail, handler.kind(), file, place).await;
        }
        let Ready { mut local, version, items, rejections: of_group, instead, folder } = file;
        let formats = self.score_for_import(&mut local, detail, &version, &items).await;
        let existing = self.core.files().of_version(version.id).await?;
        let mut rejections = self.decide(&local, detail, &version, &items, &existing, request.manual).await;
        rejections.extend(of_group);
        if request.manual {
            rejections.retain(Rejection::holds_for_a_person);
        }
        if rejections.is_empty() {
            rejections.extend(instead);
        }
        if !rejections.is_empty() {
            return Ok(ImportResult::refused(&item.path, rejections));
        }
        let relative = match (&local.library_name, folder) {
            (Some(name), _) => name.clone(),
            (None, Some(folder)) => format!("{folder}/{}", local.file_name()),
            (None, None) => self.file_name_for(detail, &version, &items, &local, &formats).await?,
        };
        let mut destination = PathBuf::from(join_path(&version.path, &relative));
        let mut replaced: Vec<MediaFile> =
            existing.iter().filter(|f| takes_the_place_of(handler.kind(), &items, f)).cloned().collect();
        let there = recorded_at(self.core.fs(), &existing, &destination).await;
        let is_replaced = |files: &[MediaFile]| there.is_some_and(|old| files.iter().any(|f| f.id == old.id));
        // A file of another release of the album can have the very name of the new one.
        if let Some(old) = there
            && !is_replaced(&replaced)
            && !old.item_ids.is_empty()
            && old.item_ids.iter().all(|track| outdated.contains(track))
        {
            replaced.push(old.clone());
        }
        self.score_as_now(&mut replaced, detail, &version, &formats).await;
        self.recover_set_aside(&replaced).await;
        if self.core.fs().symlink_metadata(&destination).await.is_ok() && !is_replaced(&replaced) {
            let whose = if there.is_some() {
                "is recorded in the library as something else"
            } else {
                self.scan_for(detail.title.id, handler.kind(), &destination).await;
                "is not a file of the library"
            };
            let message = format!("{} already exists and {whose}", destination.display());
            return Ok(ImportResult::failed(&item.path, message));
        }
        let settings = self.settings();
        let title = title_info(&self.core, &detail.title, Some(&version)).await;
        let root = self.root_of(&version).await?;
        // The new file first, then the old ones go, so that an import that fails leaves them. An
        // import script puts the file at its final place itself: an old file that is in its way
        // there is set aside until the script is done.
        let fs = self.core.fs();
        let (mut scripted, mut made_anew) = (None, Vec::new());
        if settings.use_script_import && !settings.script_import_path.trim().is_empty() {
            let mut note = script::set_aside(fs, &version, &replaced, &source, &relative).await?;
            let placing = Placing {
                handler,
                detail,
                title: &title,
                version: &version,
                local: &local,
                items: &items,
                replaced: &replaced,
                source: &source,
                destination: &destination,
                request,
            };
            let extras = crate::extras::before_script(self, version.id, &replaced).await;
            let done = match self.write_note(version.id, &note).await {
                Ok(()) => self.script_import(&placing).await,
                Err(error) => Err(error),
            };
            let written = match &done {
                Ok(Some(done)) => {
                    note.done(&version, &done.file);
                    self.write_note(version.id, &note).await
                }
                _ => Ok(()),
            };
            if !matches!(done, Ok(Some(_))) || written.is_err() {
                self.undo_script(&version, &note, &replaced).await;
            }
            written?;
            scripted = done?.map(|done| (done, note));
            if scripted.is_some() {
                made_anew = crate::extras::made_since(fs, extras).await;
            }
        }
        let deleted;
        let moved = match &scripted {
            Some((done, note)) => {
                crate::extras::keep(self, version.id, &done.extra_files).await;
                crate::extras::keep(self, version.id, &made_anew).await;
                match self.delete_replaced(detail, &version, &title, &replaced, &formats, &[&done.file]).await
                {
                    Ok(gone) => deleted = gone,
                    Err(error) => {
                        self.undo_script(&version, note, &replaced).await;
                        return Err(error);
                    }
                }
                // It can have made another file of the one it was given.
                if let Ok(meta) = fs.metadata(&done.file).await {
                    local.size = i64::try_from(meta.len()).unwrap_or(local.size);
                }
                if let Some(info) = self.analyze(&done.file).await {
                    local.media_info = Some(info);
                }
                destination = done.file.clone();
                if done.rename && local.library_name.is_none() {
                    match self.file_name_for(detail, &version, &items, &local, &formats).await {
                        Ok(name) => {
                            let mut wanted = PathBuf::from(join_path(&version.path, &name));
                            wanted.set_extension(destination.extension().unwrap_or_default());
                            destination = self.name_made_file(&root, destination, &wanted).await;
                        }
                        Err(error) => tracing::warn!(%error, "a file keeps the name the script gave it"),
                    }
                }
                done.how
            }
            None => {
                let (mode, must_stay) = (request.mode, request.source_must_stay);
                let within = download_folder(&source, item.folder_name.as_deref());
                if let Some(parent) = destination.parent() {
                    let made = transfer::ensure_folder(fs, &settings, &root, parent).await;
                    made.map_err(Error::invalid)?;
                }
                let mut replaces = false;
                for old in &replaced {
                    replaces |= fs.symlink_metadata(Path::new(&old.path)).await.is_ok();
                }
                let staged = transfer::stage_within(
                    fs,
                    &settings,
                    &source,
                    &destination,
                    mode,
                    must_stay,
                    within,
                    replaces,
                )
                .await
                .map_err(Error::invalid)?;
                let place = [staged.place()];
                match self.delete_replaced(detail, &version, &title, &replaced, &formats, &place).await {
                    Ok(gone) => deleted = gone,
                    Err(error) => {
                        staged.take_back(fs).await;
                        return Err(error);
                    }
                }
                staged.finish(fs, &settings).await.map_err(Error::invalid)?
            }
        };
        tracing::info!(from = %source.display(), to = %destination.display(), how = ?moved, "imported a file");
        transfer::set_file_date(
            self.core.fs(),
            &settings,
            &destination,
            handler.release_date(detail, &items),
        )
        .await;
        let media_info = match &local.media_info {
            Some(info) => Some(info.clone()),
            None => self.analyze(&destination).await,
        };
        let relative = relative_to(&version.path, &destination).unwrap_or(relative);
        let record = self
            .core
            .files()
            .add(NewMediaFile {
                media_info,
                original_path: Some(source.display().to_string()),
                ..record_of(&local, &version, items.clone(), relative)
            })
            .await?;
        if let Some((done, _)) = &scripted {
            self.remove_note(version.id).await;
            crate::extras::record_made(self, &version, &record, &done.file, &done.extra_files).await;
            if let Some(folder) = destination.parent().filter(|_| !made_anew.is_empty()) {
                crate::extras::record_beside(self, &version, folder).await;
            }
        }
        if settings.import_extra_files && !scripted.is_some_and(|(done, _)| done.leave_extras) {
            crate::extras::import_extras(self, &local, &record, request).await;
        }
        if let Some(group) = self.group_handler(&detail.title.media_type) {
            group.imported(&record, true).await;
        }
        let mut data: std::collections::BTreeMap<String, String> = [
            ("droppedPath".to_string(), source.display().to_string()),
            ("importedPath".to_string(), destination.display().to_string()),
            ("size".to_string(), local.size.to_string()),
        ]
        .into_iter()
        .collect();
        if let Some(grab) = &local.grab {
            if let Some(client) = &grab.client {
                data.insert("downloadClient".into(), client.clone());
                data.insert("downloadClientName".into(), client.clone());
            }
            if let Some(indexer) = &grab.indexer {
                data.insert("indexer".into(), indexer.clone());
            }
        }
        if let Some(group) = &local.release_group {
            data.insert("releaseGroup".into(), group.clone());
        }
        if !replaced.is_empty() {
            data.insert("reason".into(), "Upgrade".into());
        }
        self.core
            .history()
            .record(NewHistory {
                media_type: detail.title.media_type.clone(),
                title_id: Some(detail.title.id),
                version_id: Some(version.id),
                item_ids: items.clone(),
                event_type: Some(HistoryEventType::DownloadFolderImported),
                source_title: local.scene_name.clone().unwrap_or_else(|| local.file_name()),
                quality: Some(record.quality.clone()),
                quality_name: Some(record.quality_name.clone()),
                languages: record.languages.clone(),
                custom_formats: local.custom_format_names.clone(),
                custom_format_score: local.custom_format_score,
                download_id: local.grab.as_ref().and_then(|g| g.download_id.clone()),
                data,
            })
            .await?;
        let release = match &local.grab {
            Some(grab) => {
                let quality = Some(record.quality_name.clone());
                let (formats, score) = (&local.custom_format_names, local.custom_format_score);
                Some(release_info(&self.core, Some(handler.kind()), grab, quality, formats, score).await)
            }
            None => None,
        };
        self.core.events().announce(Body::Download {
            title,
            items: item_infos(&detail.items, &items),
            file: file_info(&record, &local.custom_format_names, Some(source.display().to_string())),
            release,
            is_upgrade: !deleted.is_empty(),
            deleted_files: deleted,
        });
        Ok(ImportResult {
            path: item.path.clone(),
            imported: true,
            destination: Some(destination.display().to_string()),
            file_id: Some(record.id),
            rejections: Vec::new(),
            errors: Vec::new(),
        })
    }

    /// Has the folder of a title scanned (as upstream does), because a file that the library does
    /// not know is where a new one is to go. It may have been put there just before Mediarr was
    /// stopped. Once for each file: what one scan leaves out the next one does too.
    async fn scan_for(&self, title_id: i64, kind: ReleaseKind, file: &Path) {
        let is_first = self.scanned_for.lock().unwrap_or_else(|e| e.into_inner()).insert(file.to_path_buf());
        if !is_first || self.core.fs().safe_mode() {
            return;
        }
        let (name, body) = match kind {
            ReleaseKind::Movie => ("RescanMovie", json!({ "movieIds": [title_id] })),
            ReleaseKind::Episode => ("RescanSeries", json!({ "seriesIds": [title_id] })),
            ReleaseKind::Music => ("RescanFolders", json!({ "artistIds": [title_id] })),
        };
        if let Err(error) = self.core.commands().push(name, body, Priority::Normal, Trigger::System).await {
            tracing::warn!(file = %file.display(), %error, "the folder of a title could not be scanned");
        }
    }

    /// Records what a person says of a file that is in its version's folder already. Nothing is
    /// moved, deleted or announced (upstream's `ManualImportService` with an existing file). What
    /// the request leaves out stays as it was recorded.
    async fn record_in_place(
        &self,
        request: &ImportRequest,
        item: &ImportItem,
        detail: &TitleDetail,
        kind: ReleaseKind,
        file: Ready,
        place: String,
    ) -> Result<ImportResult> {
        let Ready { mut local, version, items, .. } = file;
        let files = self.core.files();
        let recorded = files.of_version(version.id).await?;
        let known = recorded.iter().find(|f| f.relative_path == place);
        local.path = PathBuf::from(join_path(&version.path, &place));
        if let Some(known) = known {
            let said = local.clone();
            local.take_over(known);
            if item.quality.is_some() {
                local.quality = said.quality;
            }
            if item.languages.is_some() {
                local.languages = said.languages;
            }
            if item.release_group.as_ref().is_some_and(|text| !text.trim().is_empty()) {
                local.release_group = said.release_group;
            }
            if item.edition.as_ref().is_some_and(|text| !text.trim().is_empty()) {
                local.edition = said.edition;
            }
        }
        self.score(&mut local, detail, &version).await;
        let mut new = record_of(&local, &version, items, place);
        let record = match known {
            Some(known) => {
                let before = MediaFiles::as_new(known);
                new.original_path = before.original_path;
                new.indexer_flags = before.indexer_flags;
                files.update(known.id, new).await?
            }
            None => files.add(new).await?,
        };
        // A film has one file, and so has an episode or a track, and this is it. The others stay on
        // disk, and are recorded for what else they hold.
        for other in recorded.iter().filter(|f| f.id != record.id) {
            let rest: Vec<i64> =
                other.item_ids.iter().copied().filter(|item| !record.item_ids.contains(item)).collect();
            if kind != ReleaseKind::Movie && rest.len() == other.item_ids.len() {
                continue;
            }
            // One whose own turn comes in the same request keeps what is recorded of it.
            let is_asked_for = request.items.iter().any(|item| item.path == other.path);
            if kind == ReleaseKind::Movie || (rest.is_empty() && !is_asked_for) {
                files.remove(other.id).await?;
            } else {
                files.update(other.id, NewMediaFile { item_ids: rest, ..MediaFiles::as_new(other) }).await?;
            }
        }
        if let Some(group) = self.group_handler(&detail.title.media_type) {
            group.imported(&record, false).await;
        }
        tracing::info!(file = %record.path, "recorded a file that was in its title's folder already");
        Ok(ImportResult {
            path: item.path.clone(),
            imported: true,
            destination: Some(record.path),
            file_id: Some(record.id),
            rejections: Vec::new(),
            errors: Vec::new(),
        })
    }

    /// Deletes the files a new one takes the place of (into the recycle bin when one is set),
    /// with what lies beside them, and tells of it. At the places in `new` lie the files that
    /// stay: that can be the very place of an old one that is gone from the disk.
    async fn delete_replaced(
        &self,
        detail: &TitleDetail,
        version: &Version,
        title: &TitleInfo,
        replaced: &[MediaFile],
        formats: &[CustomFormat],
        new: &[&Path],
    ) -> Result<Vec<FileInfo>> {
        let fs = self.core.fs();
        let title_folder = Path::new(&version.path).file_name().map(|n| n.to_string_lossy().into_owned());
        let mut deleted: Vec<FileInfo> = Vec::new();
        for old in replaced {
            let names = format_names(formats, &old.custom_formats);
            let path = Path::new(&old.path);
            let aside = script::aside(old);
            let lies = if fs.symlink_metadata(&aside).await.is_ok() { &*aside } else { path };
            let mut is_new = false;
            for place in new {
                is_new |= lies == *place || crate::moving::is_respelling(fs, lies, place).await;
            }
            // The file before its subtitles: when it cannot be deleted, it keeps them.
            let recycled = if !is_new && fs.exists(lies).await {
                let name = path.file_name().unwrap_or(lies.as_os_str());
                self.core.recycle_bin().delete_file_named(lies, name, title_folder.as_deref()).await?
            } else {
                None
            };
            crate::extras::delete_extras_of(self, old).await;
            self.core.files().remove(old.id).await?;
            let mut info = file_info(old, &names, None);
            info.recycle_bin_path = recycled.map(|path| path.display().to_string());
            self.core
                .history()
                .record(NewHistory {
                    media_type: detail.title.media_type.clone(),
                    title_id: Some(detail.title.id),
                    version_id: Some(version.id),
                    item_ids: old.item_ids.clone(),
                    event_type: Some(HistoryEventType::FileDeleted),
                    source_title: old.relative_path.clone(),
                    quality: Some(old.quality.clone()),
                    quality_name: Some(old.quality_name.clone()),
                    languages: old.languages.clone(),
                    custom_formats: names,
                    custom_format_score: old.custom_format_score,
                    download_id: None,
                    data: [("reason".to_string(), "Upgrade".to_string())].into_iter().collect(),
                })
                .await?;
            self.core.events().announce(Body::FileDelete {
                title: title.clone(),
                items: item_infos(&detail.items, &old.item_ids),
                file: info.clone(),
                reason: DeleteReason::Upgrade,
            });
            deleted.push(info);
        }
        Ok(deleted)
    }

    /// What was imported from a download since it was grabbed; what came before that is of an
    /// earlier download with the same id. Unread history counts as none, which leaves the
    /// download waiting for the next check.
    async fn imported_since_grab(&self, job: &ImportJob) -> Vec<HistoryRecord> {
        let mut history = match self.core.history().of_download(&job.download_id).await {
            Ok(history) => history,
            Err(error) => {
                tracing::warn!(download = %job.release.title, %error, "the history of a download could not be read");
                return Vec::new();
            }
        };
        keep_of_version(&mut history, job);
        keep_imported_since_grab(&mut history);
        history
    }

    /// Whether a person has taken what a download holds into the library: since it was grabbed,
    /// at least as many items were imported from it as it was grabbed for, and nothing is left in
    /// it that did not come in from where it lies, samples aside (upstream marks a download
    /// imported after a manual import). Of music only the latter counts: it is grabbed by the
    /// album and imported by the track, and a song can have `sample` in its name.
    async fn was_taken_in(&self, kind: ReleaseKind, job: &ImportJob, left: &[PathBuf]) -> bool {
        let since = self.imported_since_grab(job).await;
        let imported: HashSet<&str> =
            since.iter().filter_map(|h| h.data.get("droppedPath").map(String::as_str)).collect();
        let items: HashSet<i64> = since.iter().flat_map(|h| h.item_ids.iter().copied()).collect();
        let enough = kind == ReleaseKind::Music || items.len() >= job.item_ids.len();
        let is_in =
            |path: &PathBuf| is_called_sample(kind, path) || imported.contains(&*path.display().to_string());
        !imported.is_empty() && enough && left.iter().all(is_in)
    }

    /// Whether every media file of a download is in the library now that `results` were imported
    /// from it by hand.
    pub(crate) async fn all_of_download_is_in(&self, download_id: &str, results: &[ImportResult]) -> bool {
        let Some(first) = results.first().and_then(|r| r.file_id) else { return false };
        if !results.iter().all(|r| r.imported) {
            return false;
        }
        let read = async {
            let title_id = self.core.files().get(first).await?.title_id;
            let media_type = self.core.library().get_title(title_id).await?.title.media_type;
            let kind = self.handler(&media_type)?.kind();
            let folder = PathBuf::from(self.folder_of_download(download_id).await?);
            let left = if self.core.fs().exists(&folder).await {
                self.media_files_in(kind, &folder).await?
            } else {
                Vec::new()
            };
            let mut before = self.core.history().of_download(download_id).await?;
            // Without a grab nothing says when this download came: one that was here before can
            // have had the same id.
            if before.iter().any(|h| h.event_type == HistoryEventType::Grabbed) {
                keep_imported_since_grab(&mut before);
            } else {
                before.clear();
            }
            Ok::<_, Error>((kind, left, before))
        };
        let (kind, left, before) = match read.await {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!(download_id, %error, "what is left of a download could not be read");
                return false;
            }
        };
        let imported: HashSet<&str> = results
            .iter()
            .map(|r| r.path.as_str())
            .chain(before.iter().filter_map(|h| h.data.get("droppedPath").map(String::as_str)))
            .collect();
        left.iter()
            .all(|path| is_called_sample(kind, path) || imported.contains(&*path.display().to_string()))
    }

    /// Whether everything a release was grabbed for came into the library from its download, now
    /// or at an earlier check: each episode, or of each album every track of one of its releases
    /// (upstream's `TrackedDownloadAlreadyImported`). What else the download holds, such as an
    /// opening without credits, is no reason to keep it waiting.
    async fn all_grabbed_are_in(&self, kind: ReleaseKind, job: &ImportJob) -> bool {
        if job.item_ids.is_empty() {
            return false;
        }
        let since = self.imported_since_grab(job).await;
        let of_title = since.iter().filter(|h| h.title_id == job.title_id);
        let imported: HashSet<i64> = of_title.flat_map(|h| h.item_ids.iter().copied()).collect();
        if kind != ReleaseKind::Music {
            return job.item_ids.iter().all(|item| imported.contains(item));
        }
        let Some(title_id) = job.title_id else { return false };
        let Ok(detail) = self.core.library().get_title(title_id).await else { return false };
        let below = |above: i64| detail.items.iter().filter(move |i| i.parent_id == Some(above));
        let whole = |release: i64| {
            below(release).next().is_some() && below(release).all(|track| imported.contains(&track.id))
        };
        job.item_ids.iter().all(|&album| below(album).any(|release| whole(release.id)))
    }

    /// Tells of the albums that came in by hand or from a folder, each on its own, with all its
    /// new files (upstream Lidarr's `AlbumImportedEvent`). There is no download whose end would
    /// tell it.
    pub(crate) async fn announce_albums(&self, results: &[ImportResult], grab: Option<&GrabInfo>) {
        let mut titles: HashMap<i64, Option<TitleDetail>> = HashMap::new();
        let mut albums: BTreeMap<(i64, Option<i64>), Vec<ImportResult>> = BTreeMap::new();
        for result in results.iter().filter(|r| r.imported && r.destination.as_ref() != Some(&r.path)) {
            let Some(id) = result.file_id else { continue };
            let Ok(file) = self.core.files().get(id).await else { continue };
            if let std::collections::hash_map::Entry::Vacant(place) = titles.entry(file.title_id) {
                place.insert(self.core.library().get_title(file.title_id).await.ok());
            }
            let Some(Some(detail)) = titles.get(&file.title_id) else { continue };
            if !self.handler(&detail.title.media_type).is_ok_and(|h| h.kind() == ReleaseKind::Music) {
                continue;
            }
            let above = |id: i64| detail.items.iter().find(|i| i.id == id).and_then(|i| i.parent_id);
            let album = file.item_ids.first().and_then(|track| above(*track)).and_then(above);
            albums.entry((file.title_id, album)).or_default().push(result.clone());
        }
        for ((title_id, _), results) in albums {
            // The folder the discs lie in, of an album that has one for each.
            let folder = results.first().and_then(|r| {
                let folder = Path::new(&r.path).parent()?;
                let is_disc = crate::group::group_folder(Path::new(&r.path)) != folder;
                if is_disc { folder.parent() } else { Some(folder) }
            });
            let from = folder.map(|folder| folder.display().to_string()).unwrap_or_default();
            self.announce_complete(&from, title_id, &results, grab).await;
        }
    }

    /// Tells that every file of a download was imported (upstream's `DownloadCompletedEvent`
    /// and `OnImportComplete`): one announcement with all the files and what they hold.
    async fn announce_complete(
        &self,
        source_path: &str,
        title_id: i64,
        results: &[ImportResult],
        grab: Option<&GrabInfo>,
    ) {
        let Ok(detail) = self.core.library().get_title(title_id).await else { return };
        let mut records = Vec::new();
        for id in results.iter().filter(|r| r.imported).filter_map(|r| r.file_id) {
            if let Ok(record) = self.core.files().get(id).await {
                records.push(record);
            }
        }
        let Some(first) = records.first() else { return };
        let version = detail.title.versions.iter().find(|v| v.id == first.version_id).cloned();
        let formats = self.releases.custom_formats(&detail.title.media_type).await.unwrap_or_default();
        let mut item_ids: Vec<i64> = Vec::new();
        for record in &records {
            for id in &record.item_ids {
                if !item_ids.contains(id) {
                    item_ids.push(*id);
                }
            }
        }
        let destination_path = results
            .iter()
            .filter_map(|r| r.destination.as_deref())
            .filter_map(|d| Path::new(d).parent())
            .map(|p| p.display().to_string())
            .next()
            .or_else(|| version.as_ref().map(|v| v.path.clone()))
            .unwrap_or_default();
        let files: Vec<FileInfo> = records
            .iter()
            .map(|record| {
                let source = results.iter().find(|r| r.file_id == Some(record.id)).map(|r| r.path.clone());
                file_info(record, &format_names(&formats, &record.custom_formats), source)
            })
            .collect();
        let title = title_info(&self.core, &detail.title, version.as_ref()).await;
        let kind = self.releases.kind_of(&detail.title.media_type).ok();
        let release = match grab {
            Some(grab) => {
                let quality = Some(first.quality_name.clone());
                Some(release_info(&self.core, kind, grab, quality, &[], 0).await)
            }
            None => None,
        };
        self.core.events().announce(Body::ImportComplete {
            title,
            items: item_infos(&detail.items, &item_ids),
            files,
            release,
            source_path: source_path.to_string(),
            destination_path,
        });
    }

    /// Tells that files of a download could not be imported (upstream Lidarr's
    /// `AlbumImportIncompleteEvent` and `OnImportFailure`).
    async fn announce_incomplete(
        &self,
        job: &ImportJob,
        title_id: i64,
        messages: Vec<String>,
        grab: Option<&GrabInfo>,
    ) {
        let detail = self.core.library().get_title(title_id).await.ok();
        let title = match &detail {
            Some(detail) => {
                let versions = &detail.title.versions;
                let version = versions.iter().find(|v| Some(v.id) == job.version_id).or(versions.first());
                Some(title_info(&self.core, &detail.title, version).await)
            }
            None => None,
        };
        let items = match (&detail, grab) {
            (Some(detail), Some(grab)) => item_infos(&detail.items, &grab.item_ids),
            _ => Vec::new(),
        };
        let kind = detail.as_ref().and_then(|d| self.releases.kind_of(&d.title.media_type).ok());
        let release = match grab {
            Some(grab) => Some(release_info(&self.core, kind, grab, grab.quality.clone(), &[], 0).await),
            None => None,
        };
        self.core.events().announce(Body::ImportFailure {
            title,
            items,
            release,
            messages,
            source_path: job.output_path.clone(),
        });
    }

    /// What an import script is told, by the names Sonarr, Radarr and Lidarr use (upstream's
    /// `ScriptImportDecider`), without the program's prefix.
    async fn script_variables(&self, placing: &Placing<'_>) -> Vec<(String, String)> {
        let Placing { handler, detail, title: info, version, local, items, replaced, destination, .. } =
            *placing;
        let title = &detail.title;
        let label = self
            .core
            .library()
            .registry()
            .get(&title.media_type)
            .map(|d| d.title_label.replace(' ', "_"))
            .unwrap_or_else(|| "Title".into());
        let kind = handler.kind();
        let file = match kind {
            ReleaseKind::Movie => "MovieFile",
            ReleaseKind::Episode => "EpisodeFile",
            ReleaseKind::Music => "TrackFile",
        };
        let mut out: Vec<(String, String)> = Vec::new();
        let mut of_title = |name: &str, value: String| out.push((format!("{label}_{name}"), value));
        of_title("Id", title.id.to_string());
        of_title("Title", title.name.clone());
        of_title("Year", title.year.map(|y| y.to_string()).unwrap_or_default());
        of_title("Path", version.path.clone());
        let original = info.original_language.as_deref().and_then(Language::by_name);
        of_title("OriginalLanguage", original.map(three_letter_code).unwrap_or_default().to_string());
        of_title("Genres", info.genres.join("|"));
        of_title("Tags", info.tags.join("|"));
        for (source_name, value) in &title.links {
            let key = match source_name.as_str() {
                "tmdb" => "TmdbId",
                "imdb" => "ImdbId",
                "tvdb" => "TvdbId",
                "tvmaze" => "TvMazeId",
                "musicbrainz" => "MBId",
                _ => continue,
            };
            of_title(key, value.clone());
        }
        let text = |data: &serde_json::Value, key: &str| {
            data.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_string()
        };
        match kind {
            ReleaseKind::Movie => {
                of_title("Overview", title.overview.clone().unwrap_or_default());
                of_title("In_Cinemas_Date", text(&title.data, "inCinemas"));
                of_title("Physical_Release_Date", text(&title.data, "physicalRelease"));
            }
            ReleaseKind::Episode => {
                of_title("Type", text(&title.data, "seriesType"));
                of_title("TitleSlug", text(&title.data, "titleSlug"));
            }
            ReleaseKind::Music => of_title("Name", title.name.clone()),
        }

        let mut of_file = |name: &str, value: String| out.push((format!("{file}_{name}"), value));
        let held: Vec<&Item> = detail.items.iter().filter(|i| items.contains(&i.id)).collect();
        let joined = |between: &str, of: &dyn Fn(&Item) -> String| {
            held.iter().map(|i| of(i)).collect::<Vec<_>>().join(between)
        };
        let number = |i: &Item| i.number.map(|n| n.to_string()).unwrap_or_default();
        let parent = |i: &Item| i.parent_id.and_then(|id| detail.items.iter().find(|p| p.id == id));
        // Of many series only the day is known, which then counts from midnight, as upstream has it.
        let air_moment = |i: &Item| {
            let (moment, date) = (text(&i.data, "airDateUtc"), text(&i.data, "airDate"));
            match date.get(..10) {
                Some(day) if moment.is_empty() => format!("{day}T00:00:00Z"),
                _ => moment,
            }
        };
        match kind {
            ReleaseKind::Movie => {
                // It has no record yet.
                of_file("Id", "0".into());
                of_file("RelativePath", relative_to(&version.path, destination).unwrap_or_default());
                of_file("Path", destination.display().to_string());
            }
            ReleaseKind::Episode => {
                of_file("EpisodeCount", held.len().to_string());
                of_file("EpisodeIds", joined(",", &|i| i.id.to_string()));
                let season = held.first().and_then(|i| parent(i)).map(number).unwrap_or_default();
                of_file("SeasonNumber", season);
                of_file("EpisodeNumbers", joined(",", &number));
                of_file("EpisodeAirDates", joined(",", &|i| text(&i.data, "airDate")));
                of_file("EpisodeAirDatesUtc", joined(",", &air_moment));
                of_file("EpisodeTitles", joined("|", &|i| i.name.clone()));
                of_file("EpisodeOverviews", joined("|", &|i| text(&i.data, "overview")));
            }
            ReleaseKind::Music => {
                of_file("TrackCount", held.len().to_string());
                of_file("TrackIds", joined(",", &|i| i.id.to_string()));
                of_file("TrackNumbers", joined(",", &|i| text(&i.data, "trackNumber")));
                of_file("TrackTitles", joined("|", &|i| i.name.clone()));
            }
        }
        of_file("Quality", local.quality.quality.name.to_string());
        of_file("QualityVersion", local.quality.revision.version.to_string());
        of_file("ReleaseGroup", local.release_group.clone().unwrap_or_default());
        of_file("SceneName", local.scene_name.clone().unwrap_or_default());
        of_file("CustomFormat", local.custom_format_names.join("|"));
        of_file("CustomFormatScore", local.custom_format_score.to_string());
        if let Some(info) = &local.media_info {
            let shown = |value: Option<i64>| value.map(|v| v.to_string()).unwrap_or_default();
            let channels = info.audio_channels.map(|c| format!("{c:.1}")).unwrap_or_default();
            of_file("MediaInfo_AudioChannels", channels);
            if kind == ReleaseKind::Music {
                of_file("MediaInfo_AudioCodec", info.audio_format.clone().unwrap_or_default());
                of_file("MediaInfo_AudioBitRate", shown(info.audio_bitrate));
                of_file("MediaInfo_AudioSampleRate", shown(info.audio_sample_rate.map(i64::from)));
                of_file("MediaInfo_BitsPerSample", shown(info.audio_bits_per_sample.map(i64::from)));
            } else {
                let mut distinct: Vec<&str> = Vec::new();
                for language in &info.audio_languages {
                    if !distinct.contains(&language.as_str()) {
                        distinct.push(language);
                    }
                }
                of_file("MediaInfo_AudioCodec", info.audio_codec.clone().unwrap_or_default());
                of_file("MediaInfo_AudioLanguages", distinct.join(" / "));
                of_file("MediaInfo_Languages", info.audio_languages.join(" / "));
                of_file("MediaInfo_Height", shown(info.height.map(i64::from)));
                of_file("MediaInfo_Width", shown(info.width.map(i64::from)));
                of_file("MediaInfo_Subtitles", info.subtitles.join(" / "));
                of_file("MediaInfo_VideoCodec", info.video_codec.clone().unwrap_or_default());
                let range = info.video_dynamic_range_type.clone().unwrap_or_default();
                of_file("MediaInfo_VideoDynamicRangeType", range);
            }
        }

        // The album of the tracks: a track is of a release, which is of an album.
        if kind == ReleaseKind::Music
            && let Some(album) = held.first().and_then(|i| parent(i)).and_then(parent)
        {
            out.push(("Album_Id".into(), album.id.to_string()));
            out.push(("Album_Title".into(), album.name.clone()));
            out.push(("Album_MBId".into(), album.foreign_id.clone().unwrap_or_default()));
            out.push(("Album_ReleaseDate".into(), text(&album.data, "releaseDate")));
        }
        let grab = local.grab.as_ref();
        let client = grab.and_then(|g| g.client.clone()).unwrap_or_default();
        let client_type = client_type(&self.core, Some(&client)).await;
        out.push(("Download_Client".into(), client));
        out.push(("Download_Client_Type".into(), client_type.unwrap_or_default()));
        out.push(("Download_Id".into(), grab.and_then(|g| g.download_id.clone()).unwrap_or_default()));
        if !replaced.is_empty() {
            let each =
                |of: &dyn Fn(&MediaFile) -> String| replaced.iter().map(of).collect::<Vec<_>>().join("|");
            out.push(("DeletedRelativePaths".into(), each(&|f| f.relative_path.clone())));
            out.push(("DeletedPaths".into(), each(&|f| f.path.clone())));
            out.push(("DeletedDateAdded".into(), each(&|f| f.added_at.to_rfc3339())));
        }
        out
    }

    /// Upstream's `ImportScriptService`: the script does the transfer, or says to go on
    /// with the usual one (`[MoveStatus] DeferMove`). It runs in the turn of the title, so it
    /// cannot have Mediarr scan, rename, move or delete files of the same title and wait for
    /// that: such a request is turned down while it runs, and a command cannot begin.
    async fn script_import(&self, placing: &Placing<'_>) -> Result<Option<script::Done>> {
        let Placing { handler, detail, version, replaced, source, destination, request, .. } = *placing;
        let settings = self.settings();
        if let Some(parent) = destination.parent() {
            let root = self.root_of(version).await?;
            transfer::ensure_folder(self.core.fs(), &settings, &root, parent)
                .await
                .map_err(Error::invalid)?;
        }
        let prefix = handler.script_prefix();
        // Upstream collects the variables in a .NET `StringDictionary`, which keeps every name in
        // lower case, and scripts read them that way: `radarr_sourcepath`.
        let name = |rest: &str| format!("{prefix}_{rest}").to_lowercase();
        let title = &detail.title;
        let mode = match (request.mode, request.source_must_stay) {
            (ImportMode::Copy, _) | (ImportMode::Auto, true) => {
                if settings.copy_using_hardlinks {
                    "HardLinkOrCopy"
                } else {
                    "Copy"
                }
            }
            _ => "Move",
        };
        let mut program = Program::new()
            .arg(source.display().to_string())
            .arg(destination.display().to_string())
            .env(name("SourcePath"), source.display().to_string())
            .env(name("DestinationPath"), destination.display().to_string())
            .env(name("InstanceName"), "Mediarr")
            .env(name("ApplicationUrl"), self.core.settings().get::<HostSettings>().application_url)
            .env(name("TransferMode"), mode);
        for (variable, value) in self.script_variables(placing).await {
            program = program.env(name(&variable), value);
        }
        let script = PathBuf::from(settings.script_import_path.trim());
        let output = {
            let _runs = self.turns.script_runs(title.id);
            self.core.fs().run_program(&script, program).await?
        };
        let says = script::read(&output.stdout_text());
        if !output.success() {
            return Err(Error::invalid(format!(
                "the import script failed ({}): {}",
                output.status.map(|s| s.to_string()).unwrap_or_else(|| "killed".into()),
                output.stderr_text().trim()
            )));
        }
        if says.status == Status::DeferMove {
            return Ok(None);
        }
        let kind = handler.kind();
        let file = self.made_by_script(kind, version, replaced, destination, &says.media_files).await?;
        transfer::apply_permissions(self.core.fs(), &settings, &file, false).await;
        let unsaid = says.status == Status::Unsaid;
        Ok(Some(script::Done {
            how: if unsaid { transfer::Transferred::Copied } else { transfer::Transferred::Moved },
            file,
            rename: says.status == Status::RenameRequested,
            extra_files: says.extra_files,
            leave_extras: says.leave_extras,
        }))
    }

    /// Every media file below a folder, or the file itself.
    pub async fn media_files_in(&self, kind: ReleaseKind, root: &Path) -> Result<Vec<PathBuf>> {
        let meta = self.core.fs().metadata(root).await?;
        if meta.is_file() {
            return Ok(if is_media(kind, root) { vec![root.to_path_buf()] } else { Vec::new() });
        }
        let enter: fn(&str) -> bool = match kind {
            ReleaseKind::Music => |name| !name.starts_with('.') && can_hold_media(ReleaseKind::Music, name),
            _ => |name| !name.starts_with('.') && !is_skipped_folder(name),
        };
        let mut out = self.core.fs().files_below(root, enter).await?.files;
        out.retain(|path| {
            let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
            is_media(kind, path) && !name.starts_with("._") && !is_skipped_file(kind, &name)
        });
        self.one_path_per_file(&mut out).await;
        Ok(out)
    }

    /// Whether files of a download lie elsewhere: the download is a link to a folder, or has
    /// links to folders that lead out of it. What lies there is not the download's to give away.
    async fn reaches_elsewhere(&self, root: &Path, files: &[PathBuf]) -> bool {
        let fs = self.core.fs();
        let is_link = |path: PathBuf| async move {
            fs.symlink_metadata(&path).await.is_ok_and(|meta| meta.is_symlink())
        };
        if files.iter().any(|file| file == root) {
            return false;
        }
        if is_link(root.to_path_buf()).await {
            return true;
        }
        let top = fs.real_path(root).await;
        for file in files {
            // A file that is a link is made anew as a link.
            if !is_link(file.clone()).await && !fs.real_path(file).await.starts_with(&top) {
                return true;
            }
        }
        false
    }

    /// Leaves one path of every file: a file and a link to it, or two links to one file, are
    /// one file. The link is kept, which was made to give the file a name.
    async fn one_path_per_file(&self, files: &mut Vec<PathBuf>) {
        let fs = self.core.fs();
        let mut links = HashSet::new();
        for path in files.iter() {
            if fs.symlink_metadata(path).await.is_ok_and(|meta| meta.is_symlink()) {
                links.insert(path.clone());
            }
        }
        if links.is_empty() {
            return;
        }
        let mut leading: HashSet<PathBuf> = HashSet::new();
        let mut twice = HashSet::new();
        for path in files.iter().filter(|p| links.contains(*p)) {
            if !leading.insert(fs.real_path(path).await) {
                twice.insert(path.clone());
            }
        }
        for path in files.iter().filter(|p| !links.contains(*p)) {
            if leading.contains(&fs.real_path(path).await) {
                twice.insert(path.clone());
            }
        }
        files.retain(|path| !twice.contains(path));
    }
}

/// Drops the records of a download's other versions, when it was grabbed for several.
fn keep_of_version(history: &mut Vec<HistoryRecord>, job: &ImportJob) {
    if specs::grabbed_for_several_versions(history, &job.download_id) {
        history.retain(|record| record.version_id == job.version_id);
    }
}

/// Leaves of the history of a download what was imported since it was grabbed.
fn keep_imported_since_grab(history: &mut Vec<HistoryRecord>) {
    let grabbed = history.iter().filter(|h| h.event_type == HistoryEventType::Grabbed).map(|h| h.date).max();
    history.retain(|h| {
        h.event_type == HistoryEventType::DownloadFolderImported && grabbed.is_none_or(|date| h.date >= date)
    });
}

/// Whether a video calls itself a sample. A song can have the word in its name.
fn is_called_sample(kind: ReleaseKind, path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
    kind != ReleaseKind::Music && name.is_some_and(|name| name.contains("sample"))
}

fn is_pack(kind: ReleaseKind, name: &str) -> bool {
    kind == ReleaseKind::Episode
        && mediarr_releases::parser::parse(kind, name).episode.is_some_and(|e| e.full_season)
}

/// The folder of the download or release a file came in: the nearest one above it with the name
/// given for it, else its own.
pub(crate) fn download_folder<'a>(path: &'a Path, folder_name: Option<&str>) -> &'a Path {
    let named =
        |folder: &&Path| folder.file_name().is_some_and(|n| Some(&*n.to_string_lossy()) == folder_name);
    path.ancestors().skip(1).find(named).or_else(|| path.parent()).unwrap_or(path)
}

/// Folders below a title's folder whose files are not the title's media.
pub fn is_skipped_folder(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "extras"
            | "extra"
            | "featurettes"
            | "behind the scenes"
            | "deleted scenes"
            | "interviews"
            | "scenes"
            | "shorts"
            | "trailers"
            | "other"
            | "sample"
            | "samples"
            | "@eadir"
            | "$recycle.bin"
            | "lost+found"
            | ".@__thumb"
            | "extrafanart"
            | "plex versions"
    ) || lower.starts_with("._")
}

/// Whether a folder with this name is looked into for files to import. An album can be called
/// Other, Scenes or Samples, so for music only the folders no album has are passed over
/// (upstream Lidarr's `DiskScanService`).
pub(crate) fn can_hold_media(kind: ReleaseKind, name: &str) -> bool {
    if kind != ReleaseKind::Music {
        return !is_skipped_folder(name);
    }
    !["extras", "extrafanart", "@eadir", "plex versions", "$recycle.bin", "lost+found"]
        .iter()
        .any(|passed| name.eq_ignore_ascii_case(passed))
}

/// What the names of extras end with that lie beside a film or an episode, as Plex and Jellyfin
/// tell them from it.
const EXTRA_ENDINGS: [&str; 8] =
    ["-trailer", "-other", "-behindthescenes", "-deleted", "-featurette", "-interview", "-scene", "-short"];

/// Files that by their name are an extra of a film or an episode and not the film or episode
/// itself, such as `Heat (1995)-trailer.mkv`. The names of tracks have no such meaning.
pub fn is_skipped_file(kind: ReleaseKind, name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_ascii_lowercase();
    kind != ReleaseKind::Music && EXTRA_ENDINGS.iter().any(|ending| stem.ends_with(ending))
}

/// The names of formats by id.
pub fn format_names(formats: &[CustomFormat], ids: &[i64]) -> Vec<String> {
    formats.iter().filter(|f| ids.contains(&f.id)).map(|f| f.name.clone()).collect()
}

/// What the queue is told of a file of a download.
fn told_of(result: ImportResult) -> ImportedFile {
    ImportedFile {
        imported: result.imported,
        destination: result.destination,
        errors: result.errors.into_iter().chain(result.rejections.into_iter().map(|x| x.message)).collect(),
        path: result.path,
    }
}

/// What is told of a download of which not everything came that it was grabbed for.
fn expected_but_missing(what: &str) -> String {
    format!("One or more {what} expected in this release were not imported or are missing from it")
}

/// What kept each file of a download from being imported.
fn reasons(results: &[ImportResult]) -> Vec<String> {
    let left = results.iter().filter(|r| !r.imported);
    left.map(|r| {
        let why: Vec<&str> =
            r.errors.iter().chain(r.rejections.iter().map(|x| &x.message)).map(String::as_str).collect();
        let name =
            Path::new(&r.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        format!("{name}: {}", why.join(", "))
    })
    .collect()
}

/// The import of finished downloads for the media types that registered.
struct DownloadImporter {
    pipeline: Arc<Pipeline>,
    /// What was announced last of each download that waits, by its grab. Those are tried again
    /// at every check of the downloads, and that is told once (upstream's
    /// `HasNotifiedManualInteractionRequired`).
    told: Mutex<HashMap<i64, Vec<String>>>,
    unknown: Mutex<Unknown>,
}

impl DownloadImporter {
    /// Notes what keeps a download waiting; whether that is news.
    fn is_news(&self, grab_id: i64, reasons: &[String]) -> bool {
        let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
        if reasons.is_empty() {
            told.remove(&grab_id);
            return false;
        }
        told.insert(grab_id, reasons.to_vec()).is_none_or(|before| before != reasons)
    }
}

#[async_trait::async_trait]
impl Importer for DownloadImporter {
    async fn import(&self, job: &ImportJob) -> ImportOutcome {
        let pipeline = &self.pipeline;
        let fail = |message: String| ImportOutcome {
            files: vec![ImportedFile {
                path: job.output_path.clone(),
                destination: None,
                imported: false,
                errors: vec![message],
            }],
            already_imported: false,
        };
        let (Some(media_type), Some(title_id)) = (job.media_type.as_deref(), job.title_id) else {
            return fail("The release was not grabbed for a title of the library".into());
        };
        let handler = match pipeline.handler(media_type) {
            Ok(handler) => handler,
            Err(error) => return fail(error.to_string()),
        };
        let kind = handler.kind();
        let root = PathBuf::from(&job.output_path);
        let files = match pipeline.media_files_in(kind, &root).await {
            Ok(files) => files,
            Err(error) => return fail(format!("The download could not be read: {error}")),
        };
        // A person can have imported it by hand, which leaves nothing here to import.
        if pipeline.was_taken_in(kind, job, &files).await {
            self.is_news(job.grab_id, &[]);
            return ImportOutcome { files: Vec::new(), already_imported: true };
        }
        if files.is_empty() {
            // The files of a pack that came in were moved into the library. What keeps the download
            // waiting is that some never came.
            let partly = kind == ReleaseKind::Episode && !pipeline.imported_since_grab(job).await.is_empty();
            return if partly { fail(expected_but_missing("episodes")) } else { ImportOutcome::default() };
        }
        let grab = pipeline.grab_by_id(job.grab_id).await.or_else(|| {
            Some(GrabInfo {
                grab_id: Some(job.grab_id),
                title: job.release.title.clone(),
                download_id: Some(job.download_id.clone()),
                client: Some(job.client_name.clone()),
                indexer: job.release.indexer.clone(),
                protocol: Some(job.protocol.as_str().to_string()),
                quality: job.release.quality.clone(),
                languages: job.release.languages.clone(),
                indexer_flags: job.release.indexer_flags.clone(),
                size: job.release.size,
                title_id: job.title_id,
                version_id: job.version_id,
                item_ids: job.item_ids.clone(),
            })
        });
        let announced_grab = grab.clone();
        let single_folder =
            root.is_dir().then(|| root.file_name().map(|n| n.to_string_lossy().into_owned())).flatten();
        let items: Vec<ImportItem> = files
            .iter()
            .map(|path| ImportItem {
                path: path.display().to_string(),
                folder_name: single_folder.clone(),
                title_id,
                version_id: job.version_id,
                item_ids: (!job.item_ids.is_empty() && kind == ReleaseKind::Movie)
                    .then(|| job.item_ids.clone()),
                quality: None,
                languages: None,
                release_group: None,
                edition: None,
                download_id: Some(job.download_id.clone()),
            })
            .collect();
        let request = ImportRequest {
            items,
            mode: ImportMode::Auto,
            // A torrent client allows the move once it is done seeding.
            source_must_stay: !job.can_move_files || pipeline.reaches_elsewhere(&root, &files).await,
            manual: false,
            grab,
        };
        let mut results = pipeline.import(request).await;
        // The title's files are being worked on. The download is looked at again at the next
        // check, so there is nothing to tell anybody about.
        if results.iter().all(|r| r.rejections.iter().any(|x| x.reason == BUSY)) {
            return ImportOutcome {
                files: results.into_iter().map(told_of).collect(),
                already_imported: false,
            };
        }
        let imported_any = results.iter().any(|r| r.imported);
        if kind != ReleaseKind::Movie && pipeline.all_grabbed_are_in(kind, job).await {
            self.is_news(job.grab_id, &[]);
            if imported_any {
                let from = &job.output_path;
                pipeline.announce_complete(from, title_id, &results, announced_grab.as_ref()).await;
            }
            return ImportOutcome {
                files: results.into_iter().filter(|r| r.imported).map(told_of).collect(),
                already_imported: true,
            };
        }
        let is_in = |r: &ImportResult| r.rejections.iter().any(|x| x.reason == "alreadyImported");
        // What was grabbed has to have come, or the download is kept: a file that was turned
        // down would be deleted with it (upstream's `VerifyImport`). Grabs of music name albums,
        // and there it is also enough that every file of the download came in.
        let missing = match kind {
            _ if job.item_ids.is_empty() => None,
            ReleaseKind::Movie => None,
            ReleaseKind::Episode => Some("episodes"),
            ReleaseKind::Music => (!results.iter().all(|r| r.imported || is_in(r))).then_some("tracks"),
        };
        let missing = missing.map(expected_but_missing);
        // Samples and other files the decisions turned down permanently do not hold the
        // download back once what was grabbed is there.
        let complete = imported_any
            && missing.is_none()
            && results.iter().all(|r| {
                r.imported || (r.errors.is_empty() && r.rejections.iter().all(|x| x.kind != "temporary"))
            });
        if complete {
            let from = &job.output_path;
            pipeline.announce_complete(from, title_id, &results, announced_grab.as_ref()).await;
        }
        let already = !imported_any && missing.is_none() && results.iter().all(is_in);
        if !already {
            // An earlier check imported them. What is told is what keeps the download waiting.
            results.retain(|r| !is_in(r));
        }
        let mut reasons = if complete || already { Vec::new() } else { reasons(&results) };
        if let Some(message) = &missing {
            reasons.insert(0, message.clone());
        }
        let is_news = self.is_news(job.grab_id, &reasons);
        if is_news {
            pipeline.announce_incomplete(job, title_id, reasons, announced_grab.as_ref()).await;
        }
        let mut files: Vec<ImportedFile> =
            results.into_iter().filter(|r| r.imported || !complete).map(told_of).collect();
        // Also when every file that was found came in: the download must not count as done.
        if let Some(message) = missing {
            files.push(ImportedFile {
                path: job.output_path.clone(),
                destination: None,
                imported: false,
                errors: vec![message],
            });
        }
        // The download waits for a person, also when a part of it came in (upstream's
        // `ManualInteractionRequiredEvent`).
        if is_news {
            let messages: Vec<String> = files.iter().flat_map(|f| f.errors.iter().cloned()).collect();
            let title = match pipeline.core().library().get_title(title_id).await {
                Ok(detail) => {
                    let version = detail
                        .title
                        .versions
                        .iter()
                        .find(|v| Some(v.id) == job.version_id)
                        .or(detail.title.versions.first());
                    Some(crate::announce::title_info(pipeline.core(), &detail.title, version).await)
                }
                Err(_) => None,
            };
            if let Some(grab) = &announced_grab {
                let quality = job.release.quality.clone();
                let release = release_info(pipeline.core(), Some(kind), grab, quality, &[], 0).await;
                pipeline.core().events().announce(mediarr_core::announce::Body::ManualInteractionRequired {
                    title,
                    release,
                    messages,
                });
            }
        }
        ImportOutcome { files, already_imported: already }
    }

    /// Goes by the names only, the client's and then that of the file or folder: this is asked
    /// at every check of the clients.
    async fn identify(
        &self,
        media_type: &str,
        name: &str,
        output_path: &str,
    ) -> Option<std::result::Result<import::Identified, String>> {
        let search = self.pipeline.core().service::<ReleaseSearch>()?;
        let key = (media_type.to_string(), name.to_string(), output_path.to_string());
        {
            let mut unknown = self.unknown.lock().unwrap_or_else(|e| e.into_inner());
            unknown.retain(|_, (since, _)| since.elapsed() < ASK_AGAIN_AFTER);
            if let Some((_, why)) = unknown.get(&key) {
                return why.clone().map(Err);
            }
        }
        let own = Path::new(output_path).file_name().map(|n| n.to_string_lossy().into_owned());
        let mut found = None;
        for name in std::iter::once(name).chain(own.as_deref().filter(|own| *own != name)) {
            match search.read_name(media_type, name).await {
                Ok(Some(release)) => {
                    found = Some(release);
                    break;
                }
                Ok(None) => {}
                Err(error) => return Some(Err(format!("What this download is could not be read: {error}"))),
            }
        }
        let identified = match found {
            Some(release) => Some(self.placed(release).await),
            None => None,
        };
        if !matches!(identified, Some(Ok(_))) {
            let why = identified.as_ref().and_then(|found| found.as_ref().err().cloned());
            self.unknown.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (Instant::now(), why));
        }
        identified
    }
}

/// The downloads nobody grabbed that were not known for what they are when they were last looked
/// at, by media type, name and path: since when, and why.
type Unknown = HashMap<(String, String, String), (Instant, Option<String>)>;

/// How long what a download without a grab is stays unknown before its name is read again. It
/// can be of a title that was added meanwhile; to compare it with a large library takes time.
const ASK_AGAIN_AFTER: Duration = Duration::from_secs(10 * 60);

impl DownloadImporter {
    /// Where a release that was read by its name goes.
    async fn placed(&self, release: NamedRelease) -> std::result::Result<import::Identified, String> {
        let NamedRelease { title, quality, items } = release;
        let item_ids = items?;
        let version_id = match title.title.versions.as_slice() {
            [only] => only.id,
            _ => self.pipeline.version_for(&title, &[quality]).await.map_err(|unknown| unknown.message)?.id,
        };
        Ok(import::Identified { title_id: title.title.id, version_id, item_ids })
    }
}
