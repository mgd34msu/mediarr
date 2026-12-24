//! The tags of audio files (upstream Lidarr's `AudioTag` and `AudioTagService`): reading
//! them from FLAC, MP3 (ID3), M4A/MP4, Ogg Vorbis, Opus, WavPack, APE and WMA files, the
//! audio properties beside them, and writing the library's metadata into them.
//!
//! Files are opened through the filesystem gate, and of a file only read for its tags no
//! more is read than they take up. Tags are written by building the whole new file in memory
//! and putting it in place through the gate, so that safe mode keeps every file as it is.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::LazyLock;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag, TagExt, TagType};
use mediarr_core::media_info::MediaInfo;
use mediarr_core::{Core, Error, Result};
use mediarr_fs::ReadFile;
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use crate::asf;

/// What the tags and the audio properties of a file say.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileTags {
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub track_number: u32,
    pub track_total: u32,
    pub disc_number: u32,
    pub disc_total: u32,
    pub year: i32,
    /// The release date as written, `2001-05-14` or a part of it.
    pub date: String,
    pub original_date: String,
    /// ISO 3166 code of the country of the release.
    pub country: String,
    pub label: String,
    pub catalog_number: String,
    pub disambiguation: String,
    pub media_format: String,
    pub genres: Vec<String>,
    pub comment: String,
    pub recording_mbid: String,
    pub track_mbid: String,
    pub release_mbid: String,
    pub release_group_mbid: String,
    pub artist_mbid: String,
    pub album_artist_mbid: String,
    /// Seconds.
    pub duration: f64,
    /// Kilobits a second.
    pub bitrate: i32,
    /// An MP3 file whose bitrate varies, `bitrate` being the average.
    #[serde(default)]
    pub variable_bitrate: bool,
    pub sample_rate: i32,
    pub bit_depth: i32,
    pub channels: i32,
    /// The codec, in the words quality is parsed from: `FLAC`, `MP3`, `ALAC`...
    pub codec: String,
    /// The kind of file: `Flac`, `Mpeg`, `Mp4`...
    pub file_type: String,
    /// Kinds of tag the file carries: `ID3v2`, `VorbisComments`...
    pub tag_types: Vec<String>,
    /// The file carries a front cover picture.
    pub has_cover: bool,
}

static FEATURING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*(?:[\(\[]\s*)?\b(?:feat\.?|ft\.|featuring)\s+[^\)\]]*[\)\]]?\s*$")
        .expect("a fixed pattern")
});
static LEADING_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:(\d)[-.](\d{1,2})|(\d{1,3}))(?:\s*[-._)]\s*|\s+)(.*)$").expect("a fixed pattern")
});
/// A name that says the number of the track and no more, as programs that copy CDs give it: `01`,
/// `1-02`, `Track 01`, also with their word for a track in other languages.
static ONLY_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^\s*(?:(?:audio\s*)?track|titel|piste|pista|traccia|faixa|sp[åo]r|nummer|ścieżka|",
        r"трек|дорожка|トラック)?[\s.-]*(?:(\d)[-.])?(\d{1,3})\s*$"
    ))
    .expect("a fixed pattern")
});

impl FileTags {
    /// The title without the artists it features, which MusicBrainz never writes in a
    /// track's title (upstream `CleanTitle`).
    pub fn clean_title(&self) -> String {
        FEATURING.replace(&self.title, "").trim().to_string()
    }

    pub fn album_artist_or_artist(&self) -> &str {
        if self.album_artist.trim().is_empty() { &self.artist } else { &self.album_artist }
    }

