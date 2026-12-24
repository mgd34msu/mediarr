//! The tags of WMA files, which lie in the header of ASF, Microsoft's container (upstream
//! reads and writes them through TagLib; the tag library used here knows no ASF).
//!
//! A header is a list of objects, each named by a GUID and a size. The names of the tags are
//! those TagLib and MusicBrainz Picard use. What follows the header holds the audio and is
//! never changed.

use std::io::{Cursor, Read};

use lofty::picture::Picture;

use crate::tags::{FileTags, TagValues};

type Guid = [u8; 16];

/// The GUIDs of the objects ASF itself defines share their last eight or ten bytes.
const fn guid(first: [u8; 8], last: [u8; 8]) -> Guid {
    let mut out = [0; 16];
    let mut at = 0;
    while at < 8 {
        out[at] = first[at];
        out[at + 8] = last[at];
        at += 1;
    }
    out
}

const OF_HEADER: [u8; 8] = [0xa6, 0xd9, 0x00, 0xaa, 0x00, 0x62, 0xce, 0x6c];
const OF_PROPERTIES: [u8; 8] = [0x8e, 0xe4, 0x00, 0xc0, 0x0c, 0x20, 0x53, 0x65];
const OF_EXTENSION: [u8; 8] = [0x8e, 0xe3, 0x00, 0xc0, 0x0c, 0x20, 0x53, 0x65];
const OF_STREAM: [u8; 8] = [0x8e, 0xe6, 0x00, 0xc0, 0x0c, 0x20, 0x53, 0x65];

const HEADER: Guid = guid([0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11], OF_HEADER);
const DATA: Guid = guid([0x36, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11], OF_HEADER);
const CONTENT_DESCRIPTION: Guid = guid([0x33, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11], OF_HEADER);
const FILE_PROPERTIES: Guid = guid([0xa1, 0xdc, 0xab, 0x8c, 0x47, 0xa9, 0xcf, 0x11], OF_PROPERTIES);
const HEADER_EXTENSION: Guid = guid([0xb5, 0x03, 0xbf, 0x5f, 0x2e, 0xa9, 0xcf, 0x11], OF_EXTENSION);
const STREAM_PROPERTIES: Guid = guid([0x91, 0x07, 0xdc, 0xb7, 0xb7, 0xa9, 0xcf, 0x11], OF_STREAM);
/// The reserved field every header extension begins with.
const EXTENSION_RESERVED: Guid = guid([0x11, 0xd2, 0xd3, 0xab, 0xba, 0xa9, 0xcf, 0x11], OF_STREAM);
const AUDIO_STREAM: Guid =
    guid([0x40, 0x9e, 0x69, 0xf8, 0x4d, 0x5b, 0xcf, 0x11], [0xa8, 0xfd, 0x00, 0x80, 0x5f, 0x5c, 0x44, 0x2b]);
const EXTENDED_DESCRIPTION: Guid =
    guid([0x40, 0xa4, 0xd0, 0xd2, 0x07, 0xe3, 0xd2, 0x11], [0x97, 0xf0, 0x00, 0xa0, 0xc9, 0x5e, 0xa8, 0x50]);
const METADATA: Guid =
    guid([0xea, 0xcb, 0xf8, 0xc5, 0xaf, 0x5b, 0x77, 0x48], [0x84, 0x67, 0xaa, 0x8c, 0x44, 0xfa, 0x4c, 0xca]);
const METADATA_LIBRARY: Guid =
    guid([0x94, 0x1c, 0x23, 0x44, 0x98, 0x94, 0xd1, 0x49], [0xa1, 0x41, 0x1d, 0x13, 0x4e, 0x45, 0x70, 0x54]);

/// The bytes of the header object before the objects in it.
const HEADER_START: u64 = 30;
/// More than this is no header: pictures are the only large things in one.
const MAX_HEADER: u64 = 64 << 20;

