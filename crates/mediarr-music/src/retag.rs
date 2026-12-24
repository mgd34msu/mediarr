//! Writing the library's metadata into the tags of audio files (upstream Lidarr's
//! `AudioTagService`: `GetRetagPreviewsByArtist`, `GetRetagPreviewsByAlbum`, `RetagFiles`,
//! `RetagArtist`, and the tags written on import).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};
use mediarr_core::announce::Body;
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Item, TitleDetail};
use mediarr_core::{Core, Error, Result};
use mediarr_import::{Pipeline, Work};
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::data;
use crate::settings::{MusicSettings, WriteAudioTags};
use crate::tags::{self, TagDifference, TagValues};

/// What writing the tags would change in one file.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RetagPreview {
    pub file_id: i64,
    pub artist_id: i64,
    pub album_id: Option<i64>,
    pub track_ids: Vec<i64>,
    /// Absolute track numbers on the release.
    pub track_numbers: Vec<i32>,
    pub path: String,
    pub changes: Vec<TagDifference>,
}

fn medium_entry(release: &Item, medium: i32) -> Option<Value> {
    release
        .data
        .get("media")
        .and_then(Value::as_array)
        .and_then(|media| media.iter().find(|m| data::int(m, "number") == Some(i64::from(medium))).cloned())
}

/// The tags the library would write into a file: those of its first track.
pub fn values_for(detail: &TitleDetail, file: &MediaFile) -> Option<TagValues> {
    let track = detail
        .items
        .iter()
        .filter(|i| i.kind == "track" && file.item_ids.contains(&i.id))
        .min_by_key(|t| t.number)?;
    let (album, release) = data::album_of_track(detail, track)?;
    let medium = data::medium_of(track);
    let entry = medium_entry(release, medium);
    let media_count = release.data.get("media").and_then(Value::as_array).map(Vec::len).unwrap_or(1);
    let title = &detail.title;
    let artist_mbid = data::artist_mbid(title).unwrap_or_default();
    let date = data::text(&release.data, "releaseDate")
        .map(|d| d.chars().take(10).collect::<String>())
        .unwrap_or_default();
    let original = data::text(&album.data, "releaseDate")
        .map(|d| d.chars().take(10).collect::<String>())
        .unwrap_or_default();
    let year = date.get(..4).or(original.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0);
    let mut genres = data::strings(&album.data, "genres");
    if genres.is_empty() {
        genres = data::strings(&title.data, "genres");
    }
    Some(TagValues {
        title: track.name.clone(),
        artist: data::text(&track.data, "artistCredit").unwrap_or_else(|| title.name.clone()),
        album_artist: data::text(&release.data, "artistCredit")
            .or_else(|| data::text(&album.data, "artistCredit"))
            .unwrap_or_else(|| title.name.clone()),
        album: album.name.clone(),
        track_number: u32::try_from(data::medium_position(track)).unwrap_or(0),
        track_total: entry
            .as_ref()
            .and_then(|m| data::int(m, "trackCount"))
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
        disc_number: u32::try_from(medium).unwrap_or(1),
        disc_total: u32::try_from(media_count).unwrap_or(1),
        date,
        original_date: original,
        year,
        country: data::text(&release.data, "country").unwrap_or_default(),
        label: data::strings(&release.data, "labels").into_iter().next().unwrap_or_default(),
        catalog_number: data::strings(&release.data, "catalogNumbers").into_iter().next().unwrap_or_default(),
        media_format: entry.as_ref().and_then(|m| data::text(m, "format")).unwrap_or_default(),
        genres,
        recording_mbid: data::text(&track.data, "recordingId").unwrap_or_default(),
        track_mbid: track.foreign_id.clone().unwrap_or_default(),
        release_mbid: release.foreign_id.clone().unwrap_or_default(),
        release_group_mbid: album.foreign_id.clone().unwrap_or_default(),
        artist_mbid: data::strings(&track.data, "artistMbIds")
            .into_iter()
            .next()
            .unwrap_or_else(|| artist_mbid.clone()),
        album_artist_mbid: data::strings(&album.data, "artistMbIds")
            .into_iter()
            .next()
            .unwrap_or(artist_mbid),
        release_type: data::text(&album.data, "albumType").map(|t| t.to_lowercase()).unwrap_or_default(),
    })
}

/// Where the cover of a file's album is, when the settings say to embed it.
fn cover_url(settings: &MusicSettings, detail: &TitleDetail, file: &MediaFile) -> Option<String> {
    if !settings.embed_cover_art {
        return None;
    }
    let album = album_of_file(detail, file)?;
    let album = detail.items.iter().find(|i| i.id == album)?;
    data::image_of(&album.data, &["cover"])
        .and_then(|i| i.get("url"))
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty())
        .map(str::to_string)
}

