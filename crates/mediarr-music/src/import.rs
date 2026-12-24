//! Music's part of the import pipeline (upstream Lidarr's `ImportDecisionMaker`,
//! `IdentificationService` and import specifications): the tracks of a folder are read
//! from their tags, matched together to the release of an album they are nearest to (with
//! their fingerprints when the tags leave doubt), and decided on as an album; the files are
//! named by the track naming settings, their tags written as the settings say, and the
//! release they turned out to be becomes the wanted one.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock};

use chrono::{DateTime, Utc};
use mediarr_core::Core;
use mediarr_core::files::MediaFile;
use mediarr_core::media::folders::names_apart;
use mediarr_core::media::library::{Item, Title, TitleDetail, Version, clean_folder_name};
use mediarr_import::local::{LocalFile, Rejection};
use mediarr_import::{GroupContext, GroupImport, Identified, MediaImport};
use mediarr_releases::ReleaseKind;
use mediarr_releases::naming::{NamingFile, NamingSubject, NamingTitle};
use mediarr_releases::parser::{ParsedRelease, clean_title_for, parse_audio_quality};
use regex::Regex;

use crate::data;
use crate::fingerprint;
use crate::identify::{self, ALBUM_THRESHOLD, LocalTrack, Match, TRACK_THRESHOLD};
use crate::service::ArtistService;
use crate::settings::MusicSettings;
use crate::tags::{self, FileTags};

#[derive(Debug, Clone)]
pub struct MusicImport {
    core: Core,
    artists: Arc<ArtistService>,
}

impl MusicImport {
    pub fn new(core: Core, artists: Arc<ArtistService>) -> Self {
        Self { core, artists }
    }
}

/// `Artist - Album (Year)` or `Album (Year)` as a folder of tracks is often called.
fn folder_album(local: &LocalFile) -> Option<(String, String)> {
    let parsed = local.folder_info.as_ref().or(local.grab_info.as_ref())?.album.as_ref()?;
    Some((parsed.artist_name.clone(), parsed.album_title.clone()))
}

/// `CD 1`, `Disc 02 - Night`: the folder of one disc of an album.
static DISC_FOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*(?:cd|dis[ck])[\W_]*(\d+)\b").expect("a fixed pattern"));

/// The number of the disc whose folder a file lies in.
fn disc_of_folder(file: &Path) -> Option<i32> {
    let folder = file.parent()?.file_name()?.to_string_lossy();
    DISC_FOLDER.captures(&folder)?[1].parse().ok()
}

/// The name of the folder of an album a file lies in, for files that say nothing of it
/// themselves: `Stone Garden (2001)`, also above the folder of a disc. The folder of the
/// artist is not one.
fn album_folder(version: &Version, file: &Path) -> Option<String> {
    let artist = Path::new(&version.path);
    let named = |folder: &Path| folder.file_name().map(|n| n.to_string_lossy().into_owned());
    let folder = file.parent().filter(|f| *f != artist)?;
    let name = named(folder)?;
    let above = folder.parent().filter(|f| *f != artist).and_then(named);
    if DISC_FOLDER.is_match(&name) { above.or(Some(name)) } else { Some(name) }
}

/// The year in the name of an album's folder, wherever it stands: `Stone Garden (2001) [FLAC]`,
/// `[2001] Stone Garden`, `2001 - Stone Garden`.
static FOLDER_YEAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[(\[]((?:19|20)\d{2})[)\]]|^\s*((?:19|20)\d{2})\s*[-.]\s+").expect("a fixed pattern")
});

/// The title and the year (0 when there is none) of the album a folder of this name holds, for
/// files that say nothing of it themselves. The name mostly has the year in it and sometimes
/// the artist, but an album can be called so in full, and `parsed` is what the name says when it
/// is that of a release: what comes nearest to an album of the artist is taken.
fn album_in(detail: &TitleDetail, name: &str, parsed: Option<String>) -> (String, i32) {
    let artist = identify::clean(&detail.title.name);
    let without_artist = |name: &str| match name.split_once(" - ") {
        Some((first, rest)) if identify::clean(first) == artist => rest.trim().to_string(),
        _ => name.trim().to_string(),
    };
    let bare = without_artist(name);
    let (title, year) = match FOLDER_YEAR.captures(&bare) {
        Some(found) => {
            let year = found.get(1).or(found.get(2)).and_then(|y| y.as_str().parse().ok()).unwrap_or(0);
            let title = FOLDER_YEAR.replace(&bare, " ");
            (without_artist(title.trim().trim_start_matches("- ")), year)
        }
        None => (bare, 0),
    };
    let albums = data::albums(detail);
    let nearness = |title: &str| {
        let title = identify::clean(title);
        albums.iter().map(|a| identify::similarity(&identify::clean(&a.name), &title)).fold(0.0, f64::max)
    };
    let mut best = (title, year);
    // That it says `(Live)` must not get lost: the studio album would be the nearer one.
    let kinds = identify::recording_kinds(name);
    for other in [Some((name.to_string(), 0)), parsed.map(|title| (title, year))].into_iter().flatten() {
        if identify::recording_kinds(&other.0) == kinds && nearness(&other.0) > nearness(&best.0) {
            best = other;
        }
    }
    best
}

