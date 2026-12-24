//! A file about to be imported, with everything known about it gathered from its name, the
//! name of its folder, the release it was grabbed as and what is in it (upstream's
//! `LocalMovie` and its aggregators).

use std::path::{Path, PathBuf};

use mediarr_core::files::MediaFile;
use mediarr_core::media_info::MediaInfo;
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::{Condition, CustomFormat, FileFormats, KnownFile};
use mediarr_releases::language::Language;
use mediarr_releases::parser::model::{EpisodeReleaseType, ParsedRelease};
use mediarr_releases::parser::{self};
use mediarr_releases::quality::{
    self, DetectionSource, Modifier, Quality, QualityModel, QualitySource, StoredQuality,
};
use serde::Serialize;
use utoipa::ToSchema;

/// Extensions of video files.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "mpg", "mpeg", "m2ts", "ts", "vob", "webm", "flv", "ogv",
    "divx", "xvid", "3gp", "iso", "img", "rmvb", "strm", "m2t", "mts", "asf", "dvr-ms", "wtv", "f4v", "mk3d",
    "bdmv",
];

/// Extensions of audio files.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "flac", "mp3", "m4a", "m4b", "aac", "ogg", "oga", "opus", "wav", "wv", "ape", "alac", "aiff", "aif",
    "dsf", "dff", "wma", "mka",
];

/// Extensions of subtitle files.
pub const SUBTITLE_EXTENSIONS: &[&str] =
    &["srt", "ass", "ssa", "sub", "idx", "sup", "vtt", "smi", "utf", "utf8", "utf-8", "txt"];

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Whether a file is one the media type keeps as its media.
pub fn is_media(kind: ReleaseKind, path: &Path) -> bool {
    let ext = extension(path);
    match kind {
        ReleaseKind::Music => AUDIO_EXTENSIONS.contains(&ext.as_str()),
        _ => VIDEO_EXTENSIONS.contains(&ext.as_str()),
    }
}

pub fn is_subtitle(path: &Path) -> bool {
    let ext = extension(path);
    ext != "txt" && SUBTITLE_EXTENSIONS.contains(&ext.as_str())
}

/// What the release a download was grabbed as says.
#[derive(Debug, Clone, Default)]
pub struct GrabInfo {
    pub grab_id: Option<i64>,
    pub title: String,
    pub download_id: Option<String>,
    pub client: Option<String>,
    pub indexer: Option<String>,
    pub protocol: Option<String>,
    pub quality: Option<String>,
    pub languages: Vec<String>,
    pub indexer_flags: Vec<String>,
    pub size: Option<i64>,
    pub title_id: Option<i64>,
    /// The version of the title it was grabbed for.
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
}

/// A file being imported.
#[derive(Debug, Clone)]
pub struct LocalFile {
    pub path: PathBuf,
    pub size: i64,
    /// The name of the folder it came in, when that is the release's folder.
    pub folder_name: Option<String>,
    pub file_info: ParsedRelease,
    pub folder_info: Option<ParsedRelease>,
    pub grab: Option<GrabInfo>,
    pub grab_info: Option<ParsedRelease>,
    pub media_info: Option<MediaInfo>,
    pub quality: QualityModel,
    pub languages: Vec<Language>,
    pub release_group: Option<String>,
    /// The hash some release names end with (`[ABCD1234]`): the file's, else the grabbed
    /// release's, else the folder's (upstream's `AggregateReleaseHash`).
    pub release_hash: Option<String>,
    pub edition: Option<String>,
    pub scene_name: Option<String>,
    pub custom_formats: Vec<i64>,
    pub custom_format_names: Vec<String>,
    pub custom_format_score: i32,
    /// Already in the title's folder: being added to the library, not moved into it.
    pub existing_file: bool,
    /// Whether other videos came with it. What the names of the folder and of the grabbed
    /// release say is then of all of them together, and not of this file alone.
    pub other_videos: bool,
    /// The name of a release that held more than this file, when the file's kind of release
    /// (a season pack, say) can only be read from it.
    kind_name: Option<String>,
    /// That name, once [`LocalFile::score`] found a format that asks for the kind.
    recorded_as: Option<String>,
    /// The name it gets in the library, below its version's folder; none while that is not
    /// known, and for a file that is there already.
    pub library_name: Option<String>,
}

/// A rejection of a file, with whether trying again later could change it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportRejection)]
pub struct Rejection {
    /// Upstream's `ImportRejectionReason`.
    pub reason: String,
    pub message: String,
    /// `permanent` or `temporary`.
    pub kind: String,
}

