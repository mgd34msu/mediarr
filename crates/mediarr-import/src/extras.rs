//! Files that come with media files: subtitles and whatever else the settings name
//! (upstream's `ExistingExtraFileService`, `SubtitleService` and `OtherExtraFileService`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mediarr_core::files::{ExtraKind, MediaFile, NewExtraFile, relative_to};
use mediarr_core::media::library::Version;
use mediarr_fs::{Entry, Fs, Identity};
use mediarr_metafiles::MetadataFiles;
use mediarr_releases::ReleaseKind;
use mediarr_releases::parser::model::ParsedEpisode;

use crate::local::{LocalFile, SUBTITLE_EXTENSIONS, is_media, is_subtitle, language_of_code};
use crate::moving;
use crate::pipeline::{ImportRequest, Pipeline, is_skipped_file};
use crate::transfer::{self, ImportMode};

/// Tags a subtitle name carries besides its language.
const SUBTITLE_TAGS: &[&str] = &["forced", "sdh", "cc", "hi", "default", "foreign"];

/// The language and tags of a subtitle from what follows the media file's name in its own:
/// `Movie.en.forced.srt` is English and forced.
pub fn subtitle_language(suffix: &str) -> (Option<String>, Vec<String>) {
    let mut language = None;
    let mut tags = Vec::new();
    for part in suffix.split(['.', '_', '-', ' ']).filter(|p| !p.is_empty()) {
        let lower = part.to_ascii_lowercase();
        if SUBTITLE_TAGS.contains(&lower.as_str()) {
            tags.push(lower);
            continue;
        }
        if language.is_none() {
            if let Some(found) = language_of_code(&lower) {
                language = Some(found.name().to_string());
            } else if let Some(found) = mediarr_releases::language::Language::by_name(part) {
                language = Some(found.name().to_string());
            }
        }
    }
    (language, tags)
}

/// What follows `stem` in a file name, before the extension: `.en.forced` of
/// `Movie.en.forced.srt` for `Movie`. `None` when the name does not start with the stem.
fn rest_after<'a>(stem: &str, name: &'a str) -> Option<&'a str> {
    let without_ext = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let head = without_ext.get(..stem.len())?;
    (head.to_lowercase() == stem.to_lowercase()).then(|| &without_ext[stem.len()..])
}

/// What follows `stem` in the name of a file that is named for it: nothing, a dot and more, or
/// only words for a language and its kind (`-en`, ` forced`). A name that only starts the same
/// (`Movie 2.en.srt`, `S01E12.srt` for `S01E1`) is another video's.
fn suffix_after(stem: &str, name: &str) -> Option<String> {
    rest_after(stem, name)
        .filter(|rest| {
            rest.is_empty()
                || rest.starts_with('.')
                || rest.starts_with(['-', '_', ' ']) && parts_of(rest).all(says_which_subtitle)
        })
        .map(str::to_string)
}

fn parts_of(name: &str) -> impl Iterator<Item = &str> {
    name.split(['.', '_', '-', ' ', '[', ']', '(', ')']).filter(|part| !part.is_empty())
}

/// Whether a part of a name is a word for a language or for the kind of a subtitle.
fn says_which_subtitle(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    SUBTITLE_TAGS.contains(&lower.as_str())
        || language_of_code(&lower).is_some()
        || mediarr_releases::language::Language::by_name(part).is_some()
}

/// Whether a file with the ending of plain text is a subtitle of the video with this stem, told by
/// the language after its name, as in `Film.pl.txt`: MPL2 and TMPlayer subtitles are kept so.
fn is_text_subtitle(stem: &str, name: &str, ext: &str) -> bool {
    matches!(ext, "txt" | "mpl")
        && suffix_after(stem, name).is_some_and(|suffix| {
            parts_of(&suffix).all(says_which_subtitle) && subtitle_language(&suffix).0.is_some()
        })
}

/// Whether a file can be one that Kodi and other players read about the video with this stem, by
/// its name: `Film.nfo`, `Film-thumb.jpg`, or `movie.nfo` for the only one of a folder.
fn may_describe(stem: &str, name: &str, ext: &str) -> bool {
    let is_picture = matches!(ext, "jpg" | "jpeg" | "png");
    let of_folder = ["movie.nfo", "movie.xml"].iter().any(|n| name.eq_ignore_ascii_case(n));
    match rest_after(stem, name) {
        _ if of_folder => true,
        Some("") => is_picture || matches!(ext, "nfo" | "xml" | "metathumb"),
        Some("-thumb") => is_picture,
        _ => false,
    }
}