fn percent(value: f64) -> String {
    format!("{:.1}%", value * 100.0)
}

impl MediaImport for MusicImport {
    fn kind(&self) -> ReleaseKind {
        ReleaseKind::Music
    }

    fn script_prefix(&self) -> &'static str {
        "Lidarr"
    }

    /// Upstream's `ParsingService.GetArtist`: by any name of the artist.
    fn find_title(&self, titles: &[Title], parsed: &ParsedRelease) -> Option<i64> {
        let album = parsed.album.as_ref()?;
        let wanted = clean_title_for(ReleaseKind::Music, &album.artist_name);
        if wanted.is_empty() {
            return None;
        }
        titles
            .iter()
            .find(|t| data::names_of(t).iter().any(|n| clean_title_for(ReleaseKind::Music, n) == wanted))
            .map(|t| t.id)
    }

    /// The track a file holds when it is decided on alone: the album its folder names, the
    /// track its name numbers on the album's wanted release.
    fn items_of(&self, detail: &TitleDetail, local: &LocalFile) -> Result<Vec<i64>, String> {
        let (_, album_title) = folder_album(local)
            .ok_or_else(|| "Couldn't find similar album: the folder names none".to_string())?;
        let wanted = identify::clean(&album_title);
        let album = data::albums(detail)
            .into_iter()
            .max_by(|a, b| {
                identify::similarity(&identify::clean(&a.name), &wanted)
                    .total_cmp(&identify::similarity(&identify::clean(&b.name), &wanted))
            })
            .filter(|a| identify::similarity(&identify::clean(&a.name), &wanted) >= 0.8)
            .ok_or_else(|| format!("Couldn't find similar album for {album_title}"))?;
        let version = detail.title.versions.first().map(|v| v.id).unwrap_or(0);
        let release = data::monitored_release(detail, album.id, version)
            .ok_or_else(|| format!("{} has no release yet", album.name))?;
        let mut name = FileTags::default();
        name.fill_from_name(&local.path, None);
        // Renamed files of a later disc count from 1 again: the folder says which disc.
        if name.disc_number == 0 {
            name.disc_number = disc_of_folder(&local.path).and_then(|disc| disc.try_into().ok()).unwrap_or(0);
        }
        let tracks = data::tracks_of(detail, release.id);
        let found = tracks
            .iter()
            .find(|t| {
                let number = i32::try_from(name.track_number).unwrap_or(0);
                number > 0
                    && (t.number == Some(number)
                        && (name.disc_number == 0
                            || data::medium_of(t) == i32::try_from(name.disc_number).unwrap_or(1))
                        || data::medium_position(t) == number
                            && data::medium_of(t) == i32::try_from(name.disc_number.max(1)).unwrap_or(1))
            })
            .ok_or_else(|| "Unable to match the file to a track of the album".to_string())?;
        Ok(vec![found.id])
    }

    fn naming_title(&self, detail: &TitleDetail) -> NamingTitle {
        data::naming_title(&detail.title)
    }

    fn naming_subject(&self, detail: &TitleDetail, items: &[i64], file: NamingFile) -> NamingSubject {
        let tracks: Vec<_> =
            detail.items.iter().filter(|i| i.kind == "track" && items.contains(&i.id)).collect();
        let owner = tracks.first().and_then(|t| data::album_of_track(detail, t));
        NamingSubject {
            title: data::naming_title(&detail.title),
            file,
            album: owner.map(|(album, _)| data::naming_album(album)),
            media: owner.map(|(_, release)| data::naming_media(release)).unwrap_or_default(),
            tracks: tracks.iter().map(|t| data::naming_track(&detail.title, t)).collect(),
            ..Default::default()
        }
    }

    fn runtime(&self, _detail: &TitleDetail, _items: &[i64]) -> Option<i64> {
        None
    }

    /// The album's release date.
    fn release_date(&self, detail: &TitleDetail, items: &[i64]) -> Option<DateTime<Utc>> {
        detail
            .items
            .iter()
            .filter(|i| i.kind == "track" && items.contains(&i.id))
            .filter_map(|t| data::album_of_track(detail, t))
            .filter_map(|(album, _)| data::release_date(album))
            .min()
    }

    /// Upstream's `ArtistPathInRootFolderSpecification` is the pipeline's; what is left is
    /// the file's own: a track already held by a file that holds more
    /// (`SameTracksImportSpecification`).
    fn reject(
        &self,
        _detail: &TitleDetail,
        _local: &LocalFile,
        items: &[i64],
        existing: &[&MediaFile],
        _naming: Option<&mediarr_releases::naming::NamingConfig>,
    ) -> Vec<Rejection> {
        let mut out = Vec::new();
        if existing.iter().any(|f| {
            f.item_ids.iter().any(|i| !items.contains(i)) && f.item_ids.iter().any(|i| items.contains(i))
        }) {
            out.push(Rejection::permanent(
                "existingFileHasMoreTracks",
                "Existing file on disk contains more tracks",
            ));
        }
        out
    }
}