impl Rejection {
    pub fn permanent(reason: &str, message: impl Into<String>) -> Self {
        Self { reason: reason.into(), message: message.into(), kind: "permanent".into() }
    }

    pub fn temporary(reason: &str, message: impl Into<String>) -> Self {
        Self { reason: reason.into(), message: message.into(), kind: "temporary".into() }
    }

    /// Whether it also holds for a file that a person chose to import although the list said
    /// what speaks against it: the import cannot be done, now or at all. The others are
    /// judgements, and there the person decides (upstream's `ManualImportService`).
    pub fn holds_for_a_person(&self) -> bool {
        matches!(
            self.reason.as_str(),
            "minimumFreeSpace"
                | "unpacking"
                | "notInRootFolder"
                | "rootFolderNotFound"
                | "rootFolderUnknown"
                | "customFormats"
                | "unknownMediaType"
        )
    }
}

fn parsed_quality_known(parsed: &ParsedRelease) -> bool {
    parsed.quality.quality.id != 0 && parsed.quality.source_detection == DetectionSource::Name
}

/// Upstream's `AggregateQuality`: the most confident of the file name, the folder name and
/// the grabbed release, with the revision of whichever says more; what is in the file decides
/// the resolution when no name does.
fn aggregate_quality(kind: ReleaseKind, local: &LocalFile) -> QualityModel {
    let names: Vec<&ParsedRelease> = std::iter::once(&local.file_info)
        .chain(local.folder_info.iter())
        .chain(local.grab_info.iter())
        .collect();
    let mut chosen =
        names.iter().find(|p| parsed_quality_known(p)).map(|p| p.quality).unwrap_or(local.file_info.quality);
    if let Some(info) = &local.media_info {
        let height = info.height.unwrap_or(0);
        let width = info.width.unwrap_or(0);
        let resolution = match (width, height) {
            (w, h) if w >= 3200 || h >= 2100 => 2160,
            (w, h) if w >= 1800 || h >= 1000 => 1080,
            (w, h) if w >= 1200 || h >= 700 => 720,
            (w, h) if w >= 1000 || h >= 560 => 576,
            (w, h) if w > 0 || h > 0 => 480,
            _ => 0,
        };
        if resolution > 0 && kind != ReleaseKind::Music {
            let current = chosen.quality;
            if current.id == 0 || chosen.resolution_detection != DetectionSource::Name {
                let found = quality_at(kind, current.source, resolution, current.modifier);
                if found.id != 0 {
                    chosen.quality = found;
                    chosen.resolution_detection = DetectionSource::MediaInfo;
                }
            }
        }
    }
    // Source and resolution are taken each from the name that says it: a file can name only
    // the one, and its folder or release the other. What was measured counts before a name.
    let named_resolution = names
        .iter()
        .map(|p| p.quality)
        .find(|q| q.resolution_detection == DetectionSource::Name && q.quality.resolution > 0);
    if kind != ReleaseKind::Music
        && !matches!(chosen.resolution_detection, DetectionSource::Name | DetectionSource::MediaInfo)
        && let Some(named) = named_resolution
    {
        let found =
            quality_at(kind, chosen.quality.source, named.quality.resolution, chosen.quality.modifier);
        if found.id != 0 {
            chosen.quality = found;
            chosen.resolution_detection = DetectionSource::Name;
        }
    }
    for parsed in &names {
        if parsed.quality.quality.id == chosen.quality.id
            && parsed.quality.revision.compare(&chosen.revision) == std::cmp::Ordering::Greater
        {
            chosen.revision = parsed.quality.revision;
        }
    }
    chosen
}

/// The quality of a source at the resolution found in the file (upstream's `QualityFinder`, of
/// Radarr for films and of Sonarr for episodes).
fn quality_at(kind: ReleaseKind, source: QualitySource, resolution: i32, modifier: Modifier) -> Quality {
    let all = quality::catalog(kind);
    let film = kind == ReleaseKind::Movie;
    let fits = |q: &Quality| !film || q.modifier == modifier;
    if let Some(found) = all.iter().find(|q| q.source == source && q.resolution == resolution && fits(q)) {
        return *found;
    }
    if film {
        // A film's DVD, camera and telesync copies are one quality whatever their size.
        let any_size = all.iter().find(|q| q.source == source && q.resolution == 0 && fits(q) && q.id != 0);
        if let Some(found) = any_size {
            return *found;
        }
    } else if resolution < 720 {
        // Television and web files of 576 lines are not Blu-ray.
        match source {
            QualitySource::Television => return quality::episode::SDTV,
            QualitySource::Web => return quality::episode::WEBDL480P,
            QualitySource::WebRip => return quality::episode::WEBRIP480P,
            _ => {}
        }
    }
    let order = |source: QualitySource| source.upstream_id(kind);
    all.iter()
        .filter(|q| q.resolution == resolution && fits(q) && order(q.source) >= order(source))
        .min_by_key(|q| order(q.source))
        .copied()
        .unwrap_or_else(|| quality::unknown(kind))
}