/// The change embedding the cover makes in a file that has none.
fn cover_change(file: &MediaFile, url: Option<&String>, current: &tags::FileTags) -> Option<TagDifference> {
    url.filter(|url| !current.has_cover && !is_unfit(file, url)).map(|_| TagDifference {
        field: "Cover Art".to_string(),
        old: String::new(),
        new: "Album cover".to_string(),
    })
}

/// The largest picture that goes into a file as it is. The archive keeps the scans people send
/// in, of up to a hundred megabytes: every track would grow by one, and a FLAC file cannot hold
/// more than 16 at all.
const LARGEST_COVER: usize = 2 * 1024 * 1024;

/// What became of the cover a file is to get.
#[derive(Debug, Clone, PartialEq)]
enum Cover {
    Picture(Vec<u8>),
    /// There is no picture that can be put into a file at its address.
    Unfit,
    /// Its host could not be asked.
    Away,
}

/// The covers files were found not to take, by the file and the cover's address, with when that
/// was. They are not proposed for the file again before a day has gone by.
static UNFIT: Mutex<BTreeMap<(i64, String), DateTime<Utc>>> = Mutex::new(BTreeMap::new());

fn is_unfit(file: &MediaFile, url: &str) -> bool {
    let unfit = UNFIT.lock().unwrap_or_else(PoisonError::into_inner);
    unfit.get(&(file.id, url.to_string())).is_some_and(|found| *found > Utc::now() - Duration::days(1))
}

fn set_unfit(file: &MediaFile, url: &str) {
    let mut unfit = UNFIT.lock().unwrap_or_else(PoisonError::into_inner);
    unfit.insert((file.id, url.to_string()), Utc::now());
}

/// The cover asked for last and when. The files of an album come one after another: a host that
/// does not answer is then waited for once, not again for every track.
static LAST_COVER: Mutex<Option<(String, DateTime<Utc>, Cover)>> = Mutex::new(None);

/// The cover picture for a file, in a size every kind of file can hold.
async fn cover_at(core: &Core, url: &str) -> Cover {
    if let Some((address, asked, cover)) = &*LAST_COVER.lock().unwrap_or_else(PoisonError::into_inner)
        && address == url
        && *asked > Utc::now() - Duration::minutes(2)
    {
        return cover.clone();
    }
    let cover = fetch_cover(core, url).await;
    *LAST_COVER.lock().unwrap_or_else(PoisonError::into_inner) =
        Some((url.to_string(), Utc::now(), cover.clone()));
    cover
}

/// The Cover Art Archive has each of its pictures in smaller sizes too, always as JPEG.
fn archive_thumbnail(url: &str) -> Option<String> {
    let (start, _) = url.strip_prefix("https://coverartarchive.org/release/")?.rsplit_once('.')?;
    Some(format!("https://coverartarchive.org/release/{start}-1200.jpg"))
}

/// Asks for the cover through the metadata gateway's picture store: the archive's copy of 1200
/// pixels, else the picture itself, else a small copy of it.
async fn fetch_cover(core: &Core, url: &str) -> Cover {
    use mediarr_metadata::Error as Trouble;
    let Some(gateway) = core.service::<mediarr_metadata::Gateway>() else { return Cover::Away };
    let thumbnail = archive_thumbnail(url);
    let sizes = thumbnail.iter().map(|small| (small.as_str(), None)).chain([(url, None), (url, Some(500))]);
    let mut outcome = Cover::Unfit;
    for (address, height) in sizes {
        match gateway.image(address, height).await {
            // Tags hold no WebP.
            Ok(found) if found.bytes.len() <= LARGEST_COVER && found.content_type != "image/webp" => {
                return Cover::Picture(found.bytes);
            }
            Ok(_) => {}
            Err(error) => {
                tracing::debug!(url = %address, %error, "an album cover could not be had");
                if matches!(error, Trouble::Unreachable { .. } | Trouble::RateLimited { .. }) {
                    outcome = Cover::Away;
                    break;
                }
            }
        }
    }
    outcome
}

fn album_of_file(detail: &TitleDetail, file: &MediaFile) -> Option<i64> {
    detail
        .items
        .iter()
        .find(|i| i.kind == "track" && file.item_ids.contains(&i.id))
        .and_then(|t| data::album_of_track(detail, t))
        .map(|(album, _)| album.id)
}