    /// Fills in from the file's name what the tags do not say (upstream's
    /// `AggregateFilenameInfo` and the parsing of a track's name): `01 - Title`,
    /// `1-02 Title`, `Artist - Album - 03 - Title`, `Track 01`.
    pub fn fill_from_name(&mut self, path: &Path, folder_album: Option<(&str, &str)>) {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let stem = stem.replace('_', " ");
        let parts: Vec<&str> = stem.split(" - ").map(str::trim).filter(|p| !p.is_empty()).collect();
        let mut rest = stem.trim().to_string();
        // `Artist - Album - 03 - Title`
        if let Some(index) = parts.iter().position(|p| p.chars().all(|c| c.is_ascii_digit()) && p.len() <= 3)
            && index + 1 < parts.len()
        {
            if self.track_number == 0 {
                self.track_number = parts[index].parse().unwrap_or(0);
            }
            if index >= 1 && self.artist.is_empty() {
                self.artist = parts[0].to_string();
            }
            if index >= 2 && self.album.is_empty() {
                self.album = parts[1].to_string();
            }
            rest = parts[index + 1..].join(" - ");
        } else if let Some(found) = ONLY_NUMBER.captures(&stem) {
            let number = |group| found.get(group).and_then(|n| n.as_str().parse().ok()).unwrap_or(0);
            if self.disc_number == 0 {
                self.disc_number = number(1);
            }
            if self.track_number == 0 {
                self.track_number = number(2);
            }
        } else if let Some(found) = LEADING_NUMBER.captures(&stem) {
            match (found.get(1), found.get(2), found.get(3)) {
                (Some(disc), Some(track), _) => {
                    if self.disc_number == 0 {
                        self.disc_number = disc.as_str().parse().unwrap_or(0);
                    }
                    if self.track_number == 0 {
                        self.track_number = track.as_str().parse().unwrap_or(0);
                    }
                }
                (_, _, Some(track)) if self.track_number == 0 => {
                    self.track_number = track.as_str().parse().unwrap_or(0);
                }
                _ => {}
            }
            rest = found.get(4).map(|m| m.as_str().to_string()).unwrap_or_default();
        }
        if self.title.trim().is_empty() {
            self.title = rest.trim().to_string();
        }
        if let Some((artist, album)) = folder_album {
            if self.artist.trim().is_empty() && self.album_artist.trim().is_empty() {
                self.artist = artist.to_string();
            }
            if self.album.trim().is_empty() {
                self.album = album.to_string();
            }
        }
    }

    /// What media analysis would say of the file, from its audio properties.
    pub fn media_info(&self) -> MediaInfo {
        MediaInfo {
            schema_revision: mediarr_core::media_info::SCHEMA_REVISION,
            container: Some(self.file_type.clone()).filter(|t| !t.is_empty()),
            audio_format: Some(self.codec.clone()).filter(|c| !c.is_empty()),
            audio_codec: Some(self.codec.clone()).filter(|c| !c.is_empty()),
            audio_bitrate: (self.bitrate > 0).then(|| i64::from(self.bitrate) * 1000),
            audio_channels: (self.channels > 0).then(|| f64::from(self.channels)),
            audio_stream_count: 1,
            audio_sample_rate: (self.sample_rate > 0).then_some(self.sample_rate),
            audio_bits_per_sample: (self.bit_depth > 0).then_some(self.bit_depth),
            run_time: (self.duration > 0.0).then_some(self.duration),
            ..MediaInfo::default()
        }
    }
}

fn codec_of(file_type: FileType, bit_depth: i32) -> &'static str {
    match file_type {
        FileType::Flac => "FLAC",
        FileType::Mpeg => "MP3",
        FileType::Mp4 => {
            if bit_depth > 0 {
                "ALAC"
            } else {
                "AAC"
            }
        }
        FileType::Aac => "AAC",
        FileType::Vorbis => "OGG",
        FileType::Opus => "Opus Version 1 Audio",
        FileType::Speex => "OGG",
        FileType::WavPack => "WavPack",
        FileType::Ape => "monkey's audio",
        FileType::Wav => "WAV",
        FileType::Aiff => "PCM",
        _ => "",
    }
}