/// Upstream's `AggregateLanguage`: the file name, else the folder, else the grabbed release,
/// else the audio of the file. What the title says of it comes later, when the title is known
/// ([`LocalFile::fill_in_languages`]).
fn aggregate_languages(local: &LocalFile) -> Vec<Language> {
    let known = |langs: &[Language]| langs.iter().any(|l| *l != Language::UNKNOWN);
    if known(&local.file_info.languages) {
        return local.file_info.languages.clone();
    }
    if let Some(folder) = local.folder_info.as_ref().filter(|f| known(&f.languages)) {
        return folder.languages.clone();
    }
    if let Some(grab) = &local.grab {
        let from_grab: Vec<Language> = grab.languages.iter().filter_map(|l| Language::by_name(l)).collect();
        if known(&from_grab) {
            return from_grab;
        }
    }
    if let Some(grab) = local.grab_info.as_ref().filter(|g| known(&g.languages)) {
        return grab.languages.clone();
    }
    if let Some(info) = &local.media_info {
        let from_audio: Vec<Language> =
            info.audio_languages.iter().filter_map(|code| language_of_code(code)).collect();
        if known(&from_audio) {
            return from_audio;
        }
    }
    vec![Language::UNKNOWN]
}

/// The language of an ISO 639-2 code, as media analysis reports audio streams.
pub fn language_of_code(code: &str) -> Option<Language> {
    let name = match code.to_ascii_lowercase().as_str() {
        "eng" | "en" => "English",
        "fre" | "fra" | "fr" => "French",
        "spa" | "es" => "Spanish",
        "ger" | "deu" | "de" => "German",
        "ita" | "it" => "Italian",
        "dan" | "da" => "Danish",
        "dut" | "nld" | "nl" => "Dutch",
        "jpn" | "ja" => "Japanese",
        "ice" | "isl" | "is" => "Icelandic",
        // TMDB writes `cn` for Cantonese.
        "chi" | "zho" | "zh" | "cn" => "Chinese",
        "rus" | "ru" => "Russian",
        "pol" | "pl" => "Polish",
        "vie" | "vi" => "Vietnamese",
        "swe" | "sv" => "Swedish",
        "nor" | "nob" | "nno" | "no" | "nb" | "nn" => "Norwegian",
        "fin" | "fi" => "Finnish",
        "tur" | "tr" => "Turkish",
        "por" | "pt" => "Portuguese",
        "gre" | "ell" | "el" => "Greek",
        "kor" | "ko" => "Korean",
        "hun" | "hu" => "Hungarian",
        "heb" | "he" => "Hebrew",
        "lit" | "lt" => "Lithuanian",
        "cze" | "ces" | "cs" => "Czech",
        "hin" | "hi" => "Hindi",
        "rum" | "ron" | "ro" | "mo" => "Romanian",
        "tha" | "th" => "Thai",
        "bul" | "bg" => "Bulgarian",
        "ara" | "ar" => "Arabic",
        "ukr" | "uk" => "Ukrainian",
        "per" | "fas" | "fa" => "Persian",
        "ben" | "bn" => "Bengali",
        "slo" | "slk" | "sk" => "Slovak",
        "lav" | "lv" => "Latvian",
        "ind" | "id" => "Indonesian",
        "cat" | "ca" => "Catalan",
        "hrv" | "hr" => "Croatian",
        "srp" | "sr" => "Serbian",
        "slv" | "sl" => "Slovenian",
        "est" | "et" => "Estonian",
        "tam" | "ta" => "Tamil",
        "tel" | "te" => "Telugu",
        "mal" | "ml" => "Malayalam",
        "kan" | "kn" => "Kannada",
        "alb" | "sqi" | "sq" => "Albanian",
        "afr" | "af" => "Afrikaans",
        "mac" | "mkd" | "mk" => "Macedonian",
        "geo" | "kat" | "ka" => "Georgian",
        "tgl" | "fil" | "tl" => "Tagalog",
        "urd" | "ur" => "Urdu",
        "mar" | "mr" => "Marathi",
        "mon" | "mn" => "Mongolian",
        "gle" | "ga" => "Irish",
        "bos" | "bs" => "Bosnian",
        "roh" | "rm" => "Romansh",
        _ => return None,
    };
    Language::by_name(name)
}

