//! Files that come with media files: subtitles and whatever else the settings name
//! (upstream's `ExistingExtraFileService`, `SubtitleService` and `OtherExtraFileService`).

use std::path::{Path, PathBuf};

use mediarr_core::files::{ExtraKind, MediaFile, NewExtraFile, relative_to};

use crate::local::{LocalFile, SUBTITLE_EXTENSIONS, is_media, is_subtitle, language_of_code};
use crate::pipeline::{ImportRequest, Pipeline};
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
/// `Movie.en.forced.srt` for `Movie`.
fn suffix_after(stem: &str, name: &str) -> Option<String> {
    let without_ext = name.rsplit_once('.').map_or(name, |(s, _)| s);
    if !without_ext.to_lowercase().starts_with(&stem.to_lowercase()) {
        return None;
    }
    Some(without_ext[stem.len()..].to_string())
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
    let Ok(entries) = fs.read_dir_through_links(folder).await else { return };
    let kind = local.file_info.kind;
    let media_in_folder = entries.iter().filter(|e| e.is_file && is_media(kind, &e.path)).count();
    let source_stem = stem_of(&local.path);
    let destination = PathBuf::from(&record.path);
    let new_stem = stem_of(&destination);
    let Some(destination_folder) = destination.parent() else { return };
    for entry in entries.iter().filter(|e| e.is_file) {
        let name = entry.file_name.to_string_lossy().into_owned();
        let ext =
            entry.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if is_media(kind, &entry.path) || ext.is_empty() {
            continue;
        }
        let subtitle = is_subtitle(&entry.path);
        if !subtitle && !wanted.contains(&ext) {
            continue;
        }
        if name.to_ascii_lowercase().contains("sample") {
            continue;
        }
        // A release's nfo is kept as `.nfo-orig`, as upstream does, so it does not stand in
        // for the metadata writers' own.
        let target_ext = if ext == "nfo" { "nfo-orig".to_string() } else { ext.clone() };
        let suffix = match suffix_after(&source_stem, &name) {
            Some(suffix) => suffix,
            // With one media file in the folder, every extra is its own.
            None if media_in_folder == 1 => {
                let own = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
                if subtitle {
                    // Keep only the language and tags of a subtitle named otherwise.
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
                } else {
                    String::new()
                }
            }
            None => continue,
        };
        let target = destination_folder.join(format!("{new_stem}{suffix}.{target_ext}"));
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
        "Spanish" => "es",
        "German" => "de",
        "Italian" => "it",
        "Danish" => "da",
        "Dutch" => "nl",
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
        _ => "",
    };
    code.to_string()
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
        let Some(suffix) = suffix_after(&old_stem, &name) else { continue };
        let target = folder.join(format!("{new_stem}{suffix}.{}", extra.extension));
        if target == Path::new(&extra.path) {
            continue;
        }
        if let Err(error) = fs.rename(Path::new(&extra.path), &target).await {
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

/// Records extra files found beside the media files of a version during a scan.
pub async fn discover_extras(
    pipeline: &Pipeline,
    version_path: &str,
    files: &[MediaFile],
    found: &[PathBuf],
) {
    let settings = pipeline.settings();
    let wanted = settings.extra_extensions();
    let known: Vec<String> = match pipeline
        .core()
        .files()
        .extras_of_version(files.first().map(|f| f.version_id).unwrap_or_default())
        .await
    {
        Ok(extras) => extras.into_iter().map(|e| e.path).collect(),
        Err(_) => return,
    };
    for path in found {
        let display = path.display().to_string();
        if known.contains(&display) {
            continue;
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let subtitle = SUBTITLE_EXTENSIONS.contains(&ext.as_str()) && ext != "txt";
        if !subtitle && !wanted.contains(&ext) {
            continue;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let owner = files.iter().find(|f| {
            let stem = stem_of(Path::new(&f.path));
            suffix_after(&stem, &name).is_some() && Path::new(&f.path).parent() == path.parent()
        });
        let Some(owner) = owner.or_else(|| (files.len() == 1).then(|| &files[0])) else { continue };
        let Some(relative) = relative_to(version_path, path) else { continue };
        let stem = stem_of(Path::new(&owner.path));
        let suffix = suffix_after(&stem, &name).unwrap_or_default();
        let (language, tags) = if subtitle { subtitle_language(&suffix) } else { (None, Vec::new()) };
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
        if let Err(error) = pipeline.core().files().put_extra(new).await {
            tracing::debug!(%error, "an extra file found on disk could not be recorded");
        }
    }
}