/// The kinds of value an attribute has.
const TEXT: u16 = 0;
const BYTES: u16 = 1;

const PICTURE: &str = "WM/Picture";
const FRONT_COVER: u8 = 3;

/// What players need to play a file rightly, kept when the tags are taken out.
const TECHNICAL: [&str; 4] = ["DeviceConformanceTemplate", "IsVBR", "WMFSDKNeeded", "WMFSDKVersion"];

fn damaged() -> String {
    "the file could not be read: its ASF header is damaged".to_string()
}

/// Whether a file beginning with these bytes is ASF.
pub(crate) fn is_asf(start: &[u8]) -> bool {
    start.starts_with(&HEADER)
}

/// Bytes taken apart from the front.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2)?.try_into().ok().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.take(8)?.try_into().ok().map(u64::from_le_bytes)
    }

    fn guid(&mut self) -> Option<Guid> {
        self.take(16)?.try_into().ok()
    }
}

struct Object {
    id: Guid,
    body: Vec<u8>,
}

/// The objects that lie one after another in `bytes`, which they fill exactly.
fn objects(bytes: &[u8]) -> Option<Vec<Object>> {
    let mut fields = Fields(bytes);
    let mut out = Vec::new();
    while !fields.0.is_empty() {
        let id = fields.guid()?;
        let size = usize::try_from(fields.u64()?).ok()?.checked_sub(24)?;
        out.push(Object { id, body: fields.take(size)?.to_vec() });
    }
    Some(out)
}

fn put_object(out: &mut Vec<u8>, id: &Guid, body: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(body.len() as u64 + 24).to_le_bytes());
    out.extend_from_slice(body);
}