/// The three-letter code of a language, as scripts written for Sonarr and Radarr know it; nothing
/// for a language that is not known.
pub(crate) fn three_letter_code(language: Language) -> &'static str {
    match language {
        Language::ENGLISH => "eng",
        Language::FRENCH => "fra",
        Language::SPANISH | Language::SPANISH_LATINO => "spa",
        Language::GERMAN => "deu",
        Language::ITALIAN => "ita",
        Language::DANISH => "dan",
        Language::DUTCH | Language::FLEMISH => "nld",
        Language::JAPANESE => "jpn",
        Language::ICELANDIC => "isl",
        Language::CHINESE => "zho",
        Language::RUSSIAN => "rus",
        Language::POLISH => "pol",
        Language::VIETNAMESE => "vie",
        Language::SWEDISH => "swe",
        Language::NORWEGIAN => "nor",
        Language::FINNISH => "fin",
        Language::TURKISH => "tur",
        Language::PORTUGUESE | Language::PORTUGUESE_BR => "por",
        Language::GREEK => "ell",
        Language::KOREAN => "kor",
        Language::HUNGARIAN => "hun",
        Language::HEBREW => "heb",
        Language::LITHUANIAN => "lit",
        Language::CZECH => "ces",
        Language::HINDI => "hin",
        Language::ROMANIAN => "ron",
        Language::THAI => "tha",
        Language::BULGARIAN => "bul",
        Language::ARABIC => "ara",
        Language::UKRAINIAN => "ukr",
        Language::PERSIAN => "fas",
        Language::BENGALI => "ben",
        Language::SLOVAK => "slk",
        Language::LATVIAN => "lav",
        Language::CATALAN => "cat",
        Language::CROATIAN => "hrv",
        Language::SERBIAN => "srp",
        Language::BOSNIAN => "bos",
        Language::ESTONIAN => "est",
        Language::TAMIL => "tam",
        Language::INDONESIAN => "ind",
        Language::TELUGU => "tel",
        Language::MACEDONIAN => "mkd",
        Language::SLOVENIAN => "slv",
        Language::MALAYALAM => "mal",
        Language::KANNADA => "kan",
        Language::ALBANIAN => "sqi",
        Language::AFRIKAANS => "afr",
        Language::MARATHI => "mar",
        Language::TAGALOG => "tgl",
        Language::URDU => "urd",
        Language::ROMANSH => "roh",
        Language::MONGOLIAN => "mon",
        Language::GEORGIAN => "kat",
        Language::IRISH => "gle",
        _ => "",
    }
}

/// A release title without the extension of a file, which some indexers leave in it.
fn without_extension(title: &str) -> &str {
    let Some((stem, ext)) = title.rsplit_once('.') else { return title };
    let ext = ext.to_ascii_lowercase();
    let known = |list: &[&str]| list.contains(&ext.as_str());
    let of_a_file = known(VIDEO_EXTENSIONS) || known(AUDIO_EXTENSIONS) || known(&["nzb", "torrent", "par2"]);
    if of_a_file && !stem.is_empty() { stem } else { title }
}

fn first_some<T: Clone>(values: [Option<&T>; 3]) -> Option<T> {
    values.into_iter().flatten().next().cloned()
}

impl LocalFile {
    /// What is known of a file from its name, its folder and the grabbed release; the media
    /// info, title, formats and score are filled in by [`LocalFile::aggregate`].
    pub fn new(
        kind: ReleaseKind,
        path: PathBuf,
        size: i64,
        folder_name: Option<String>,
        grab: Option<GrabInfo>,
        existing_file: bool,
    ) -> Self {
        let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let file_info = parser::parse(kind, &file_name);
        let folder_info = folder_name.as_deref().map(|f| parser::parse(kind, f));
        let grab_info = grab.as_ref().filter(|g| !g.title.is_empty()).map(|g| parser::parse(kind, &g.title));
        Self {
            path,
            size,
            folder_name,
            quality: file_info.quality,
            languages: file_info.languages.clone(),
            release_group: None,
            release_hash: None,
            edition: None,
            scene_name: None,
            file_info,
            folder_info,
            grab,
            grab_info,
            media_info: None,
            custom_formats: Vec::new(),
            custom_format_names: Vec::new(),
            custom_format_score: 0,
            existing_file,
            other_videos: false,
            kind_name: None,
            recorded_as: None,
            library_name: None,
        }
    }