/// The folders releases keep their subtitles in.
const SUBTITLE_FOLDERS: &[&str] = &["subs", "subtitles", "sub", "subtitle"];

/// A file that may come with a media file of a download.
struct Beside {
    entry: Entry,
    /// The folders between the media file's folder and it.
    folders: Vec<String>,
}

/// The files of a media file's folder and, for a video that came in a folder of its own, the
/// subtitles in the folder for them and in the folders in that one (`Subs/<episode>/`).
async fn files_beside(fs: &Fs, folder: &Path, look_into_subs: bool) -> Vec<Beside> {
    let mut out = Vec::new();
    let mut pending = vec![(folder.to_path_buf(), Vec::<String>::new())];
    while let Some((dir, folders)) = pending.pop() {
        let Ok(entries) = fs.read_dir_through_links(&dir).await else { continue };
        for entry in entries {
            let name = entry.file_name.to_string_lossy().into_owned();
            if entry.is_file {
                if folders.is_empty() || is_subtitle(&entry.path) {
                    out.push(Beside { entry, folders: folders.clone() });
                }
            } else if entry.is_dir
                && look_into_subs
                && folders.len() < 2
                && (!folders.is_empty() || SUBTITLE_FOLDERS.iter().any(|f| name.eq_ignore_ascii_case(f)))
            {
                let mut below = folders.clone();
                below.push(name);
                pending.push((entry.path, below));
            }
        }
    }
    // The order decides which of two subtitles of one language gets the plain name.
    out.sort_by(|a, b| a.entry.path.cmp(&b.entry.path));
    out
}

/// Whether a name says nothing but which subtitle it is, such as `2_English`.
fn names_a_subtitle_only(name: &str) -> bool {
    parts_of(name).all(|part| part.bytes().all(|b| b.is_ascii_digit()) || says_which_subtitle(part))
}

/// Whether a name is of the episode the media file is: `None` when the name or the file do not
/// say which episode they are.
fn is_same_episode(ours: &ParsedEpisode, name: &str) -> Option<bool> {
    let theirs = mediarr_releases::parser::parse(ReleaseKind::Episode, name).episode?;
    let shared = |a: &[i32], b: &[i32]| {
        (!a.is_empty() && !b.is_empty()).then(|| a.iter().any(|number| b.contains(number)))
    };
    if let Some(same) = shared(&ours.episode_numbers, &theirs.episode_numbers) {
        return Some(same && ours.season_number == theirs.season_number);
    }
    shared(&ours.absolute_episode_numbers, &theirs.absolute_episode_numbers)
        .or_else(|| Some(ours.air_date.as_ref()? == theirs.air_date.as_ref()?))
}

/// Whether a file whose name does not start with the media file's belongs to it all the same.
/// `alone` says that the folder holds no other video.
fn is_its_own(local: &LocalFile, name: &str, folders: &[String], alone: bool) -> bool {
    let stem = stem_of(&local.path);
    if local.file_info.kind == ReleaseKind::Episode {
        // A season's extras are told apart by the episode their name or their folder says.
        let own = name.rsplit_once('.').map_or(name, |(s, _)| s);
        let said: Vec<bool> = folders
            .iter()
            .map(String::as_str)
            .chain((!names_a_subtitle_only(own)).then_some(own))
            .filter_map(|part| is_same_episode(local.file_info.episode.as_ref()?, part))
            .collect();
        if !said.is_empty() {
            return said.iter().all(|same| *same);
        }
    }
    alone || folders.iter().any(|folder| folder.eq_ignore_ascii_case(&stem))
}