/// What writing the tags would change in the files of an artist, or of one of its albums.
pub async fn preview(core: &Core, title_id: i64, album_id: Option<i64>) -> Result<Vec<RetagPreview>> {
    let detail = core.library().get_title(title_id).await?;
    if detail.title.media_type != crate::MEDIA_TYPE {
        return Err(Error::invalid(format!("title {title_id} is not an artist")));
    }
    let settings = core.settings().get::<MusicSettings>();
    let mut out = Vec::new();
    for file in core.files().of_title(title_id).await? {
        let album = album_of_file(&detail, &file);
        if album_id.is_some() && album != album_id {
            continue;
        }
        let Some(wanted) = values_for(&detail, &file) else { continue };
        let current = match tags::read(core, Path::new(&file.path)).await {
            Ok(current) => current,
            Err(error) => {
                tracing::warn!(file = %file.path, %error, "a file whose tags could not be read is left out");
                continue;
            }
        };
        let mut changes = tags::differences(&current, &wanted);
        changes.extend(cover_change(&file, cover_url(&settings, &detail, &file).as_ref(), &current));
        if changes.is_empty() {
            continue;
        }
        let mut track_numbers: Vec<i32> =
            detail.items.iter().filter(|i| file.item_ids.contains(&i.id)).filter_map(|i| i.number).collect();
        track_numbers.sort_unstable();
        out.push(RetagPreview {
            file_id: file.id,
            artist_id: title_id,
            album_id: album,
            track_ids: file.item_ids.clone(),
            track_numbers,
            path: file.path.clone(),
            changes,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Writes the tags of one file when they differ from the library's, and says so.
pub async fn write_file(core: &Core, detail: &TitleDetail, file: &MediaFile) -> Result<bool> {
    let Some(wanted) = values_for(detail, file) else { return Ok(false) };
    let path = Path::new(&file.path);
    let current = tags::read(core, path).await?;
    let settings = core.settings().get::<MusicSettings>();
    let url = cover_url(&settings, detail, file);
    let mut changes = tags::differences(&current, &wanted);
    let new_cover = cover_change(file, url.as_ref(), &current);
    if changes.is_empty() && new_cover.is_none() {
        return Ok(false);
    }
    let cover = match &url {
        Some(url) => match cover_at(core, url).await {
            Cover::Picture(bytes) => Some(bytes),
            Cover::Unfit => {
                if new_cover.is_some() {
                    tracing::warn!(file = %file.path, %url, "no picture for the cover of a file could be had");
                    set_unfit(file, url);
                }
                None
            }
            Cover::Away => None,
        },
        None => None,
    };
    let mut embedded = cover.is_some();
    if changes.is_empty() && !embedded {
        return Ok(false);
    }
    let scrub = settings.scrub_audio_tags;
    let mut written = tags::write(core, path, &wanted, scrub, cover).await;
    if let Err(Error::Invalid(reason)) = &written
        && embedded
        && let Some(url) = &url
    {
        // The tags are not given up because the file cannot take the picture.
        tracing::warn!(file = %file.path, %url, %reason, "the album cover could not be put into a file");
        embedded = false;
        if !changes.is_empty() {
            written = tags::write(core, path, &wanted, scrub, None).await;
        }
        if changes.is_empty() || written.is_ok() {
            set_unfit(file, url);
        }
        if changes.is_empty() {
            return Ok(false);
        }
    }
    written?;
    changes.extend(new_cover.filter(|_| embedded));
    // The file changed on disk: its size with it.
    if let Ok(meta) = core.fs().metadata(path).await {
        let mut new = mediarr_core::files::MediaFiles::as_new(file);
        new.size = i64::try_from(meta.len()).unwrap_or(file.size);
        if new.size != file.size {
            core.files().update(file.id, new).await?;
        }
    }
    let version = detail.title.versions.iter().find(|v| v.id == file.version_id);
    let title = mediarr_import::announce::title_info(core, &detail.title, version).await;
    let items = mediarr_import::announce::item_infos(&detail.items, &file.item_ids);
    let info = mediarr_import::announce::file_info(file, &[], None);
    core.events().announce(Body::Retag { title, items, file: info, changes });
    tracing::info!(file = %file.path, "wrote the tags of a file");
    Ok(true)
}

/// Writes the tags of the files of an artist (all, or those given); how many changed. With
/// files given, the first that fails ends it.
pub async fn retag(core: &Core, title_id: i64, file_ids: Option<&[i64]>) -> Result<usize> {
    retag_until(core, title_id, file_ids, &|| false).await
}

/// [`retag`] that ends before the next file when `stop` says so.
pub(crate) async fn retag_until(
    core: &Core,
    title_id: i64,
    file_ids: Option<&[i64]>,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<usize> {
    core.events().allow_change()?;
    write_files(core, title_id, file_ids, file_ids.is_some(), stop).await
}

/// What a file would get written into its tags: the values, and where its cover is from.
pub(crate) type Wanted = HashMap<i64, (TagValues, Option<String>)>;

fn wanted_in(core: &Core, detail: &TitleDetail, files: &[MediaFile]) -> Wanted {
    let settings = core.settings().get::<MusicSettings>();
    files
        .iter()
        .filter_map(|file| {
            let values = values_for(detail, file)?;
            Some((file.id, (values, cover_url(&settings, detail, file))))
        })
        .collect()
}

/// What the tags of an artist's files should say now, to be handed to [`sync`] once the
/// metadata was read again. Nothing when the settings do not say to keep them in step.
pub(crate) async fn wanted_now(core: &Core, title_id: i64) -> Result<Wanted> {
    let settings = core.settings().get::<MusicSettings>();
    if settings.write_audio_tags != WriteAudioTags::Sync || core.fs().safe_mode() {
        return Ok(Wanted::new());
    }
    let detail = core.library().get_title(title_id).await?;
    Ok(wanted_in(core, &detail, &core.files().of_title(title_id).await?))
}

/// Writes the tags of the files for which the metadata says something else than it did when
/// `before` was taken (upstream's `AudioTagService.SyncTags`).
pub(crate) async fn sync(core: &Core, title_id: i64, before: Wanted) {
    if before.is_empty() {
        return;
    }
    let written = async {
        core.events().allow_change()?;
        let detail = core.library().get_title(title_id).await?;
        let now = wanted_in(core, &detail, &core.files().of_title(title_id).await?);
        let changed: Vec<i64> = now
            .into_iter()
            .filter(|(id, wanted)| before.get(id).is_some_and(|old| old != wanted))
            .map(|(id, _)| id)
            .collect();
        if changed.is_empty() {
            return Ok(0);
        }
        write_files(core, title_id, Some(&changed), false, &|| false).await
    };
    match written.await {
        Ok(0) => {}
        Ok(written) => tracing::info!(title_id, written, "brought tags in step with the metadata"),
        Err(error) => {
            tracing::warn!(title_id, %error, "the tags could not be brought in step with the metadata")
        }
    }
}

/// The work of [`retag_until`] and [`sync`], while nothing else moves, renames or replaces the
/// artist's files.
async fn write_files(
    core: &Core,
    title_id: i64,
    file_ids: Option<&[i64]>,
    stop_at_error: bool,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<usize> {
    let work = async {
        let detail = core.library().get_title(title_id).await?;
        if detail.title.media_type != crate::MEDIA_TYPE {
            return Err(Error::invalid(format!("title {title_id} is not an artist")));
        }
        let mut written = 0;
        for file in core.files().of_title(title_id).await? {
            if file_ids.is_some_and(|ids| !ids.contains(&file.id)) {
                continue;
            }
            if stop() {
                break;
            }
            match write_file(core, &detail, &file).await {
                Ok(true) => {
                    written += 1;
                    record_retag(core, &detail, &file).await;
                }
                Ok(false) => {}
                Err(error) if stop_at_error => return Err(error),
                Err(error) => {
                    tracing::warn!(file = %file.path, %error, "the tags of a file could not be written")
                }
            }
        }
        Ok(written)
    };
    match core.service::<Pipeline>() {
        Some(pipeline) => pipeline.for_title(title_id, Work::Changing, work).await,
        None => work.await,
    }
}

async fn record_retag(core: &Core, detail: &TitleDetail, file: &MediaFile) {
    let recorded = core
        .history()
        .record(mediarr_core::history::NewHistory {
            media_type: detail.title.media_type.clone(),
            title_id: Some(detail.title.id),
            version_id: Some(file.version_id),
            item_ids: file.item_ids.clone(),
            event_type: Some(mediarr_core::history::HistoryEventType::FileRetagged),
            source_title: file.relative_path.clone(),
            quality: Some(file.quality.clone()),
            quality_name: Some(file.quality_name.clone()),
            languages: file.languages.clone(),
            custom_formats: Vec::new(),
            custom_format_score: file.custom_format_score,
            download_id: None,
            data: [("path".to_string(), file.path.clone())].into_iter().collect(),
        })
        .await;
    if let Err(error) = recorded {
        tracing::warn!(file = %file.path, %error, "the retagging of a file could not be put in the history");
    }
}