    pub fn file_name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Seconds a video runs.
    pub(crate) fn run_time(&self) -> Option<f64> {
        self.media_info.as_ref().and_then(|info| info.run_time).filter(|seconds| *seconds > 0.0)
    }

    /// Whether the file can be another copy of a film or an episode that runs for `seconds`: its
    /// own name says of which quality it is, and it runs about as long. Cuts of one film differ by
    /// less than a quarter.
    pub(crate) fn may_be_copy(&self, seconds: Option<f64>) -> bool {
        let Some((own, other)) = self.run_time().zip(seconds) else { return false };
        parsed_quality_known(&self.file_info) && own.min(other) * 4.0 >= own.max(other) * 3.0
    }

    /// The parsed name that says most about the release: the file's when it parses as a
    /// release, else the folder's, else the grabbed release's.
    pub fn best_info(&self) -> &ParsedRelease {
        let mapped = |p: &ParsedRelease| p.movie.is_some() || p.episode.is_some() || p.album.is_some();
        if mapped(&self.file_info) {
            return &self.file_info;
        }
        if let Some(folder) = self.folder_info.as_ref().filter(|f| mapped(f)) {
            return folder;
        }
        if let Some(grab) = self.grab_info.as_ref().filter(|g| mapped(g)) {
            return grab;
        }
        &self.file_info
    }

    /// Upstream's aggregation: quality, languages, release group, edition and scene name.
    pub fn aggregate(&mut self, kind: ReleaseKind) {
        self.quality = aggregate_quality(kind, self);
        self.languages = aggregate_languages(self);
        self.release_group = first_some([
            self.file_info.release_group.as_ref(),
            self.folder_info.as_ref().and_then(|f| f.release_group.as_ref()),
            self.grab_info.as_ref().and_then(|g| g.release_group.as_ref()),
        ]);
        self.release_hash = first_some([
            self.file_info.release_hash.as_ref(),
            self.grab_info.as_ref().and_then(|g| g.release_hash.as_ref()),
            self.folder_info.as_ref().and_then(|f| f.release_hash.as_ref()),
        ]);
        let edition = |p: &ParsedRelease| p.movie.as_ref().and_then(|m| m.edition.clone());
        self.edition = edition(&self.file_info)
            .or_else(|| self.folder_info.as_ref().and_then(edition))
            .or_else(|| self.grab_info.as_ref().and_then(edition));
        self.scene_name = self.release_name(kind);
        self.kind_name = self.release_kind_name(kind);
    }

    /// The release name the library keeps with the file.
    pub(crate) fn recorded_name(&self) -> Option<String> {
        self.recorded_as.clone().or_else(|| self.scene_name.clone())
    }

    fn grabbed_title(&self) -> Option<&str> {
        self.grab.as_ref().map(|g| g.title.as_str()).filter(|t| !t.is_empty())
    }

    /// The name of the release the file is recorded as, which `{Original Title}` writes
    /// (upstream's `SceneNameCalculator`). The names of the grabbed release and of the folder
    /// are those of the whole download: of one file among several, or of a pack, they say what
    /// no single file is.
    fn release_name(&self, kind: ReleaseKind) -> Option<String> {
        let pack = |p: &ParsedRelease| {
            p.episode.as_ref().is_some_and(|e| e.full_season)
                || p.album.as_ref().is_some_and(|a| a.discography)
        };
        // An album is one release, however many files it has.
        let of_this_file = |p: &ParsedRelease| match kind {
            ReleaseKind::Movie => !self.other_videos,
            ReleaseKind::Episode => !self.other_videos && !pack(p),
            ReleaseKind::Music => !pack(p),
        };
        if let Some(title) = self.grabbed_title()
            && self.grab_info.as_ref().is_some_and(of_this_file)
        {
            return Some(without_extension(title).to_string());
        }
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if parser::is_scene_title(kind, &stem) {
            return Some(stem);
        }
        self.folder_name.clone().filter(|folder| {
            self.folder_info.as_ref().is_some_and(of_this_file) && parser::is_scene_title(kind, folder)
        })
    }