/// The items a person or a grab named, sorted out: albums, or one release.
fn given(detail: &TitleDetail, items_given: &[i64]) -> (Vec<i64>, Option<i64>) {
    let mut albums = Vec::new();
    let mut release = None;
    for id in items_given {
        let Some(item) = detail.items.iter().find(|i| i.id == *id) else { continue };
        match item.kind.as_str() {
            "album" => albums.push(item.id),
            "release" => release = Some(item.id),
            "track" => {
                if let Some((album, owner)) = data::album_of_track(detail, item) {
                    albums.push(album.id);
                    release = Some(owner.id);
                }
            }
            _ => {}
        }
    }
    albums.sort_unstable();
    albums.dedup();
    (albums, release)
}

/// The tracks a person named for files, when there are enough of them for each file to have its
/// own. When something else is named as well, some files are to be matched within an album.
fn tracks_named(
    detail: &TitleDetail,
    items_given: &[i64],
    release: Option<i64>,
    files: usize,
) -> Option<Vec<i64>> {
    let release = release?;
    let of_release: Vec<i64> = data::tracks_of(detail, release).iter().map(|t| t.id).collect();
    (items_given.len() >= files && items_given.iter().all(|id| of_release.contains(id)))
        .then(|| items_given.to_vec())
}

#[async_trait::async_trait]
impl GroupImport for MusicImport {
    async fn identify(
        &self,
        detail: &TitleDetail,
        version: &Version,
        files: &[LocalFile],
        items_given: &[i64],
        context: GroupContext,
    ) -> Vec<Identified> {
        let settings = self.core.settings().get::<MusicSettings>();
        // The tags of every file, filled in from the names where they say nothing.
        let mut locals = Vec::with_capacity(files.len());
        let mut unreadable: HashMap<usize, String> = HashMap::new();
        for (index, file) in files.iter().enumerate() {
            let mut read = match tags::read(&self.core, &file.path).await {
                Ok(read) => read,
                Err(error) => {
                    unreadable.insert(index, format!("The tags could not be read: {error}"));
                    FileTags::default()
                }
            };
            let folder = folder_album(file);
            if !version.path.is_empty() && file.path.starts_with(&version.path) {
                // What lies in the artist's folder is the artist's, whatever the folder of the
                // album is taken to say.
                read.fill_from_name(&file.path, None);
                if read.album_artist_or_artist().trim().is_empty() {
                    read.artist = detail.title.name.clone();
                }
            } else {
                read.fill_from_name(&file.path, folder.as_ref().map(|(a, b)| (a.as_str(), b.as_str())));
            }
            if read.album.trim().is_empty() {
                let parsed = folder.map(|(_, album)| album);
                let (album, year) = match album_folder(version, &file.path) {
                    Some(name) => album_in(detail, &name, parsed),
                    None => (parsed.unwrap_or_default(), 0),
                };
                read.album = album;
                if read.year == 0 {
                    read.year = year;
                }
            }
            let disc = match i32::try_from(read.disc_number) {
                Ok(0) | Err(_) => disc_of_folder(&file.path).unwrap_or(0),
                Ok(disc) => disc,
            };
            locals.push(LocalTrack { tags: read, disc, acoustid: None });
        }
        let (albums_given, release_given) = given(detail, items_given);
        // Files a person has imported, not the list a person chooses them from: that one still
        // says what speaks against them.
        let by_hand = context.manual && !context.new_download;
        let album_said = by_hand && (!albums_given.is_empty() || release_given.is_some());
        let tracks_said =
            if album_said { tracks_named(detail, items_given, release_given, files.len()) } else { None };
        let mut candidates = identify::candidates(detail, &locals, &albums_given, release_given);
        if let Some(tracks) = &tracks_said {
            for candidate in &mut candidates {
                candidate.tracks.retain(|t| tracks.contains(&t.item.id));
            }
        }
        let tracks_with_files: HashSet<i64> = self
            .core
            .files()
            .of_version(version.id)
            .await
            .map(|all| {
                all.into_iter()
                    .filter(|f| !files.iter().any(|l| Path::new(&f.path) == l.path))
                    .flat_map(|f| f.item_ids)
                    .collect()
            })
            .unwrap_or_default();
        let present_in = |candidates: &[identify::Candidate<'_>]| -> HashMap<i64, Vec<i64>> {
            candidates
                .iter()
                .map(|c| {
                    let tracks = c.tracks.iter().map(|t| t.item.id);
                    (c.release.id, tracks.filter(|t| tracks_with_files.contains(t)).collect())
                })
                .collect()
        };
        let mut best = identify::best_release(detail, &locals, &candidates, &present_in(&candidates));
        // Fingerprints when the tags leave doubt (upstream `ShouldFingerprint`).
        if best.as_ref().is_none_or(identify::should_fingerprint)
            && settings.fingerprints(context.new_download)
            && tracks_said.is_none()
        {
            let paths: Vec<_> = files.iter().map(|f| f.path.clone()).collect();
            let found = fingerprint::lookup(&self.core, &paths).await;
            if found.iter().any(Option::is_some) {
                for (local, recordings) in locals.iter_mut().zip(found) {
                    local.acoustid = recordings.filter(|r| !r.is_empty());
                }
                // Releases that hold the recordings are compared too, unless the album was
                // named; and all of them again, since what the files are speaks against the
                // wrong ones as much as for the right one.
                let mut candidates = candidates;
                if albums_given.is_empty() && release_given.is_none() {
                    for candidate in identify::candidates_by_recording(detail, &locals) {
                        if candidates.iter().all(|c| c.release.id != candidate.release.id) {
                            candidates.push(candidate);
                        }
                    }
                }
                best = identify::best_release(detail, &locals, &candidates, &present_in(&candidates));
            }
        }
        let qualities: Vec<Option<mediarr_releases::quality::QualityModel>> = files
            .iter()
            .zip(&locals)
            .map(|(file, local)| {
                let description = if local.tags.variable_bitrate {
                    Some("MP3 VBR")
                } else {
                    Some(local.tags.codec.as_str()).filter(|c| !c.is_empty())
                };
                let quality = parse_audio_quality(
                    &file.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    description,
                    local.tags.bitrate,
                    local.tags.bit_depth,
                );
                (quality.quality.id != 0).then_some(quality)
            })
            .collect();
        let media_info = |local: &LocalTrack| (local.tags.duration > 0.0).then(|| local.tags.media_info());
        let Some(found) = best else {
            // What the files are like is known all the same: a person who names the album by hand
            // imports them with the quality shown.
            return locals
                .iter()
                .enumerate()
                .map(|(i, local)| Identified {
                    items: Err(match unreadable.get(&i) {
                        Some(reason) => reason.clone(),
                        None if album_said => {
                            "No track of the album is known; refresh the artist first".to_string()
                        }
                        None => format!("Couldn't find similar album for {}", local.tags.album.trim()),
                    }),
                    rejections: Vec::new(),
                    quality: qualities[i],
                    media_info: media_info(local),
                })
                .collect();
        };
        // Files a scan found lie where they belong, which speaks for them as well.
        let distances = if context.new_download || context.manual {
            found.mapping.mapping.iter().map(|(index, (_, d))| (*index, d.normalized())).collect()
        } else {
            identify::distances_in_library(detail, &locals, &found)
        };
        // Which album files are of is not doubted once a person has said it.
        let mut album_rejections = if album_said {
            Vec::new()
        } else {
            let distance = found.distance.with_tracks(distances.values().copied());
            self.album_rejections(detail, version, &found, &distance, files.len(), context).await
        };
        if context.new_download {
            let new: Vec<i32> = files
                .iter()
                .zip(&qualities)
                .map(|(file, found)| found.as_ref().map_or(file.quality.quality.id, |q| q.quality.id))
                .collect();
            album_rejections.extend(self.album_upgrade(detail, version, &found, &new).await);
        }
        // One file can hold several tracks, as that of a whole side does.
        let of_the_file = tracks_said.as_ref().filter(|_| files.len() == 1);
        // With the album named, one track is as near as another to a file that says nothing of
        // itself, and it could take the place of a file that is right. Tracks named for several
        // files come here all together, so which file each was named for is not known either.
        let one_track = data::tracks_of(detail, found.release_id).len() == 1;
        let guess = |distance: &identify::Distance| album_said && !one_track && !distance.points_at_track();
        let mut out = Vec::with_capacity(files.len());
        for (index, local) in locals.iter().enumerate() {
            let quality = qualities[index];
            let mut rejections = album_rejections.clone();
            let unknown =
                |reason: &str| Err(unreadable.get(&index).cloned().unwrap_or_else(|| reason.to_string()));
            let items = match (of_the_file, found.mapping.mapping.get(&index)) {
                (Some(tracks), _) => Ok(tracks.clone()),
                (None, Some((_, distance))) if guess(distance) => {
                    unknown("Neither the name nor the tags of the file say which track of the album it is")
                }
                (None, Some((track, distance))) => {
                    // CloseTrackMatchSpecification. A file found in the library that is taken for
                    // another track is deleted once that track is imported.
                    let value = distances.get(&index).copied().unwrap_or_else(|| distance.normalized());
                    if !by_hand && value > TRACK_THRESHOLD {
                        rejections.push(Rejection::permanent(
                            "trackMatchNotCloseEnough",
                            format!(
                                "Track match is not close enough: {} vs {} {}",
                                percent(value),
                                percent(TRACK_THRESHOLD),
                                distance.reasons()
                            ),
                        ));
                    }
                    Ok(vec![*track])
                }
                (None, None) => unknown("Couldn't find similar track on the album"),
            };
            out.push(Identified { items, rejections, quality, media_info: media_info(local) });
        }
        out
    }