/// `.en.forced` for a subtitle whose name does not start with its video's: only what it says
/// about its language and kind is kept.
fn language_suffix(name: &str) -> String {
    let own = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let (language, tags) = subtitle_language(own);
    let mut parts: Vec<String> = Vec::new();
    if let Some(language) = &language {
        let code = mediarr_releases::language::Language::by_name(language)
            .map(|l| iso_code(l.name()))
            .unwrap_or_default();
        if !code.is_empty() {
            parts.push(code);
        }
    }
    parts.extend(tags);
    if parts.is_empty() { String::new() } else { format!(".{}", parts.join(".")) }
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Imports the extra files beside a freshly imported media file.
pub async fn import_extras(
    pipeline: &Pipeline,
    local: &LocalFile,
    record: &MediaFile,
    request: &ImportRequest,
) {
    let settings = pipeline.settings();
    let wanted = settings.extra_extensions();
    let fs = pipeline.core().fs();
    let Some(folder) = local.path.parent() else { return };
    let kind = local.file_info.kind;
    // A file that is a download by itself lies among other downloads, whose folders are not its.
    let look_into_subs = kind != ReleaseKind::Music && local.folder_name.is_some();
    let beside = files_beside(fs, folder, look_into_subs).await;
    // The videos the extras can belong to: those in the folder, and those that are imported
    // along with this one and may have left the folder already. Samples and trailers have none
    // of their own.
    let in_folder = beside.iter().filter(|b| b.folders.is_empty()).map(|b| b.entry.path.clone());
    let imported_along = request.items.iter().map(|item| PathBuf::from(&item.path));
    let videos: Vec<PathBuf> = in_folder
        .chain(imported_along.filter(|path| path.parent() == Some(folder)))
        .filter(|path| is_media(kind, path))
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            *path == local.path
                || !(name.to_ascii_lowercase().contains("sample") || is_skipped_file(kind, &name))
        })
        .collect();
    let media: Vec<String> = videos.iter().map(|path| stem_of(path)).collect();
    let alone = media.iter().all(|stem| *stem == stem_of(&local.path));
    let source_stem = stem_of(&local.path);
    let destination = PathBuf::from(&record.path);
    let new_stem = stem_of(&destination);
    let Some(destination_folder) = destination.parent() else { return };
    // The names given in this import.
    let mut taken: HashSet<PathBuf> = HashSet::new();
    for Beside { entry, folders } in &beside {
        let name = entry.file_name.to_string_lossy().into_owned();
        let ext =
            entry.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if is_media(kind, &entry.path) || ext.is_empty() {
            continue;
        }
        let subtitle = is_subtitle(&entry.path) || is_text_subtitle(&source_stem, &name, &ext);
        if !subtitle && !wanted.contains(&ext) {
            continue;
        }
        if name.to_ascii_lowercase().contains("sample") {
            continue;
        }
        // A release's nfo is kept as `.nfo-orig`, as upstream does, so it does not stand in
        // for the metadata writers' own.
        let target_ext = if ext == "nfo" { "nfo-orig".to_string() } else { ext.clone() };
        // Named for a video with a longer name, such as `Film.Part2.en.srt` beside `Film.mkv`.
        if media.iter().any(|m| m.len() > source_stem.len() && suffix_after(m, &name).is_some()) {
            continue;
        }
        let suffix = match suffix_after(&source_stem, &name) {
            Some(suffix) => suffix,
            None if is_its_own(local, &name, folders, alone) => {
                if subtitle {
                    language_suffix(&name)
                } else {
                    String::new()
                }
            }
            None => continue,
        };
        let mut target = destination_folder.join(format!("{new_stem}{suffix}.{target_ext}"));
        // A second subtitle of the same language gets a number.
        let mut copy = 1;
        while taken.contains(&target) {
            copy += 1;
            target = destination_folder.join(format!("{new_stem}{suffix}.{copy}.{target_ext}"));
        }
        if fs.exists(&target).await {
            continue;
        }
        // Of a link, the file it leads to is taken: the link may lead to a place that is gone
        // once the download is removed, and only from the folder it lies in.
        let (source, mode) = if entry.is_symlink {
            (fs.real_path(&entry.path).await, ImportMode::Copy)
        } else {
            (entry.path.clone(), request.mode)
        };
        if let Err(error) =
            transfer::transfer(fs, &settings, &source, &target, mode, request.source_must_stay).await
        {
            tracing::warn!(file = %entry.path.display(), %error, "an extra file could not be imported");
            continue;
        }
        taken.insert(target.clone());
        let Some(relative) = relative_to(&pipeline_version_path(record), &target) else { continue };
        let (language, tags) = if subtitle { subtitle_language(&suffix) } else { (None, Vec::new()) };
        let new = NewExtraFile {
            title_id: record.title_id,
            version_id: record.version_id,
            media_file_id: Some(record.id),
            kind: if subtitle { ExtraKind::Subtitle } else { ExtraKind::Other },
            consumer: None,
            relative_path: relative,
            language,
            language_tags: tags,
            hash: None,
        };
        if let Err(error) = pipeline.core().files().put_extra(new).await {
            tracing::warn!(%error, "an imported extra file could not be recorded");
        }
    }
}