    /// The grabbed release's name, else the folder's, when it says the file is of another kind
    /// of release than the name it is recorded as does (upstream takes the kind from the grabbed
    /// release, then the folder, then the file).
    fn release_kind_name(&self, kind: ReleaseKind) -> Option<String> {
        if kind != ReleaseKind::Episode {
            return None;
        }
        let kind_of = |p: &ParsedRelease| {
            p.episode.as_ref().map(|e| e.release_type()).filter(|t| *t != EpisodeReleaseType::Unknown)
        };
        let grabbed = self.grabbed_title().zip(self.grab_info.as_ref());
        let folder = self.folder_name.as_deref().zip(self.folder_info.as_ref());
        let folder = folder.filter(|(name, _)| parser::is_scene_title(kind, name));
        let (name, said) =
            [grabbed, folder].into_iter().flatten().find_map(|(name, info)| Some((name, kind_of(info)?)))?;
        let recorded = self.scene_name.clone().unwrap_or_else(|| self.file_name());
        (kind_of(&parser::parse(kind, &recorded)) != Some(said)).then(|| name.to_string())
    }

    /// Takes over what is recorded of the file, for one that is in the library already: more was
    /// known when it was imported than its name says now.
    pub fn take_over(&mut self, file: &MediaFile) {
        if let Ok(quality) = serde_json::from_value::<StoredQuality>(file.quality.clone()) {
            self.quality = quality.resolve(self.file_info.kind);
        }
        if !file.languages.is_empty() {
            self.languages = file.languages.iter().filter_map(|name| Language::by_name(name)).collect();
        }
        self.release_group = file.release_group.clone();
        self.edition = file.edition.clone();
        self.scene_name = file.scene_name.clone();
        self.kind_name = None;
        self.recorded_as = None;
        if self.media_info.is_none() {
            self.media_info = file.media_info.clone();
        }
    }

    /// Puts the title's original language where nothing said which language the file is in, and
    /// where a name only says `Original`: release names leave the language out when it is the
    /// original one. Releases are judged the same way, so a file must not count for less than
    /// the release it came from.
    pub fn fill_in_languages(&mut self, original: Option<Language>) {
        let Some(original) = original.filter(|l| *l != Language::UNKNOWN && *l != Language::ORIGINAL) else {
            return;
        };
        if self.languages.iter().all(|l| *l == Language::UNKNOWN) {
            self.languages = vec![original];
        } else if self.languages.contains(&Language::ORIGINAL) {
            self.languages.retain(|l| *l != Language::ORIGINAL);
            if !self.languages.contains(&original) {
                self.languages.push(original);
            }
        }
    }

    /// The custom formats the file matches and their score in the profile, by the name it gets
    /// in the library too when that is known. Once the file is recorded under that name,
    /// [`FileFormats::of`] gives the same formats for it.
    pub fn score(
        &mut self,
        kind: ReleaseKind,
        formats: &[CustomFormat],
        profile: Option<&mediarr_releases::profiles::QualityProfile>,
        original_language: Option<Language>,
        year: Option<i32>,
    ) {
        // The library keeps no release type with a file: it reads it from the release's name.
        // Where a format asks for it, that name is recorded, or the file would count for less
        // than the release it came from and be downloaded again and again. The file is still
        // named by its own.
        let asks_kind = |format: &CustomFormat| {
            format.specifications.iter().any(|s| matches!(s.condition, Condition::ReleaseType(_)))
        };
        self.recorded_as = self.kind_name.clone().filter(|_| formats.iter().any(asks_kind));
        let path = self.path.to_string_lossy();
        let known = KnownFile {
            scene_name: self.recorded_as.as_deref().or(self.scene_name.as_deref()),
            original_path: self.library_name.as_ref().map(|_| &*path),
            path: self.library_name.as_deref().unwrap_or(&path),
            quality: self.quality.quality,
            languages: &self.languages,
            release_group: self.release_group.as_deref(),
            edition: self.edition.as_deref(),
            size: self.size,
            indexer_flags: self.grab.as_ref().map_or(&[], |g| g.indexer_flags.as_slice()),
            release_type: None,
        };
        let ready = FileFormats::new(kind, formats.iter().cloned());
        let found = ready.matching(&known, original_language, year);
        self.custom_formats = found.iter().map(|f| f.id).collect();
        self.custom_format_names = found.iter().map(|f| f.name.clone()).collect();
        self.custom_format_score = profile.map(|p| p.format_score(&self.custom_formats)).unwrap_or(0);
    }
}