    /// The imported files' release becomes the wanted one of its album.
    async fn accepted(&self, detail: &TitleDetail, version: &Version, items: &[i64]) {
        let mut releases: HashMap<i64, i64> = HashMap::new();
        for track in detail.items.iter().filter(|i| i.kind == "track" && items.contains(&i.id)) {
            if let Some((album, release)) = data::album_of_track(detail, track) {
                releases.insert(album.id, release.id);
            }
        }
        for (album, release) in releases {
            if data::monitored_release(detail, album, version.id).is_some_and(|r| r.id == release) {
                continue;
            }
            let change = crate::service::AlbumChange {
                release_id: Some(release),
                version_id: Some(version.id),
                ..Default::default()
            };
            if let Err(error) = self.artists.update_album(album, &change).await {
                tracing::warn!(album, release, %error, "the imported release could not become the wanted one");
            }
        }
    }

    /// Tags written as the settings say.
    async fn imported(&self, file: &MediaFile, new: bool) {
        let settings = self.core.settings().get::<MusicSettings>();
        if !settings.writes_tags(new) {
            return;
        }
        let Ok(detail) = self.core.library().get_title(file.title_id).await else { return };
        if let Err(error) = crate::retag::write_file(&self.core, &detail, file).await {
            tracing::warn!(file = %file.path, %error, "the tags of an imported file could not be written");
        }
    }