fn text_of(tag: &Tag, key: ItemKey) -> String {
    tag.get_string(key).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn year_of(date: &str) -> i32 {
    date.get(..4).and_then(|y| y.parse().ok()).filter(|y| (1000..=9999).contains(y)).unwrap_or(0)
}

/// The bitrates an MP3 frame can have, in kilobits a second.
const MP3_BITRATES: [i32; 18] =
    [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 192, 224, 256, 320];

/// Whether the encoder of an MP3 file wrote into its first frame that the bitrate varies (`Xing`
/// or `VBRI`) or that it does not (`Info`); nothing when it wrote neither.
fn mp3_bitrate_varies<R: Read + Seek>(file: &mut R) -> std::io::Result<Option<bool>> {
    // The frames begin after the ID3v2 tags.
    let mut start = 0;
    loop {
        let mut head = [0u8; 10];
        file.seek(SeekFrom::Start(start))?;
        if file.read_exact(&mut head).is_err() || !head.starts_with(b"ID3") {
            break;
        }
        let size = head[6..].iter().fold(0u64, |size, byte| size << 7 | u64::from(byte & 0x7f));
        let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
        start += 10 + size + footer;
    }
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(64 * 1024).read_to_end(&mut bytes)?;
    let marked = |at: usize, marker: &[u8]| bytes.get(at..at + 4) == Some(marker);
    for (at, header) in bytes.windows(4).enumerate() {
        // A frame of layer III with a valid version, bitrate and sample rate.
        if header[0] != 0xff
            || header[1] & 0xe6 != 0xe2
            || header[1] & 0x18 == 0x08
            || header[2] & 0xf0 == 0xf0
            || header[2] & 0x0c == 0x0c
        {
            continue;
        }
        // The marker of LAME and others comes after the side information, whose length depends
        // on the version and the number of channels, that of Fraunhofer's encoder in a fixed
        // place.
        let (mpeg1, mono) = (header[1] & 0x18 == 0x18, header[3] & 0xc0 == 0xc0);
        let side = match (mpeg1, mono) {
            (true, false) => 32,
            (false, true) => 9,
            _ => 17,
        };
        let after = at + 4 + side;
        if marked(after, b"Xing") || marked(at + 36, b"VBRI") {
            return Ok(Some(true));
        }
        if marked(after, b"Info") {
            return Ok(Some(false));
        }
    }
    Ok(None)
}

/// Reads the tags of an audio file in memory.
pub fn read_bytes(bytes: Vec<u8>) -> std::result::Result<FileTags, String> {
    read_from(Cursor::new(bytes))
}

fn read_from<R: Read + Seek>(mut file: R) -> std::result::Result<FileTags, String> {
    let failed = |e: std::io::Error| format!("the file could not be read: {e}");
    let mut start = [0; 16];
    let is_asf = file.read_exact(&mut start).is_ok() && asf::is_asf(&start);
    file.rewind().map_err(failed)?;
    if is_asf {
        return asf::read(&mut file);
    }
    let probe = Probe::new(&mut file)
        .options(ParseOptions::new())
        .guess_file_type()
        .map_err(|e| format!("the file could not be read: {e}"))?;
    let tagged = probe.read().map_err(|e| format!("the file could not be read: {e}"))?;
    let mut out = tags_of(&tagged);
    if tagged.file_type() == FileType::Mpeg {
        match mp3_bitrate_varies(&mut file).map_err(|e| format!("the file could not be read: {e}"))? {
            Some(true) => out.variable_bitrate = true,
            // The average of a short file is a little off, since it counts the frame with the
            // marker too.
            Some(false) if out.bitrate > 0 => {
                let nearest = MP3_BITRATES.into_iter().min_by_key(|rate| (rate - out.bitrate).abs());
                out.bitrate = nearest.unwrap_or(out.bitrate);
            }
            _ => {}
        }
    }
    Ok(out)
}

fn tags_of(tagged: &TaggedFile) -> FileTags {
    let properties = tagged.properties();
    let bit_depth = properties.bit_depth().map(i32::from).unwrap_or(0);
    let mut out = FileTags {
        duration: properties.duration().as_secs_f64(),
        bitrate: properties.audio_bitrate().and_then(|b| i32::try_from(b).ok()).unwrap_or(0),
        sample_rate: properties.sample_rate().and_then(|b| i32::try_from(b).ok()).unwrap_or(0),
        bit_depth,
        channels: properties.channels().map(i32::from).unwrap_or(0),
        codec: codec_of(tagged.file_type(), bit_depth).to_string(),
        file_type: format!("{:?}", tagged.file_type()),
        tag_types: tagged.tags().iter().map(|t| format!("{:?}", t.tag_type())).collect(),
        has_cover: tagged.tags().iter().any(|t| {
            t.pictures().iter().any(|p| matches!(p.pic_type(), PictureType::CoverFront | PictureType::Other))
        }),
        ..FileTags::default()
    };
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else { return out };
    out.title = tag.title().map(|t| t.trim().to_string()).unwrap_or_default();
    out.artist = tag.artist().map(|t| t.trim().to_string()).unwrap_or_default();
    out.album = tag.album().map(|t| t.trim().to_string()).unwrap_or_default();
    out.album_artist = text_of(tag, ItemKey::AlbumArtist);
    out.track_number = tag.track().unwrap_or(0);
    out.track_total = tag.track_total().unwrap_or(0);
    out.disc_number = tag.disk().unwrap_or(0);
    out.disc_total = tag.disk_total().unwrap_or(0);
    out.date = [ItemKey::ReleaseDate, ItemKey::RecordingDate, ItemKey::Year]
        .into_iter()
        .map(|k| text_of(tag, k))
        .find(|d| !d.is_empty())
        .unwrap_or_default();
    out.original_date = text_of(tag, ItemKey::OriginalReleaseDate);
    out.year = year_of(&out.date);
    out.country = text_of(tag, ItemKey::ReleaseCountry);
    out.label = text_of(tag, ItemKey::Label);
    // ID3 has one frame for both, which is read back as the publisher.
    if out.label.is_empty() && tag.tag_type() == TagType::Id3v2 {
        out.label = text_of(tag, ItemKey::Publisher);
    }
    out.catalog_number = text_of(tag, ItemKey::CatalogNumber);
    out.media_format = text_of(tag, ItemKey::OriginalMediaType);
    out.comment = tag.comment().map(|t| t.trim().to_string()).unwrap_or_default();
    out.genres = tag.genre().map(|g| vec![g.trim().to_string()]).unwrap_or_default();
    out.recording_mbid = text_of(tag, ItemKey::MusicBrainzRecordingId);
    out.track_mbid = text_of(tag, ItemKey::MusicBrainzTrackId);
    out.release_mbid = text_of(tag, ItemKey::MusicBrainzReleaseId);
    out.release_group_mbid = text_of(tag, ItemKey::MusicBrainzReleaseGroupId);
    out.artist_mbid = text_of(tag, ItemKey::MusicBrainzArtistId);
    out.album_artist_mbid = text_of(tag, ItemKey::MusicBrainzReleaseArtistId);
    out
}

/// How much of a file is read at once. The tag library asks for a few bytes at a time.
const READ_AHEAD: usize = 16 * 1024;

/// A file opened through the filesystem gate, read the way the tag library reads: blocking,
/// and from wherever it asks. Only for a thread that may block.
struct GateFile {
    file: ReadFile,
    runtime: Handle,
    /// Where the next byte asked for is.
    at: u64,
    /// The bytes last read, and where in the file they begin.
    read: Vec<u8>,
    start: u64,
}

impl Read for GateFile {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let held = self.at.checked_sub(self.start).and_then(|n| usize::try_from(n).ok());
        let held = match held.filter(|n| *n < self.read.len()) {
            Some(offset) => offset,
            None => {
                self.read.resize(into.len().max(READ_AHEAD), 0);
                let came = self.runtime.block_on(async {
                    self.file.seek(SeekFrom::Start(self.at)).await?;
                    self.file.read(&mut self.read).await
                });
                self.start = self.at;
                self.read.truncate(*came.as_ref().unwrap_or(&0));
                came?;
                0
            }
        };
        let count = into.len().min(self.read.len() - held);
        into[..count].copy_from_slice(&self.read[held..held + count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for GateFile {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.runtime.block_on(self.file.metadata())?.len().checked_add_signed(by),
        };
        self.at = at.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

/// Reads of tags under way at once. Each holds a blocking thread while it waits for another
/// one to read the file, so there must never be as many as there are threads.
static READS: Semaphore = Semaphore::const_new(8);

/// Reads the tags of an audio file through the filesystem gate.
pub async fn read(core: &Core, path: &Path) -> Result<FileTags> {
    let _turn = READS.acquire().await;
    let file = core.fs().open(path).await?;
    let file = GateFile { file, runtime: Handle::current(), at: 0, read: Vec::new(), start: 0 };
    tokio::task::spawn_blocking(move || read_from(file))
        .await
        .map_err(|e| Error::Internal(format!("the tags could not be read: {e}")))?
        .map_err(Error::invalid)
}

/// The tags the library writes into a file (upstream `AudioTag` built from a track).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TagValues {
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub track_number: u32,
    pub track_total: u32,
    pub disc_number: u32,
    pub disc_total: u32,
    pub date: String,
    pub original_date: String,
    pub year: i32,
    pub country: String,
    pub label: String,
    pub catalog_number: String,
    pub media_format: String,
    pub genres: Vec<String>,
    pub recording_mbid: String,
    pub track_mbid: String,
    pub release_mbid: String,
    pub release_group_mbid: String,
    pub artist_mbid: String,
    pub album_artist_mbid: String,
    pub release_type: String,
}

/// One difference between what a file's tags say and what the library would write.
pub type TagDifference = mediarr_core::announce::TagChange;

fn number_text(n: u32) -> String {
    if n == 0 { String::new() } else { n.to_string() }
}

/// What would change in a file's tags (upstream `AudioTag.Diff`).
pub fn differences(current: &FileTags, wanted: &TagValues) -> Vec<TagDifference> {
    let pairs: Vec<(&str, String, String)> = vec![
        ("Title", current.title.clone(), wanted.title.clone()),
        ("Artist", current.artist.clone(), wanted.artist.clone()),
        ("Album Artist", current.album_artist.clone(), wanted.album_artist.clone()),
        ("Album", current.album.clone(), wanted.album.clone()),
        ("Track Number", number_text(current.track_number), number_text(wanted.track_number)),
        ("Track Count", number_text(current.track_total), number_text(wanted.track_total)),
        ("Disc Number", number_text(current.disc_number), number_text(wanted.disc_number)),
        ("Disc Count", number_text(current.disc_total), number_text(wanted.disc_total)),
        ("Date", current.date.clone(), wanted.date.clone()),
        ("Original Date", current.original_date.clone(), wanted.original_date.clone()),
        ("Country", current.country.clone(), wanted.country.clone()),
        ("Label", current.label.clone(), wanted.label.clone()),
        ("Catalog Number", current.catalog_number.clone(), wanted.catalog_number.clone()),
        ("Media", current.media_format.clone(), wanted.media_format.clone()),
        ("Genres", current.genres.join("; "), wanted.genres.join("; ")),
        ("MusicBrainz Recording Id", current.recording_mbid.clone(), wanted.recording_mbid.clone()),
        ("MusicBrainz Track Id", current.track_mbid.clone(), wanted.track_mbid.clone()),
        ("MusicBrainz Release Id", current.release_mbid.clone(), wanted.release_mbid.clone()),
        (
            "MusicBrainz Release Group Id",
            current.release_group_mbid.clone(),
            wanted.release_group_mbid.clone(),
        ),
        ("MusicBrainz Artist Id", current.artist_mbid.clone(), wanted.artist_mbid.clone()),
        ("MusicBrainz Album Artist Id", current.album_artist_mbid.clone(), wanted.album_artist_mbid.clone()),
    ];
    pairs
        .into_iter()
        .filter(|(_, old, new)| old.trim() != new.trim())
        .map(|(field, old, new)| TagDifference { field: field.to_string(), old, new })
        .collect()
}

fn set_text(tag: &mut Tag, key: ItemKey, value: &str) {
    if value.trim().is_empty() {
        tag.remove_key(key);
    } else {
        tag.insert_text(key, value.trim().to_string());
    }
}

/// The file in memory with `wanted` written into its tags; with `scrub`, the tags it
/// carried before are dropped first (upstream's `ScrubAudioTags`); with `cover`, that
/// picture becomes its front cover (upstream's `EmbedCoverArt`).
pub fn write_bytes(
    bytes: Vec<u8>,
    wanted: &TagValues,
    scrub: bool,
    cover: Option<Vec<u8>>,
) -> std::result::Result<Vec<u8>, String> {
    if asf::is_asf(&bytes) {
        return asf::write(&bytes, wanted, scrub, cover);
    }
    let probe = Probe::new(Cursor::new(bytes.clone()))
        .options(ParseOptions::new())
        .guess_file_type()
        .map_err(|e| format!("the file could not be read: {e}"))?;
    let mut tagged = probe.read().map_err(|e| format!("the file could not be read: {e}"))?;
    let primary = tagged.primary_tag_type();
    let mut cursor = Cursor::new(bytes);
    if scrub {
        for tag_type in tagged.tags().iter().map(|t| t.tag_type()).collect::<Vec<_>>() {
            tag_type
                .remove_from(&mut cursor, WriteOptions::default())
                .map_err(|e| format!("the old tags could not be removed: {e}"))?;
            cursor.set_position(0);
        }
        tagged.clear();
    }
    let mut tag = tagged.tag(primary).cloned().unwrap_or_else(|| Tag::new(primary));
    tag.set_title(wanted.title.clone());
    tag.set_artist(wanted.artist.clone());
    tag.set_album(wanted.album.clone());
    set_text(&mut tag, ItemKey::AlbumArtist, &wanted.album_artist);
    if wanted.track_number > 0 {
        tag.set_track(wanted.track_number);
    }
    if wanted.track_total > 0 {
        tag.set_track_total(wanted.track_total);
    }
    if wanted.disc_number > 0 {
        tag.set_disk(wanted.disc_number);
    }
    if wanted.disc_total > 0 {
        tag.set_disk_total(wanted.disc_total);
    }
    set_text(&mut tag, ItemKey::RecordingDate, &wanted.date);
    set_text(&mut tag, ItemKey::ReleaseDate, &wanted.date);
    set_text(&mut tag, ItemKey::Year, &if wanted.year > 0 { wanted.year.to_string() } else { String::new() });
    set_text(&mut tag, ItemKey::OriginalReleaseDate, &wanted.original_date);
    set_text(&mut tag, ItemKey::ReleaseCountry, &wanted.country);
    // The publisher read from ID3 is the frame the label goes into: it would be written back
    // over the label, or stay when there is none.
    if tag.tag_type() == TagType::Id3v2 {
        tag.remove_key(ItemKey::Publisher);
    }
    set_text(&mut tag, ItemKey::Label, &wanted.label);
    set_text(&mut tag, ItemKey::CatalogNumber, &wanted.catalog_number);
    set_text(&mut tag, ItemKey::OriginalMediaType, &wanted.media_format);
    set_text(&mut tag, ItemKey::Genre, &wanted.genres.join("; "));
    set_text(&mut tag, ItemKey::MusicBrainzRecordingId, &wanted.recording_mbid);
    set_text(&mut tag, ItemKey::MusicBrainzTrackId, &wanted.track_mbid);
    set_text(&mut tag, ItemKey::MusicBrainzReleaseId, &wanted.release_mbid);
    set_text(&mut tag, ItemKey::MusicBrainzReleaseGroupId, &wanted.release_group_mbid);
    set_text(&mut tag, ItemKey::MusicBrainzArtistId, &wanted.artist_mbid);
    set_text(&mut tag, ItemKey::MusicBrainzReleaseArtistId, &wanted.album_artist_mbid);
    set_text(&mut tag, ItemKey::MusicBrainzReleaseType, &wanted.release_type);
    if let Some(cover) = cover {
        let mut picture = Picture::from_reader(&mut Cursor::new(cover))
            .map_err(|e| format!("the cover is not a picture a tag can hold: {e}"))?;
        picture.set_pic_type(PictureType::CoverFront);
        tag.remove_picture_type(PictureType::CoverFront);
        tag.push_picture(picture);
    }
    cursor.set_position(0);
    tag.save_to(&mut cursor, WriteOptions::default())
        .map_err(|e| format!("the tags could not be written: {e}"))?;
    Ok(cursor.into_inner())
}

/// Writes tags into a file through the filesystem gate: the new file is built in memory and
/// put in place at once.
pub async fn write(
    core: &Core,
    path: &Path,
    wanted: &TagValues,
    scrub: bool,
    cover: Option<Vec<u8>>,
) -> Result<()> {
    core.events().allow_change()?;
    let bytes = core.fs().read(path).await?;
    let wanted = wanted.clone();
    let written = tokio::task::spawn_blocking(move || write_bytes(bytes, &wanted, scrub, cover))
        .await
        .map_err(|e| Error::Internal(format!("the tags could not be written: {e}")))?
        .map_err(Error::invalid)?;
    core.fs().write_atomic(path, written).await?;
    Ok(())
}