/// A text as ASF stores it: UTF-16, ended by a zero.
fn encoded(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn decoded(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// A named value: of the extended content description, or of one of the two metadata
/// objects of the header extension, which also say what stream it is about.
struct Attribute {
    language: u16,
    stream: u16,
    name: String,
    kind: u16,
    value: Vec<u8>,
}

impl Attribute {
    fn new(name: &str, kind: u16, value: Vec<u8>) -> Self {
        Self { language: 0, stream: 0, name: name.to_string(), kind, value }
    }

    /// The value as a text, also when it is a number.
    fn text(&self) -> String {
        let text = match (self.kind, self.value.as_slice()) {
            (TEXT, value) => decoded(value),
            (BYTES, _) => String::new(),
            (_, &[a, b]) => u16::from_le_bytes([a, b]).to_string(),
            (_, &[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]).to_string(),
            (_, value) => value.try_into().map(u64::from_le_bytes).map(|n| n.to_string()).unwrap_or_default(),
        };
        text.trim().to_string()
    }

    /// What a picture is of: the first byte of its value.
    fn picture_type(&self) -> Option<u8> {
        (self.name == PICTURE).then(|| self.value.first().copied()).flatten()
    }
}

/// The attributes of an extended content description.
fn described(body: &[u8]) -> Option<Vec<Attribute>> {
    let mut fields = Fields(body);
    (0..fields.u16()?)
        .map(|_| {
            let name_length = fields.u16()?;
            let name = decoded(fields.take(name_length.into())?);
            let kind = fields.u16()?;
            let length = fields.u16()?;
            let value = fields.take(length.into())?.to_vec();
            Some(Attribute { language: 0, stream: 0, name, kind, value })
        })
        .collect()
}

fn description_of(attributes: &[Attribute]) -> Option<Vec<u8>> {
    let mut out = u16::try_from(attributes.len()).ok()?.to_le_bytes().to_vec();
    for attribute in attributes {
        let name = encoded(&attribute.name);
        out.extend_from_slice(&u16::try_from(name.len()).ok()?.to_le_bytes());
        out.extend_from_slice(&name);
        out.extend_from_slice(&attribute.kind.to_le_bytes());
        out.extend_from_slice(&u16::try_from(attribute.value.len()).ok()?.to_le_bytes());
        out.extend_from_slice(&attribute.value);
    }
    Some(out)
}

/// The records of a metadata or metadata library object.
fn records(body: &[u8]) -> Option<Vec<Attribute>> {
    let mut fields = Fields(body);
    (0..fields.u16()?)
        .map(|_| {
            let language = fields.u16()?;
            let stream = fields.u16()?;
            let name_length = fields.u16()?;
            let kind = fields.u16()?;
            let length = usize::try_from(fields.u32()?).ok()?;
            let name = decoded(fields.take(name_length.into())?);
            let value = fields.take(length)?.to_vec();
            Some(Attribute { language, stream, name, kind, value })
        })
        .collect()
}

fn records_of(attributes: &[Attribute]) -> Option<Vec<u8>> {
    let mut out = u16::try_from(attributes.len()).ok()?.to_le_bytes().to_vec();
    for attribute in attributes {
        let name = encoded(&attribute.name);
        out.extend_from_slice(&attribute.language.to_le_bytes());
        out.extend_from_slice(&attribute.stream.to_le_bytes());
        out.extend_from_slice(&u16::try_from(name.len()).ok()?.to_le_bytes());
        out.extend_from_slice(&attribute.kind.to_le_bytes());
        out.extend_from_slice(&u32::try_from(attribute.value.len()).ok()?.to_le_bytes());
        out.extend_from_slice(&name);
        out.extend_from_slice(&attribute.value);
    }
    Some(out)
}

/// The objects inside a header extension.
fn extension_objects(body: &[u8]) -> Option<Vec<Object>> {
    let mut fields = Fields(body);
    fields.guid()?;
    fields.u16()?;
    let length = usize::try_from(fields.u32()?).ok()?;
    objects(fields.take(length)?)
}

/// The title, author, copyright, description and rating of a content description.
fn content_description(body: &[u8]) -> Option<[String; 5]> {
    let mut fields = Fields(body);
    let mut lengths = [0; 5];
    for length in &mut lengths {
        *length = fields.u16()?;
    }
    let mut out: [String; 5] = Default::default();
    for (text, length) in out.iter_mut().zip(lengths) {
        *text = decoded(fields.take(length.into())?);
    }
    Some(out)
}

struct Header {
    /// The bytes the header takes in the file.
    length: u64,
    objects: Vec<Object>,
}

impl Header {
    fn read<R: Read>(file: &mut R) -> Result<Self, String> {
        let failed = |e: std::io::Error| format!("the file could not be read: {e}");
        let mut start = [0; HEADER_START as usize];
        file.read_exact(&mut start).map_err(failed)?;
        let mut fields = Fields(&start);
        if fields.guid() != Some(HEADER) {
            return Err(damaged());
        }
        let length = fields.u64().filter(|n| (HEADER_START..=MAX_HEADER).contains(n)).ok_or_else(damaged)?;
        let mut body = Vec::new();
        file.take(length - HEADER_START).read_to_end(&mut body).map_err(failed)?;
        if body.len() as u64 != length - HEADER_START {
            return Err(damaged());
        }
        let objects = objects(&body).ok_or_else(damaged)?;
        Ok(Self { length, objects })
    }

    /// The content description, empty when there is none.
    fn content(&self) -> Result<[String; 5], String> {
        match self.objects.iter().find(|o| o.id == CONTENT_DESCRIPTION) {
            Some(object) => content_description(&object.body).ok_or_else(damaged),
            None => Ok(Default::default()),
        }
    }

    /// Every attribute about the whole file.
    fn attributes(&self) -> Result<Vec<Attribute>, String> {
        let mut out = Vec::new();
        for object in &self.objects {
            if object.id == EXTENDED_DESCRIPTION {
                out.extend(described(&object.body).ok_or_else(damaged)?);
            } else if object.id == HEADER_EXTENSION {
                for inner in extension_objects(&object.body).ok_or_else(damaged)? {
                    if inner.id == METADATA || inner.id == METADATA_LIBRARY {
                        out.extend(records(&inner.body).ok_or_else(damaged)?);
                    }
                }
            }
        }
        out.retain(|a| a.stream == 0);
        Ok(out)
    }

    /// What the file and stream properties say of the audio.
    fn properties(&self, into: &mut FileTags) {
        for object in &self.objects {
            let mut fields = Fields(&object.body);
            if object.id == FILE_PROPERTIES {
                // After the file's id, size, date and number of packets: the length in units
                // of 100 nanoseconds, the time to send it, and the silence before it in
                // milliseconds.
                let Some(_) = fields.take(40) else { continue };
                if let (Some(length), Some(_), Some(before)) = (fields.u64(), fields.u64(), fields.u64()) {
                    into.duration = (length as f64 / 1e7 - before as f64 / 1e3).max(0.0);
                }
            } else if object.id == STREAM_PROPERTIES && fields.guid() == Some(AUDIO_STREAM) {
                // The description of the sound follows the fixed fields of the stream.
                let Some(_) = fields.take(38) else { continue };
                if let (Some(codec), Some(channels), Some(rate), Some(bytes), Some(_), Some(depth)) =
                    (fields.u16(), fields.u16(), fields.u32(), fields.u32(), fields.u16(), fields.u16())
                {
                    into.channels = channels.into();
                    into.sample_rate = i32::try_from(rate).unwrap_or(0);
                    into.bitrate = i32::try_from((u64::from(bytes) * 8 + 500) / 1000).unwrap_or(0);
                    // Only the lossless codec keeps the samples' size.
                    into.bit_depth = if codec == 0x163 { depth.into() } else { 0 };
                }
            }
        }
    }
}

/// `3` or `3/12`.
fn numbers(text: &str) -> (u32, u32) {
    let (number, total) = text.split_once('/').unwrap_or((text, ""));
    (number.trim().parse().unwrap_or(0), total.trim().parse().unwrap_or(0))
}

/// Reads the tags and audio properties of an ASF file.
pub(crate) fn read<R: Read>(file: &mut R) -> Result<FileTags, String> {
    let header = Header::read(file)?;
    let [title, author, _, description, _] = header.content()?;
    let attributes = header.attributes()?;
    let value = |name: &str| {
        attributes.iter().filter(|a| a.name == name).map(Attribute::text).find(|t| !t.is_empty())
    };
    let first = |names: &[&str]| names.iter().find_map(|name| value(name)).unwrap_or_default();
    let number = |names: &[&str]| names.iter().find_map(|name| value(name)?.parse().ok()).unwrap_or(0);
    let or_else = |text: String, name: &str| {
        let text = text.trim().to_string();
        if text.is_empty() { first(&[name]) } else { text }
    };

    let (mut track_number, track_of) = numbers(&first(&["WM/TrackNumber"]));
    if track_number == 0 {
        // An older field, counted from 0.
        track_number =
            value("WM/Track").and_then(|t| t.parse::<u32>().ok()).map_or(0, |n| n.saturating_add(1));
    }
    let (disc_number, disc_of) = numbers(&first(&["WM/PartOfSet"]));
    let date = first(&["WM/Year"]);
    let mut out = FileTags {
        title: or_else(title, "Title"),
        artist: or_else(author, "Author"),
        album_artist: first(&["WM/AlbumArtist"]),
        album: first(&["WM/AlbumTitle"]),
        track_number,
        track_total: Some(number(&["TrackTotal", "TotalTracks"])).filter(|n| *n > 0).unwrap_or(track_of),
        disc_number,
        disc_total: Some(disc_of).filter(|n| *n > 0).unwrap_or_else(|| number(&["DiscTotal", "TotalDiscs"])),
        original_date: first(&["WM/OriginalReleaseTime", "WM/OriginalReleaseYear"]),
        date,
        country: first(&["MusicBrainz/Album Release Country"]),
        label: first(&["WM/Publisher"]),
        catalog_number: first(&["WM/CatalogNo"]),
        media_format: first(&["WM/Media"]),
        genres: attributes
            .iter()
            .filter(|a| a.name == "WM/Genre")
            .map(Attribute::text)
            .filter(|t| !t.is_empty())
            .collect(),
        comment: or_else(description, "Description"),
        // MusicBrainz's "track id" of a tag is the recording.
        recording_mbid: first(&["MusicBrainz/Track Id"]),
        track_mbid: first(&["MusicBrainz/Release Track Id"]),
        release_mbid: first(&["MusicBrainz/Album Id"]),
        release_group_mbid: first(&["MusicBrainz/Release Group Id"]),
        artist_mbid: first(&["MusicBrainz/Artist Id"]),
        album_artist_mbid: first(&["MusicBrainz/Album Artist Id"]),
        codec: "WMA".to_string(),
        file_type: "Asf".to_string(),
        has_cover: attributes.iter().any(|a| matches!(a.picture_type(), Some(FRONT_COVER | 0))),
        ..FileTags::default()
    };
    if !attributes.is_empty() || !out.title.is_empty() || !out.artist.is_empty() {
        out.tag_types = vec!["Asf".to_string()];
    }
    out.year =
        out.date.get(..4).and_then(|y| y.parse().ok()).filter(|y| (1000..=9999).contains(y)).unwrap_or(0);
    header.properties(&mut out);
    Ok(out)
}

/// The front cover as the value of a picture attribute.
fn cover_value(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let unfit = |why: String| format!("the cover is not a picture a tag can hold: {why}");
    let picture = Picture::from_reader(&mut Cursor::new(bytes)).map_err(|e| unfit(e.to_string()))?;
    let length = u32::try_from(picture.data().len()).map_err(|e| unfit(e.to_string()))?;
    let mut out = vec![FRONT_COVER];
    out.extend_from_slice(&length.to_le_bytes());
    out.extend(encoded(picture.mime_type().map_or("image/jpeg", |m| m.as_str())));
    out.extend(encoded(""));
    out.extend_from_slice(picture.data());
    Ok(out)
}

/// What is written in place of the tags a file has.
struct Change {
    /// Drop every tag the file had.
    scrub: bool,
    /// A front cover is among what is written.
    new_cover: bool,
    /// The names whose old values go.
    replaced: Vec<&'static str>,
    /// What goes into the extended content description.
    described: Vec<Attribute>,
    /// What is too large for it and goes into the metadata library.
    large: Vec<Attribute>,
}

impl Change {
    fn keeps(&self, attribute: &Attribute) -> bool {
        if attribute.stream != 0 {
            return true;
        }
        if self.scrub {
            return TECHNICAL.contains(&attribute.name.as_str());
        }
        if self.new_cover && attribute.picture_type() == Some(FRONT_COVER) {
            return false;
        }
        !self.replaced.contains(&attribute.name.as_str())
    }

    fn add(&mut self, attribute: Attribute) {
        if u16::try_from(attribute.value.len()).is_ok() {
            self.described.push(attribute);
        } else {
            self.large.push(attribute);
        }
    }

    /// Puts a text in the place of what the file had; an empty one only takes that away.
    fn set(&mut self, name: &'static str, value: &str) {
        self.replaced.push(name);
        if !value.trim().is_empty() {
            self.add(Attribute::new(name, TEXT, encoded(value.trim())));
        }
    }

    fn new(current: &FileTags, wanted: &TagValues, scrub: bool, cover: Option<Vec<u8>>) -> Self {
        let mut change = Self {
            scrub,
            new_cover: false,
            replaced: vec!["Title", "Author"],
            described: Vec::new(),
            large: Vec::new(),
        };
        change.set("WM/AlbumTitle", &wanted.album);
        change.set("WM/AlbumArtist", &wanted.album_artist);
        // A number the library does not know leaves the file's as it is.
        if wanted.track_number > 0 {
            change.replaced.push("WM/Track");
            change.set("WM/TrackNumber", &wanted.track_number.to_string());
        }
        if wanted.track_total > 0 {
            change.replaced.push("TotalTracks");
            change.set("TrackTotal", &wanted.track_total.to_string());
        }
        if wanted.disc_number > 0 {
            change.replaced.extend(["DiscTotal", "TotalDiscs"]);
            let total = if wanted.disc_total > 0 { wanted.disc_total } else { current.disc_total };
            let part = match total {
                0 => wanted.disc_number.to_string(),
                _ => format!("{}/{total}", wanted.disc_number),
            };
            change.set("WM/PartOfSet", &part);
        }
        change.set("WM/Year", &wanted.date);
        change.set("WM/OriginalReleaseTime", &wanted.original_date);
        change.set("WM/OriginalReleaseYear", wanted.original_date.get(..4).unwrap_or_default());
        change.set("MusicBrainz/Album Release Country", &wanted.country);
        change.set("WM/Publisher", &wanted.label);
        change.set("WM/CatalogNo", &wanted.catalog_number);
        change.set("WM/Media", &wanted.media_format);
        change.set("WM/Genre", &wanted.genres.join("; "));
        change.set("MusicBrainz/Track Id", &wanted.recording_mbid);
        change.set("MusicBrainz/Release Track Id", &wanted.track_mbid);
        change.set("MusicBrainz/Album Id", &wanted.release_mbid);
        change.set("MusicBrainz/Release Group Id", &wanted.release_group_mbid);
        change.set("MusicBrainz/Artist Id", &wanted.artist_mbid);
        change.set("MusicBrainz/Album Artist Id", &wanted.album_artist_mbid);
        change.set("MusicBrainz/Album Type", &wanted.release_type);
        if let Some(value) = cover {
            change.new_cover = true;
            change.add(Attribute::new(PICTURE, BYTES, value));
        }
        change
    }

    /// The header extension with the old values taken out of its metadata objects and what is
    /// too large for the description put into the library.
    fn extension(&mut self, body: &[u8]) -> Option<Vec<u8>> {
        let mut inner = extension_objects(body)?;
        if !self.large.is_empty() && !inner.iter().any(|o| o.id == METADATA_LIBRARY) {
            inner.push(Object { id: METADATA_LIBRARY, body: vec![0, 0] });
        }
        let mut data = Vec::new();
        for object in inner {
            if object.id != METADATA && object.id != METADATA_LIBRARY {
                put_object(&mut data, &object.id, &object.body);
                continue;
            }
            let mut kept = records(&object.body)?;
            kept.retain(|a| self.keeps(a));
            if object.id == METADATA_LIBRARY {
                kept.append(&mut self.large);
            }
            if !kept.is_empty() {
                put_object(&mut data, &object.id, &records_of(&kept)?);
            }
        }
        // The reserved fields stay as they were.
        let mut out = body.get(..18)?.to_vec();
        out.extend_from_slice(&u32::try_from(data.len()).ok()?.to_le_bytes());
        out.extend(data);
        Some(out)
    }
}

/// The file in memory with `wanted` written into its tags, as [`crate::tags::write_bytes`]
/// says.
pub(crate) fn write(
    bytes: &[u8],
    wanted: &TagValues,
    scrub: bool,
    cover: Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let header = Header::read(&mut Cursor::new(bytes))?;
    let audio = usize::try_from(header.length)
        .ok()
        .and_then(|at| bytes.get(at..))
        .filter(|rest| rest.starts_with(&DATA))
        .ok_or_else(damaged)?;
    let current = read(&mut Cursor::new(bytes))?;
    let mut change = Change::new(&current, wanted, scrub, cover.map(cover_value).transpose()?);

    let [_, _, mut copyright, mut description, mut rating] = header.content()?;
    if scrub {
        (copyright, description, rating) = Default::default();
    }
    let content = [wanted.title.trim(), wanted.artist.trim(), &copyright, &description, &rating]
        .map(|text| if text.is_empty() { Vec::new() } else { encoded(text) });
    let too_long = || "the tags could not be written: a text is too long".to_string();
    let mut content_body = Vec::new();
    for text in &content {
        content_body.extend_from_slice(&u16::try_from(text.len()).map_err(|_| too_long())?.to_le_bytes());
    }
    content_body.extend(content.concat());

    let mut attributes = Vec::new();
    for object in header.objects.iter().filter(|o| o.id == EXTENDED_DESCRIPTION) {
        attributes.extend(described(&object.body).ok_or_else(damaged)?);
    }
    attributes.retain(|a| change.keeps(a));
    // What is new is taken out of the change only now: what stays of the old depends on it.
    let has_extension = header.objects.iter().any(|o| o.id == HEADER_EXTENSION);
    let mut new_extension = None;
    for object in header.objects.iter().filter(|o| o.id == HEADER_EXTENSION) {
        new_extension = Some(change.extension(&object.body).ok_or_else(damaged)?);
    }
    if !has_extension && !change.large.is_empty() {
        let mut empty = EXTENSION_RESERVED.to_vec();
        empty.extend_from_slice(&6u16.to_le_bytes());
        empty.extend_from_slice(&0u32.to_le_bytes());
        new_extension = Some(change.extension(&empty).ok_or_else(damaged)?);
    }
    attributes.append(&mut change.described);
    let description_body = description_of(&attributes).ok_or_else(too_long)?;

    // The objects in their old order, the two descriptions and the extension anew.
    let mut new = vec![
        (CONTENT_DESCRIPTION, Some(content_body)),
        (EXTENDED_DESCRIPTION, Some(description_body)),
        (HEADER_EXTENSION, new_extension),
    ];
    let mut body = Vec::new();
    let mut count: u32 = 0;
    for object in &header.objects {
        match new.iter_mut().find(|(id, _)| *id == object.id) {
            // A second object of a kind that is written anew goes.
            Some((_, replacement)) => {
                let Some(replacement) = replacement.take() else { continue };
                put_object(&mut body, &object.id, &replacement);
            }
            None => put_object(&mut body, &object.id, &object.body),
        }
        count += 1;
    }
    for (id, added) in new {
        if let Some(added) = added {
            put_object(&mut body, &id, &added);
            count += 1;
        }
    }

    let length = HEADER_START + body.len() as u64;
    let mut out = HEADER.to_vec();
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(bytes.get(28..30).ok_or_else(damaged)?);
    out.extend(body);
    correct_file_size(&mut out, header.length, length);
    out.extend_from_slice(audio);
    Ok(out)
}

/// The file properties name the size of the file, which changes with the header's.
fn correct_file_size(header: &mut [u8], old_length: u64, new_length: u64) {
    let mut at = HEADER_START as usize;
    while let Some(start) = header.get(at..at + 24) {
        let mut fields = Fields(start);
        let (Some(id), Some(size)) = (fields.guid(), fields.u64()) else { return };
        if id == FILE_PROPERTIES {
            // The size comes after the file's id.
            let Some(field) = header.get_mut(at + 40..at + 48) else { return };
            let Ok(old) = <[u8; 8]>::try_from(&*field) else { return };
            let old = u64::from_le_bytes(old);
            // A file being broadcast has none.
            if old > 0 {
                let new = old.saturating_add(new_length).saturating_sub(old_length);
                field.copy_from_slice(&new.to_le_bytes());
            }
            return;
        }
        let Ok(size) = usize::try_from(size) else { return };
        at = at.saturating_add(size.max(24));
    }
}