    /// `Album (2005)`, and in it `CD 02` for the second of several discs.
    fn folder_apart(&self, detail: &TitleDetail, items: &[i64]) -> Option<String> {
        let track = detail.items.iter().find(|item| items.first() == Some(&item.id))?;
        let (album, release) = data::album_of_track(detail, track)?;
        let named = |album: &Item| {
            let name = clean_folder_name(&album.name);
            match data::release_date(album) {
                Some(date) => {
                    let [with_year, _] = names_apart(&name, &date.format("%Y").to_string());
                    with_year
                }
                None => name,
            }
        };
        let mut folder = named(album);
        // A single can have the name and the year of its album.
        let is_shared = data::albums(detail).into_iter().any(|a| a.id != album.id && named(a) == folder);
        if is_shared {
            let which = data::text(&album.data, "albumType").unwrap_or_else(|| album.id.to_string());
            let [_, with_type] = names_apart(&folder, &which);
            folder = with_type;
        }
        if data::naming_media(release).len() > 1 {
            folder = format!("{folder}/CD {:02}", data::medium_of(track));
        }
        Some(folder)
    }
}

impl MusicImport {
    /// Files of another release than the one the album's files are of must not be worse
    /// than the worst of those (upstream Lidarr's `AlbumUpgradeSpecification`).
    async fn album_upgrade(
        &self,
        detail: &TitleDetail,
        version: &Version,
        found: &Match,
        new: &[i32],
    ) -> Option<Rejection> {
        let current = data::monitored_release(detail, found.album_id, version.id)?;
        if current.id == found.release_id {
            return None;
        }
        let profile_id = version.profile_id?;
        let releases = self.core.service::<mediarr_releases::service::Releases>()?;
        let profile = releases.quality_profile(profile_id).await.ok()?;
        let tracks: HashSet<i64> = data::tracks_of(detail, current.id).iter().map(|t| t.id).collect();
        let existing: Vec<i32> = self
            .core
            .files()
            .of_version(version.id)
            .await
            .ok()?
            .into_iter()
            .filter(|f| f.item_ids.iter().any(|i| tracks.contains(i)))
            .map(|f| {
                serde_json::from_value::<mediarr_releases::quality::StoredQuality>(f.quality)
                    .map(|q| q.resolve(ReleaseKind::Music).quality.id)
                    .unwrap_or(0)
            })
            .collect();
        let worst = |ids: &[i32]| ids.iter().copied().min_by(|a, b| profile.compare_qualities(*a, *b, false));
        let (old, new) = (worst(&existing)?, worst(new)?);
        (profile.compare_qualities(old, new, false) == std::cmp::Ordering::Greater)
            .then(|| Rejection::permanent("notAlbumUpgrade", "Not an upgrade for existing album file(s)"))
    }