/// What tells a file from another one at its place: which one it is, its size and its date.
type Mark = (Identity, u64, Option<SystemTime>);

async fn mark_of(fs: &Fs, path: &Path) -> Option<Mark> {
    let meta = fs.metadata(path).await.ok()?;
    Some((fs.identity(path).await.ok()?, meta.len(), meta.modified().ok()))
}

/// What lies at the places of the extra files of `replaced` before an import script runs. It can
/// write a subtitle under the name the old one has, and need not say so.
pub(crate) async fn before_script(
    pipeline: &Pipeline,
    version_id: i64,
    replaced: &[MediaFile],
) -> Vec<(PathBuf, Option<Mark>)> {
    let mut out = Vec::new();
    if replaced.is_empty() {
        return out;
    }
    let Ok(extras) = pipeline.core().files().extras_of_version(version_id).await else { return out };
    for extra in extras.iter().filter(|e| replaced.iter().any(|old| Some(old.id) == e.media_file_id)) {
        let path = PathBuf::from(&extra.path);
        let mark = mark_of(pipeline.core().fs(), &path).await;
        out.push((path, mark));
    }
    out
}

/// Those of the places that hold another file than `before`.
pub(crate) async fn made_since(fs: &Fs, before: Vec<(PathBuf, Option<Mark>)>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for (path, mark) in before {
        let now = mark_of(fs, &path).await;
        if now.is_some() && now != mark {
            out.push(path);
        }
    }
    out
}

/// Takes files that an import script made anew off the record of the file they were of, so that
/// they are not deleted with it.
pub(crate) async fn keep(pipeline: &Pipeline, version_id: i64, made: &[PathBuf]) {
    let store = pipeline.core().files();
    if made.is_empty() {
        return;
    }
    let Ok(extras) = store.extras_of_version(version_id).await else { return };
    for extra in extras.iter().filter(|extra| made.iter().any(|path| Path::new(&extra.path) == path)) {
        if let Err(error) = store.remove_extra(extra.id).await {
            tracing::warn!(%error, "the record of an extra file could not be removed");
        }
    }
}