    /// Upstream's import specifications that hold for the whole album:
    /// `CloseAlbumMatchSpecification`, `NoMissingOrUnmatchedTracksSpecification`,
    /// `ReleaseWantedSpecification` and `MoreTracksSpecification`.
    async fn album_rejections(
        &self,
        detail: &TitleDetail,
        version: &Version,
        found: &Match,
        distance: &identify::Distance,
        file_count: usize,
        context: GroupContext,
    ) -> Vec<Rejection> {
        let mut out = Vec::new();
        let value = if context.new_download {
            distance.normalized()
        } else {
            distance.normalized_excluding(&["missing_tracks", "unmatched_tracks"])
        };
        if value > ALBUM_THRESHOLD {
            out.push(Rejection::permanent(
                "albumMatchNotCloseEnough",
                format!(
                    "Album match is not close enough: {} vs {} {}",
                    percent(value),
                    percent(ALBUM_THRESHOLD),
                    distance.reasons()
                ),
            ));
        }
        if !context.new_download {
            return out;
        }
        let present: HashSet<i64> = self
            .core
            .files()
            .of_version(version.id)
            .await
            .map(|all| all.into_iter().flat_map(|f| f.item_ids).collect())
            .unwrap_or_default();
        if found.mapping.release_extra.iter().any(|t| !present.contains(t)) {
            out.push(Rejection::permanent("missingTracks", "Has missing tracks"));
        }
        if !found.mapping.local_extra.is_empty() {
            out.push(Rejection::permanent("unmatchedTracks", "Has unmatched tracks"));
        }
        let album = detail.items.iter().find(|i| i.id == found.album_id);
        let release = detail.items.iter().find(|i| i.id == found.release_id);
        if let (Some(album), Some(release)) = (album, release) {
            let monitored = release.monitored_in.contains(&version.id);
            let any_ok = data::flag(&album.data, "anyReleaseOk").unwrap_or(true);
            if !monitored && !any_ok && !context.manual {
                out.push(Rejection::permanent("releaseNotWanted", "Release not wanted"));
            }
            if let Some(wanted) =
                data::monitored_release(detail, album.id, version.id).filter(|r| r.id != release.id)
            {
                let existing =
                    data::tracks_of(detail, wanted.id).iter().filter(|t| present.contains(&t.id)).count();
                if file_count < existing {
                    out.push(Rejection::permanent(
                        "hasFewerTracks",
                        "Has fewer tracks than existing release",
                    ));
                }
            }
        }
        out
    }
}