/// Records files that an import script made beside the media file, which it made as `before` and
/// which may have another name since.
pub(crate) async fn record_made(
    pipeline: &Pipeline,
    version: &Version,
    record: &MediaFile,
    before: &Path,
    made: &[PathBuf],
) {
    let fs = pipeline.core().fs();
    let now = Path::new(&record.path);
    let kind = if is_media(ReleaseKind::Music, now) { ReleaseKind::Music } else { ReleaseKind::Movie };
    for path in made {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let is_file = fs.metadata(path).await.is_ok_and(|meta| meta.is_file());
        if !is_file || is_media(kind, path) || relative_to(&version.path, path).is_none() {
            tracing::warn!(file = %path.display(), "an extra file named by an import script is not one of the title's folder");
            continue;
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let suffix = rest_after(&stem_of(before), &name);
        let mut path = path.clone();
        if let Some(suffix) = suffix
            && before != now
        {
            let target = now.with_file_name(format!("{}{suffix}.{ext}", stem_of(now)));
            if fs.symlink_metadata(&target).await.is_err() {
                match moving::rename_file(fs, &path, &target).await {
                    Ok(()) => path = target,
                    Err(error) => {
                        tracing::warn!(file = %path.display(), %error, "an extra file could not be renamed");
                    }
                }
            }
        }
        let Some(relative_path) = relative_to(&version.path, &path) else { continue };
        let subtitle = is_subtitle(&path) || is_text_subtitle(&stem_of(before), &name, &ext);
        let (language, language_tags) =
            if subtitle { subtitle_language(suffix.unwrap_or_default()) } else { (None, Vec::new()) };
        let new = NewExtraFile {
            title_id: record.title_id,
            version_id: record.version_id,
            media_file_id: Some(record.id),
            kind: if subtitle { ExtraKind::Subtitle } else { ExtraKind::Other },
            consumer: None,
            relative_path,
            language,
            language_tags,
            hash: None,
        };
        if let Err(error) = pipeline.core().files().put_extra(new).await {
            tracing::warn!(%error, "an extra file made by an import script could not be recorded");
        }
    }
}

/// The folder of a media file's version, from its whole and relative paths.
fn pipeline_version_path(file: &MediaFile) -> String {
    file.path
        .strip_suffix(&file.relative_path.replace('/', std::path::MAIN_SEPARATOR_STR))
        .map(|p| p.trim_end_matches(['/', '\\']).to_string())
        .unwrap_or_else(|| {
            Path::new(&file.path).parent().map(|p| p.display().to_string()).unwrap_or_default()
        })
}

/// The two-letter code names use for a language.
fn iso_code(name: &str) -> String {
    let code = match name {
        "English" => "en",
        "French" => "fr",
        "Spanish" | "Spanish (Latino)" => "es",
        "German" => "de",
        "Italian" => "it",
        "Danish" => "da",
        "Dutch" | "Flemish" => "nl",
        "Japanese" => "ja",
        "Icelandic" => "is",
        "Chinese" => "zh",
        "Russian" => "ru",
        "Polish" => "pl",
        "Vietnamese" => "vi",
        "Swedish" => "sv",
        "Norwegian" => "no",
        "Finnish" => "fi",
        "Turkish" => "tr",
        "Portuguese" | "Portuguese (Brazil)" => "pt",
        "Greek" => "el",
        "Korean" => "ko",
        "Hungarian" => "hu",
        "Hebrew" => "he",
        "Lithuanian" => "lt",
        "Czech" => "cs",
        "Hindi" => "hi",
        "Romanian" => "ro",
        "Thai" => "th",
        "Bulgarian" => "bg",
        "Arabic" => "ar",
        "Ukrainian" => "uk",
        "Persian" => "fa",
        "Bengali" => "bn",
        "Slovak" => "sk",
        "Latvian" => "lv",
        "Indonesian" => "id",
        "Catalan" => "ca",
        "Croatian" => "hr",
        "Serbian" => "sr",
        "Slovenian" => "sl",
        "Estonian" => "et",
        "Bosnian" => "bs",
        "Tamil" => "ta",
        "Telugu" => "te",
        "Macedonian" => "mk",
        "Malayalam" => "ml",
        "Kannada" => "kn",
        "Albanian" => "sq",
        "Afrikaans" => "af",
        "Marathi" => "mr",
        "Tagalog" => "tl",
        "Urdu" => "ur",
        "Romansh" => "rm",
        "Mongolian" => "mn",
        "Georgian" => "ka",
        "Irish" => "ga",
        "Azerbaijani" => "az",
        "Uzbek" => "uz",
        "Malay" => "ms",
        _ => "",
    };
    code.to_string()
}

/// Records the extra files in a folder that are named for a video or track there and have no
/// record yet, such as a subtitle that came after the last scan, so that they go along when it
/// is renamed.
pub(crate) async fn record_beside(pipeline: &Pipeline, version: &Version, folder: &Path) {
    let Ok(files) = pipeline.core().files().of_version(version.id).await else { return };
    let Ok(entries) = pipeline.core().fs().read_dir_through_links(folder).await else { return };
    let stems: Vec<String> = files
        .iter()
        .map(|file| Path::new(&file.path))
        .filter(|path| path.parent() == Some(folder))
        .map(stem_of)
        .collect();
    let found: Vec<PathBuf> = entries
        .into_iter()
        .filter(|entry| entry.is_file)
        .filter(|entry| {
            let name = entry.file_name.to_string_lossy();
            is_media(ReleaseKind::Movie, &entry.path)
                || is_media(ReleaseKind::Music, &entry.path)
                || stems.iter().any(|stem| {
                    let ext = entry.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
                    suffix_after(stem, &name).is_some() || may_describe(stem, &name, &ext.unwrap_or_default())
                })
        })
        .map(|entry| entry.path)
        .collect();
    discover_extras(pipeline, version, &files, &found, &HashSet::new()).await;
}

/// Moves the extra files of a media file along when it is renamed.
pub async fn rename_extras(pipeline: &Pipeline, old: &MediaFile, new_path: &Path, version_path: &str) {
    let fs = pipeline.core().fs();
    let Ok(extras) = pipeline.core().files().extras_of_version(old.version_id).await else { return };
    let old_stem = stem_of(Path::new(&old.path));
    let new_stem = stem_of(new_path);
    let Some(folder) = new_path.parent() else { return };
    for extra in extras.into_iter().filter(|e| e.media_file_id == Some(old.id) && e.consumer.is_none()) {
        let name =
            Path::new(&extra.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(suffix) = rest_after(&old_stem, &name) else { continue };
        let mut target = folder.join(format!("{new_stem}{suffix}.{}", extra.extension));
        // A file that has the name already is another one, which a rename would replace.
        let mut copy = 1;
        while target != Path::new(&extra.path)
            && fs.symlink_metadata(&target).await.is_ok()
            && !moving::is_respelling(fs, Path::new(&extra.path), &target).await
        {
            copy += 1;
            target = folder.join(format!("{new_stem}{suffix}.{copy}.{}", extra.extension));
        }
        if target == Path::new(&extra.path) {
            continue;
        }
        if let Err(error) = moving::rename_file(fs, Path::new(&extra.path), &target).await {
            tracing::warn!(file = %extra.path, %error, "an extra file could not be renamed");
            continue;
        }
        if let Some(relative) = relative_to(version_path, &target)
            && let Err(error) = pipeline.core().files().move_extra(extra.id, &relative).await
        {
            tracing::warn!(%error, "the record of a renamed extra file could not be updated");
        }
    }
}

/// Deletes the extra files of a media file (into the recycle bin when one is set), the
/// metadata writers' included, and forgets them.
pub async fn delete_extras_of(pipeline: &Pipeline, file: &MediaFile) {
    let Ok(extras) = pipeline.core().files().extras_of_version(file.version_id).await else { return };
    let subfolder =
        Path::new(&pipeline_version_path(file)).file_name().map(|n| n.to_string_lossy().into_owned());
    for extra in extras.into_iter().filter(|e| e.media_file_id == Some(file.id)) {
        let path = Path::new(&extra.path);
        if pipeline.core().fs().exists(path).await
            && let Err(error) = pipeline.core().recycle_bin().delete_file(path, subfolder.as_deref()).await
        {
            tracing::warn!(file = %extra.path, %error, "an extra file could not be deleted");
            continue;
        }
        if let Err(error) = pipeline.core().files().remove_extra(extra.id).await {
            tracing::warn!(%error, "the record of a deleted extra file could not be removed");
        }
    }
}

/// Whether an extra file is of another one of `videos` than of `owner`: it is named for that one,
/// or it lies where others are and `owner` is not.
fn is_of_another(owner: &Path, extra: &Path, videos: &[&Path]) -> bool {
    let name = extra.file_name().unwrap_or_default().to_string_lossy();
    let named_for = videos
        .iter()
        .chain([&owner])
        .filter(|video| video.parent() == extra.parent() && suffix_after(&stem_of(video), &name).is_some())
        .max_by_key(|video| stem_of(video).len());
    if let Some(video) = named_for {
        return *video != owner;
    }
    for folder in extra.ancestors().skip(1) {
        if owner.parent() == Some(folder) {
            return false;
        }
        if videos.iter().any(|video| video.parent() == Some(folder)) {
            return true;
        }
    }
    false
}

/// Records extra files found beside the media files of a version during a scan. `found` is what
/// is the version's own in its folder; what is recorded of the folders `others`, which are other
/// titles', is forgotten, and so is what belongs to a video that is not recorded: the extras of a
/// file are deleted with it.
pub(crate) async fn discover_extras(
    pipeline: &Pipeline,
    version: &Version,
    files: &[MediaFile],
    found: &[PathBuf],
    others: &HashSet<PathBuf>,
) {
    let settings = pipeline.settings();
    let wanted = settings.extra_extensions();
    let store = pipeline.core().files();
    let Ok(extras) = store.extras_of_version(version.id).await else { return };
    let videos: Vec<&Path> = found
        .iter()
        .map(PathBuf::as_path)
        .filter(|path| is_media(ReleaseKind::Movie, path) || is_media(ReleaseKind::Music, path))
        .collect();
    let mut known = HashSet::new();
    for extra in extras {
        let path = PathBuf::from(&extra.path);
        // The record of its video is gone. The file can be of another one by now, such as the same
        // film with another ending, and is looked at like one that is not recorded.
        if extra.media_file_id.is_none() && found.contains(&path) {
            let is_free = match (extra.kind, &extra.consumer) {
                (ExtraKind::Metadata, _) if extra.hash.is_none() => {
                    MetadataFiles::recognise(pipeline.core(), version.title_id, version.id, &path)
                        .await
                        .is_some_and(|new| new.media_file_id.is_some())
                }
                (ExtraKind::Subtitle | ExtraKind::Other, None) => true,
                _ => false,
            };
            if is_free {
                match store.remove_extra(extra.id).await {
                    Ok(()) => continue,
                    Err(error) => tracing::warn!(%error, "the record of an extra file could not be removed"),
                }
            }
        }
        let owner = files.iter().find(|file| Some(file.id) == extra.media_file_id);
        let is_strange = path.parent().is_some_and(|folder| others.contains(folder))
            || owner.is_some_and(|file| is_of_another(Path::new(&file.path), &path, &videos));
        if extra.consumer.is_none() && is_strange {
            match store.remove_extra(extra.id).await {
                Ok(()) => continue,
                Err(error) => tracing::warn!(%error, "the record of an extra file could not be removed"),
            }
        }
        known.insert(path);
    }
    for path in found {
        if known.contains(path) {
            continue;
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let subtitle = SUBTITLE_EXTENSIONS.contains(&ext.as_str()) && ext != "txt"
            || files.iter().any(|f| is_text_subtitle(&stem_of(Path::new(&f.path)), &name, &ext));
        if !subtitle
            && files.iter().any(|f| may_describe(&stem_of(Path::new(&f.path)), &name, &ext))
            && let Some(new) =
                MetadataFiles::recognise(pipeline.core(), version.title_id, version.id, path).await
        {
            if new.media_file_id.is_some()
                && let Err(error) = store.put_extra(new).await
            {
                tracing::debug!(%error, "a metadata file found on disk could not be recorded");
            }
            continue;
        }
        if !subtitle && !wanted.contains(&ext) {
            continue;
        }
        let named_for =
            |video: &Path| video.parent() == path.parent() && suffix_after(&stem_of(video), &name).is_some();
        let owner = files
            .iter()
            .filter(|f| named_for(Path::new(&f.path)))
            .max_by_key(|f| stem_of(Path::new(&f.path)).len())
            // The only file of a version has every extra that is not named for another video.
            .or_else(|| files.first().filter(|_| files.len() == 1))
            .filter(|f| !is_of_another(Path::new(&f.path), path, &videos));
        let Some(owner) = owner else { continue };
        // Nor one of another episode, also when that episode's video is not there.
        let stem = stem_of(Path::new(&owner.path));
        if !named_for(Path::new(&owner.path))
            && let Some(ours) = mediarr_releases::parser::parse(ReleaseKind::Episode, &stem).episode
            && is_same_episode(&ours, &name) == Some(false)
        {
            continue;
        }
        let Some(relative) = relative_to(&version.path, path) else { continue };
        let suffix = rest_after(&stem, &name).unwrap_or_default();
        let (language, tags) = if subtitle { subtitle_language(suffix) } else { (None, Vec::new()) };
        let new = NewExtraFile {
            title_id: owner.title_id,
            version_id: owner.version_id,
            media_file_id: Some(owner.id),
            kind: if subtitle { ExtraKind::Subtitle } else { ExtraKind::Other },
            consumer: None,
            relative_path: relative,
            language,
            language_tags: tags,
            hash: None,
        };
        if let Err(error) = store.put_extra(new).await {
            tracing::debug!(%error, "an extra file found on disk could not be recorded");
        }
    }
}
