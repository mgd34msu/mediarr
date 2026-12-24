//! Which release of an artist a group of audio files is, and which track each file holds
//! (upstream Lidarr's `IdentificationService`, `CandidateService`, `DistanceCalculator`,
//! `Distance` and `Munkres`, themselves after beets).
//!
//! Every candidate release is scored against the files: the files are paired with the
//! release's tracks so that the sum of their distances is least (the Hungarian method), and
//! the release's distance adds the artist, the album title, the number of discs, the year,
//! the country, the label, the identifiers in the tags, the paired tracks, and the tracks
//! missing on either side. The release at the least distance is the match.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use mediarr_core::media::library::{Item, TitleDetail};
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::data;
use crate::tags::FileTags;

/// Upstream's thresholds: an album further than this from its files is not imported
/// automatically, nor is one with a track further than the track threshold.
pub const ALBUM_THRESHOLD: f64 = 0.20;
pub const TRACK_THRESHOLD: f64 = 0.40;

/// How alike an album's name and the title in the tags must be for the files to be compared
/// with that album (upstream `TitleFuzzThreshold`).
const NEAR_TITLE: f64 = 0.7;

/// The share of the files whose recordings a release must hold to be compared with them
/// because of their fingerprints (upstream's).
const COMMON_RECORDINGS: f64 = 0.6;

/// What it costs to pair a file with a track of another disc than its own: about as much as one of
/// another number. A title that is right counts for more, since the tags can name a wrong disc.
const OTHER_DISC: f64 = 0.15;

/// Countries preferred when the files say none (upstream `PreferredCountries`).
const PREFERRED_COUNTRIES: [&str; 4] = ["US", "GB", "XE", "XW"];

/// Names that mean no artist in particular.
const VARIOUS_ARTIST_NAMES: [&str; 4] = ["various artists", "various", "va", "unknown"];

/// Weights of the parts of a distance (upstream's, from beets' defaults).
fn weight(key: &str) -> f64 {
    match key {
        "source" => 2.0,
        "artist" | "album" | "track_title" => 3.0,
        "media_count" | "media_format" | "year" | "track_index" => 1.0,
        "country" | "label" | "catalog_number" | "album_disambiguation" => 0.5,
        "album_id" => 5.0,
        "tracks" | "track_artist" | "track_length" => 2.0,
        "missing_tracks" => 0.6,
        "unmatched_tracks" => 0.9,
        "recording_id" => 10.0,
        _ => 1.0,
    }
}

/// A distance made of penalties, each between 0 and 1, by what they are about.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Distance {
    penalties: BTreeMap<&'static str, Vec<f64>>,
}

/// Lower case, without accents.
fn plain(text: &str) -> impl Iterator<Item = char> + '_ {
    text.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).flat_map(char::to_lowercase)
}

/// Lower case, without accents, letters and digits only.
pub fn clean(text: &str) -> String {
    plain(text).filter(|c| c.is_alphanumeric()).collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current[j + 1] = (previous[j + 1] + 1).min(current[j] + 1).min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

/// How alike two texts are, from 0 to 1 (upstream's `LevenshteinCoefficient`).
pub fn similarity(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 1.0;
    }
    1.0 - levenshtein(&a, &b) as f64 / longest as f64
}

impl Distance {
    pub fn add(&mut self, key: &'static str, value: f64) {
        self.penalties.entry(key).or_default().push(value);
    }

    pub fn add_ratio(&mut self, key: &'static str, value: f64, target: f64) {
        let value = if target > 0.0 { value.clamp(0.0, target) / target } else { 0.0 };
        self.add(key, value);
    }

    pub fn add_number(&mut self, key: &'static str, value: i64, target: i64) {
        let diff = (value - target).unsigned_abs();
        if diff == 0 {
            self.add(key, 0.0);
        }
        for _ in 0..diff {
            self.add(key, 1.0);
        }
    }

    pub fn add_string(&mut self, key: &'static str, value: &str, target: &str) {
        let value = clean(value);
        let target = clean(target);
        match (value.is_empty(), target.is_empty()) {
            (true, false) => self.add(key, 1.0),
            (true, true) => self.add(key, 0.0),
            _ => self.add(key, 1.0 - similarity(&value, &target)),
        }
    }

    pub fn add_bool(&mut self, key: &'static str, expr: bool) {
        self.add(key, if expr { 1.0 } else { 0.0 });
    }

    pub fn add_equality(&mut self, key: &'static str, value: &str, options: &[String]) {
        self.add_bool(key, !options.iter().any(|o| o.eq_ignore_ascii_case(value)));
    }

    /// The first of `options` that `values` holds decides: the earlier, the nearer.
    pub fn add_priority(&mut self, key: &'static str, values: &[String], options: &[&str]) {
        for (i, option) in options.iter().enumerate() {
            if values.iter().any(|v| v.eq_ignore_ascii_case(option)) {
                self.add(key, i as f64 / options.len() as f64);
                return;
            }
        }
        self.add(key, 1.0);
    }

    fn max_of(&self, skip: &[&str]) -> f64 {
        self.penalties
            .iter()
            .filter(|(k, _)| !skip.contains(k))
            .map(|(k, v)| v.len() as f64 * weight(k))
            .sum()
    }

    fn raw_of(&self, skip: &[&str]) -> f64 {
        self.penalties
            .iter()
            .filter(|(k, _)| !skip.contains(k))
            .map(|(k, v)| v.iter().sum::<f64>() * weight(k))
            .sum()
    }

    /// The distance from 0, the same, to 1.
    pub fn normalized(&self) -> f64 {
        self.normalized_excluding(&[])
    }

    pub fn normalized_excluding(&self, skip: &[&str]) -> f64 {
        let max = self.max_of(skip);
        if max > 0.0 { self.raw_of(skip) / max } else { 0.0 }
    }

    /// The least penalty about `key`; none when nothing is known about it.
    fn least(&self, key: &str) -> Option<f64> {
        self.penalties.get(key).and_then(|v| v.iter().copied().reduce(f64::min))
    }

    /// Whether anything in a file says that it is this track: its number, its recording or its
    /// title. That it lasts about as long does not, since many tracks do.
    pub fn points_at_track(&self) -> bool {
        self.least("track_index") == Some(0.0)
            || self.least("recording_id") == Some(0.0)
            || self.least("track_title").is_some_and(|penalty| penalty <= 0.5)
    }

    /// Whether a file has the number of the track and lasts as long, as far as that is known.
    fn fits_in_number_and_length(&self) -> bool {
        self.least("track_index") == Some(0.0) && self.least("track_length").is_none_or(|p| p == 0.0)
    }

    /// The same distance of a release with these distances of its tracks.
    pub fn with_tracks(&self, tracks: impl IntoIterator<Item = f64>) -> Self {
        let mut out = self.clone();
        out.penalties.insert("tracks", tracks.into_iter().collect());
        out
    }

    /// What made the distance, as upstream lists it: `[album, track title]`.
    pub fn reasons(&self) -> String {
        let keys: Vec<String> = self
            .penalties
            .iter()
            .filter(|(_, v)| v.iter().any(|p| *p > 0.0))
            .map(|(k, _)| k.replace('_', " "))
            .collect();
        if keys.is_empty() { String::new() } else { format!("[{}]", keys.join(", ")) }
    }
}

/// One file of a group as identification sees it.
#[derive(Debug, Clone, Default)]
pub struct LocalTrack {
    pub tags: FileTags,
    /// The disc the file is of, as its tags, its name or its folder say; 0 when none does.
    pub disc: i32,
    /// Recordings AcoustID says the file is, when it was fingerprinted.
    pub acoustid: Option<Vec<String>>,
}

/// A track of a candidate release.
#[derive(Debug, Clone)]
pub struct CandidateTrack<'a> {
    pub item: &'a Item,
    pub absolute: i32,
    pub medium: i32,
    pub duration: Option<i64>,
    pub recording: Option<String>,
}

/// A release that the files may be.
#[derive(Debug, Clone)]
pub struct Candidate<'a> {
    pub album: &'a Item,
    pub release: &'a Item,
    pub tracks: Vec<CandidateTrack<'a>>,
}

/// The pairing of files with the tracks of a release.
#[derive(Debug, Clone, Default)]
pub struct TrackMapping {
    /// By file index: the track paired with it and their distance.
    pub mapping: BTreeMap<usize, (i64, Distance)>,
    /// Files paired with no track.
    pub local_extra: Vec<usize>,
    /// Tracks paired with no file.
    pub release_extra: Vec<i64>,
}

/// The best release for a group of files.
#[derive(Debug, Clone)]
pub struct Match {
    pub album_id: i64,
    pub release_id: i64,
    pub distance: Distance,
    pub mapping: TrackMapping,
}

fn most_common<T: Clone + Ord, F: Fn(&LocalTrack) -> Option<T>>(locals: &[LocalTrack], get: F) -> Option<T> {
    let mut counts: BTreeMap<T, usize> = BTreeMap::new();
    for local in locals {
        if let Some(value) = get(local) {
            *counts.entry(value).or_default() += 1;
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n).map(|(v, _)| v)
}

/// The identifier the files that carry one all carry: files of two albums say nothing about
/// which of the two the group is.
fn agreed<F: Fn(&LocalTrack) -> &str>(locals: &[LocalTrack], get: F) -> Option<String> {
    let mut named = locals.iter().filter_map(|l| nonempty(get(l))).map(|id| id.to_lowercase());
    let first = named.next()?;
    named.all(|id| id == first).then_some(first)
}

fn nonempty(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// What brackets hold in the title of an album: `(Remastered)`, `[2 CD]`.
static BRACKETS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\([^()]*\)|\[[^\[\]]*\]|\{[^{}]*\}").expect("a fixed pattern"));
/// What follows a dash or a colon in the title of an album: ` - 25th Anniversary Edition`.
static SUBTITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\s[-\u{2013}\u{2014}]\s|:\s).*$").expect("a fixed pattern"));

/// The words of a title, in lower case and without accents.
fn words(text: &str) -> Vec<String> {
    let plain: String = plain(text).collect();
    plain.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// How near an album's name is to a title in the tags, from 0 to 1, in the best of the forms
/// upstream compares (`AlbumService.AlbumScoringFunctions`): the title as written, without
/// what its brackets hold, without its subtitle, and with the album's name somewhere in it.
fn title_nearness(tagged: &str, name: &str) -> f64 {
    let bare = BRACKETS.replace_all(tagged, " ");
    let shorter = [bare.to_string(), SUBTITLE.replace(tagged, "").into(), SUBTITLE.replace(&bare, "").into()];
    let forms =
        std::iter::once(tagged).chain(shorter.iter().map(String::as_str).filter(|f| !f.trim().is_empty()));
    let cleaned = clean(name);
    let nearest = forms
        .map(|form| {
            let form_cleaned = clean(form);
            if form_cleaned.is_empty() || cleaned.is_empty() {
                // A name made of signs only: `( )`, `+`.
                let signs = |t: &str| t.to_lowercase().split_whitespace().collect::<String>();
                if signs(form) == signs(name) { 1.0 } else { 0.0 }
            } else {
                similarity(&form_cleaned, &cleaned)
            }
        })
        .fold(0.0, f64::max);
    let (title, name) = (words(tagged), words(name));
    if nearest < NEAR_TITLE && !name.is_empty() && title.windows(name.len()).any(|w| w == name) {
        return NEAR_TITLE;
    }
    nearest
}

/// What the words in the title of an album say of its recordings, when they say that they are
/// not those of the studio album of that name.
pub(crate) fn recording_kinds(title: &str) -> Vec<&'static str> {
    words(title)
        .iter()
        .filter_map(|word| match word.as_str() {
            "live" | "vivo" | "unplugged" => Some("live"),
            "demo" | "demos" => Some("demo"),
            "remixes" => Some("remix"),
            "acoustic" => Some("acoustic"),
            "instrumental" | "instrumentals" => Some("instrumental"),
            "karaoke" => Some("karaoke"),
            _ => None,
        })
        .collect()
}

/// Whether two titles name the same album, one of them perhaps with what a shop or a list adds
/// to it: `Stone Garden (Remastered)`, but not `Stone Garden (Live)`.
pub fn same_title(written: &str, name: &str) -> bool {
    title_nearness(written, name) >= 1.0 && recording_kinds(written) == recording_kinds(name)
}

/// Whether the title in the tags says that the files are other recordings than the album's:
/// `Stone Garden (Live)` is not the studio album, although its songs and their order may be
/// the same, and its files must not be replaced by those of the studio album.
fn other_recordings(detail: &TitleDetail, tagged: &str, album: &Item) -> bool {
    let told = recording_kinds(tagged);
    if told.is_empty() {
        return false;
    }
    let types: Vec<String> =
        data::strings(&album.data, "secondaryTypes").iter().map(|t| t.to_lowercase()).collect();
    let mut known = recording_kinds(&album.name);
    for release in data::releases_of(detail, album.id) {
        known.extend(recording_kinds(&release.name));
        known.extend(recording_kinds(&data::text(&release.data, "disambiguation").unwrap_or_default()));
    }
    told.iter().any(|kind| !known.contains(kind) && !types.iter().any(|t| t == kind))
}

/// The releases of an album that have tracks, as candidates.
fn releases_as_candidates<'a>(detail: &'a TitleDetail, album: &'a Item) -> Vec<Candidate<'a>> {
    data::releases_of(detail, album.id)
        .into_iter()
        .map(|release| Candidate { album, release, tracks: candidate_tracks(detail, release) })
        .filter(|c| !c.tracks.is_empty())
        .collect()
}

/// The candidate releases of an artist: every release of the albums given, or else those
/// the tags point at, or else those of the albums whose title is near the one in the tags
/// (upstream `CandidateService.GetDbCandidatesFromTags`). None when no album is: the files
/// are then of an album the library does not know, and whatever is nearest is another one.
pub fn candidates<'a>(
    detail: &'a TitleDetail,
    locals: &[LocalTrack],
    albums_given: &[i64],
    release_given: Option<i64>,
) -> Vec<Candidate<'a>> {
    let all_albums = data::albums(detail);
    let releases_of = |album: &'a Item| releases_as_candidates(detail, album);
    if let Some(release_id) = release_given
        && let Some(release) = detail.items.iter().find(|i| i.id == release_id && i.kind == "release")
        && let Some(album) = data::parent(detail, release)
    {
        return vec![Candidate { album, release, tracks: candidate_tracks(detail, release) }];
    }
    if !albums_given.is_empty() {
        return all_albums
            .iter()
            .filter(|a| albums_given.contains(&a.id))
            .flat_map(|a| releases_of(a))
            .collect();
    }
    // By the release in the tags.
    if let Some(release_mbid) = agreed(locals, |l| &l.tags.release_mbid)
        && let Some(release) = detail
            .items
            .iter()
            .find(|i| i.kind == "release" && i.foreign_id.as_deref() == Some(release_mbid.as_str()))
        && let Some(album) = data::parent(detail, release)
    {
        return vec![Candidate { album, release, tracks: candidate_tracks(detail, release) }];
    }
    // By the release group in the tags.
    if let Some(group) = agreed(locals, |l| &l.tags.release_group_mbid)
        && let Some(album) = all_albums.iter().find(|a| a.foreign_id.as_deref() == Some(group.as_str()))
    {
        let found = releases_of(album);
        if !found.is_empty() {
            return found;
        }
    }
    // By the album title in the tags.
    let Some(title) = most_common(locals, |l| nonempty(&l.tags.album)) else { return Vec::new() };
    let mut near: Vec<(f64, &Item)> = all_albums
        .iter()
        .map(|a| (title_nearness(&title, &a.name), *a))
        .filter(|(score, a)| *score >= NEAR_TITLE && !other_recordings(detail, &title, a))
        .collect();
    near.sort_by(|a, b| b.0.total_cmp(&a.0));
    near.into_iter().flat_map(|(_, a)| releases_of(a)).collect()
}

/// The releases of an artist that hold the recordings most of the files were found to be of by
/// their fingerprints, those with the nearest number of tracks first (upstream
/// `CandidateService.GetDbCandidatesFromFingerprint`).
pub fn candidates_by_recording<'a>(detail: &'a TitleDetail, locals: &[LocalTrack]) -> Vec<Candidate<'a>> {
    let mut found: Vec<(usize, usize, Candidate<'a>)> = data::albums(detail)
        .into_iter()
        .flat_map(|album| releases_as_candidates(detail, album))
        .filter_map(|candidate| {
            let held = locals
                .iter()
                .filter_map(|l| l.acoustid.as_ref())
                .filter(|found| {
                    candidate.tracks.iter().filter_map(|t| t.recording.as_ref()).any(|r| found.contains(r))
                })
                .count();
            (held as f64 > locals.len() as f64 * COMMON_RECORDINGS)
                .then(|| (candidate.tracks.len().abs_diff(locals.len()), held, candidate))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    found.into_iter().take(10).map(|(_, _, candidate)| candidate).collect()
}

fn candidate_tracks<'a>(detail: &'a TitleDetail, release: &Item) -> Vec<CandidateTrack<'a>> {
    data::tracks_of(detail, release.id)
        .into_iter()
        .map(|item| CandidateTrack {
            item,
            absolute: item.number.unwrap_or(0),
            medium: data::medium_of(item),
            duration: data::duration_of(item),
            recording: data::text(&item.data, "recordingId").map(|r| r.to_lowercase()),
        })
        .collect()
}

/// Upstream `TrackDistance`.
pub fn track_distance(
    local: &LocalTrack,
    track: &CandidateTrack<'_>,
    total_number: i32,
    with_artist: bool,
) -> Distance {
    let mut dist = Distance::default();
    if let Some(length) = track.duration.filter(|d| *d > 0)
        && local.tags.duration > 0.0
    {
        let diff = (local.tags.duration - length as f64).abs() - 10.0;
        dist.add_ratio("track_length", diff, 30.0);
    }
    dist.add_string("track_title", &local.tags.clean_title(), &track.item.name);
    if with_artist
        && !local.tags.artist.trim().is_empty()
        && !VARIOUS_ARTIST_NAMES.iter().any(|v| v.eq_ignore_ascii_case(local.tags.artist.trim()))
    {
        let credit = data::text(&track.item.data, "artistCredit").unwrap_or_default();
        dist.add_string("track_artist", &local.tags.artist, &credit);
    }
    let number = local.tags.track_number;
    if number > 0 && track.absolute > 0 {
        let number = i32::try_from(number).unwrap_or(0);
        let on_medium = data::medium_position(track.item);
        dist.add_bool(
            "track_index",
            number != track.absolute && number != total_number && number != on_medium,
        );
    }
    if let Some(recording) = nonempty(&local.tags.recording_mbid) {
        dist.add_bool("recording_id", Some(recording.to_lowercase()) != track.recording);
    }
    if let Some(found) = &local.acoustid {
        dist.add_bool("recording_id", !track.recording.as_ref().is_some_and(|r| found.contains(r)));
    }
    dist
}

/// The number of a track counted over the whole release (upstream `GetTotalTrackNumber`).
fn total_number(track: &CandidateTrack<'_>, all: &[CandidateTrack<'_>]) -> i32 {
    let before = all.iter().filter(|t| t.medium < track.medium).count();
    data::medium_position(track.item) + i32::try_from(before).unwrap_or(0)
}

/// The disc a file is of, when the release has one of that number.
fn own_disc(local: &LocalTrack, tracks: &[CandidateTrack<'_>]) -> Option<i32> {
    tracks.iter().any(|t| t.medium == local.disc).then_some(local.disc)
}

/// Pairs files with tracks at the least total distance (upstream `MapReleaseTracks`). Each disc of
/// a release has a track of the same number, and perhaps of the same name and length, when one is
/// in stereo and one in mono for example: a file goes to the one on its own disc.
pub fn map_tracks(locals: &[LocalTrack], tracks: &[CandidateTrack<'_>]) -> TrackMapping {
    let mut distances: Vec<Vec<Distance>> = Vec::with_capacity(locals.len());
    let mut costs: Vec<Vec<f64>> = Vec::with_capacity(locals.len());
    for local in locals {
        let row: Vec<Distance> =
            tracks.iter().map(|t| track_distance(local, t, total_number(t, tracks), false)).collect();
        let disc = own_disc(local, tracks);
        let cost = |(distance, track): (&Distance, &CandidateTrack<'_>)| {
            let other_disc = disc.is_some_and(|disc| disc != track.medium);
            distance.normalized() + if other_disc { OTHER_DISC } else { 0.0 }
        };
        costs.push(row.iter().zip(tracks).map(cost).collect());
        distances.push(row);
    }
    let pairs = munkres(&costs);
    let mut mapping = TrackMapping::default();
    for (row, col) in pairs {
        mapping.mapping.insert(row, (tracks[col].item.id, distances[row][col].clone()));
    }
    mapping.local_extra = (0..locals.len()).filter(|i| !mapping.mapping.contains_key(i)).collect();
    let paired: Vec<i64> = mapping.mapping.values().map(|(t, _)| *t).collect();
    mapping.release_extra = tracks.iter().map(|t| t.item.id).filter(|id| !paired.contains(id)).collect();
    mapping
}

/// How far files that lie in the library already are from the tracks they are paired with, by
/// file index.
///
/// Many have poor titles and are the right files all the same: `Track 08`, `Hollow (2011
/// Remaster)`, a title in another script. When the number and the length of a file are those of
/// this one track of the release, its title or its recording may differ, but not both: MusicBrainz
/// also gives a recording another id when it joins two of them.
pub fn distances_in_library(
    detail: &TitleDetail,
    locals: &[LocalTrack],
    found: &Match,
) -> BTreeMap<usize, f64> {
    let release = detail.items.iter().find(|i| i.id == found.release_id);
    let tracks = release.map(|r| candidate_tracks(detail, r)).unwrap_or_default();
    let number = |local: &LocalTrack| i32::try_from(local.tags.track_number).unwrap_or(0);
    // Files with higher numbers than any disc has tracks are numbered over all discs.
    let longest = tracks.iter().map(|t| data::medium_position(t.item)).max().unwrap_or(0);
    let over_all = locals.iter().any(|l| number(l) > longest);
    let is_only_fit = |local: &LocalTrack, paired: i64| {
        let disc = own_disc(local, &tracks);
        let mut fitting = tracks.iter().filter(|t| {
            let may_be = match disc {
                Some(disc) => t.medium == disc,
                None => !over_all || number(local) == t.absolute,
            };
            may_be && track_distance(local, t, total_number(t, &tracks), false).fits_in_number_and_length()
        });
        fitting.next().is_some_and(|t| t.item.id == paired) && fitting.next().is_none()
    };
    let in_library = |(index, (track, distance)): (&usize, &(i64, Distance))| {
        let value = if is_only_fit(&locals[*index], *track) {
            let without = |key| distance.normalized_excluding(&[key]);
            without("track_title").min(without("recording_id"))
        } else {
            distance.normalized()
        };
        (*index, value)
    };
    found.mapping.mapping.iter().map(in_library).collect()
}

/// Upstream `AlbumReleaseDistance`. `present` are tracks of the release that already have a
/// file, which are not missing.
pub fn release_distance(
    detail: &TitleDetail,
    locals: &[LocalTrack],
    candidate: &Candidate<'_>,
    mapping: &TrackMapping,
    present: &[i64],
) -> Distance {
    let mut dist = Distance::default();
    let album = candidate.album;
    let release = candidate.release;
    let various = data::strings(&album.data, "artistMbIds").iter().any(|id| id == data::VARIOUS_ARTISTS);
    if !various {
        let artist = most_common(locals, |l| nonempty(l.tags.album_artist_or_artist())).unwrap_or_default();
        dist.add_string("artist", &artist, &detail.title.name);
    }
    let title = most_common(locals, |l| nonempty(&l.tags.album)).unwrap_or_default();
    dist.add_string("album", &title, &album.name);
    let media = data::naming_media(release);
    let disc_count = most_common(locals, |l| (l.tags.disc_total > 0).then_some(l.tags.disc_total))
        .or_else(|| locals.iter().map(|l| l.tags.disc_number).max())
        .unwrap_or(0);
    if disc_count > 0 {
        dist.add_number("media_count", i64::from(disc_count), media.len() as i64);
    }
    if media.iter().any(|m| m.format == "Unknown") {
        dist.add("media_format", 1.0);
    }
    let local_year = most_common(locals, |l| (l.tags.year > 0).then_some(l.tags.year)).unwrap_or(0);
    let album_year =
        data::release_date(album).map(|d| d.format("%Y").to_string()).and_then(|y| y.parse::<i32>().ok());
    let release_year = data::moment(&release.data, "releaseDate")
        .map(|d| d.format("%Y").to_string())
        .and_then(|y| y.parse::<i32>().ok());
    if local_year > 0 && (album_year.is_some() || release_year.is_some()) {
        if Some(local_year) == album_year || Some(local_year) == release_year {
            dist.add("year", 0.0);
        } else {
            let remote = album_year.or(release_year).unwrap_or(0);
            let this_year: i32 = chrono::Utc::now().format("%Y").to_string().parse().unwrap_or(remote);
            dist.add_ratio(
                "year",
                f64::from((local_year - remote).abs()),
                f64::from((this_year - remote).abs()),
            );
        }
    }
    let countries = data::strings(&release.data, "countries");
    let country = most_common(locals, |l| nonempty(&l.tags.country));
    if countries.is_empty() {
        dist.add("country", 1.0);
    } else {
        match country {
            Some(country) => dist.add_equality("country", &country, &countries),
            None => dist.add_priority("country", &countries, &PREFERRED_COUNTRIES),
        }
    }
    if let Some(label) = most_common(locals, |l| nonempty(&l.tags.label)) {
        dist.add_equality("label", &label, &data::strings(&release.data, "labels"));
    }
    if let Some(catalog) = most_common(locals, |l| nonempty(&l.tags.catalog_number)) {
        dist.add_equality("catalog_number", &catalog, &data::strings(&release.data, "catalogNumbers"));
    }
    if let Some(disambiguation) = most_common(locals, |l| nonempty(&l.tags.disambiguation)) {
        dist.add_string(
            "album_disambiguation",
            &disambiguation,
            &data::text(&release.data, "disambiguation").unwrap_or_default(),
        );
    }
    if let Some(release_mbid) =
        most_common(locals, |l| nonempty(&l.tags.release_mbid).map(|s| s.to_lowercase()))
    {
        dist.add_bool("album_id", release.foreign_id.as_deref() != Some(release_mbid.as_str()));
    }
    for (_, track_dist) in mapping.mapping.values() {
        dist.add("tracks", track_dist.normalized());
    }
    for _ in mapping.release_extra.iter().filter(|t| !present.contains(t)).take(locals.len()) {
        dist.add("missing_tracks", 1.0);
    }
    for _ in mapping.local_extra.iter().take(locals.len()) {
        dist.add("unmatched_tracks", 1.0);
    }
    dist
}

/// The release nearest to the files (upstream `GetBestRelease`). `present` gives, by
/// release, the tracks already having a file.
pub fn best_release(
    detail: &TitleDetail,
    locals: &[LocalTrack],
    candidates: &[Candidate<'_>],
    present: &HashMap<i64, Vec<i64>>,
) -> Option<Match> {
    let mut best: Option<Match> = None;
    let mut best_distance = f64::MAX;
    for candidate in candidates {
        let mapping = map_tracks(locals, &candidate.tracks);
        let have = present.get(&candidate.release.id).map(Vec::as_slice).unwrap_or(&[]);
        let distance = release_distance(detail, locals, candidate, &mapping, have);
        let value = distance.normalized();
        if value < best_distance {
            best_distance = value;
            best = Some(Match {
                album_id: candidate.album.id,
                release_id: candidate.release.id,
                distance,
                mapping,
            });
            if value == 0.0 {
                break;
            }
        }
    }
    best
}

/// Whether a match is poor enough that fingerprints may improve it (upstream
/// `ShouldFingerprint`).
pub fn should_fingerprint(found: &Match) -> bool {
    let worst = found.mapping.mapping.values().map(|(_, d)| d.normalized()).fold(0.0, f64::max);
    found.distance.normalized() > 0.15
        || !found.mapping.local_extra.is_empty()
        || !found.mapping.release_extra.is_empty()
        || worst > 0.40
}

/// The assignment of rows to columns of `costs` at the least total cost; rows and columns
/// beyond the smaller side stay unassigned (the Hungarian method, as upstream's `Munkres`).
pub fn munkres(costs: &[Vec<f64>]) -> Vec<(usize, usize)> {
    let rows = costs.len();
    let cols = costs.first().map(Vec::len).unwrap_or(0);
    if rows == 0 || cols == 0 {
        return Vec::new();
    }
    // Work on a square matrix with rows <= cols by transposing when needed.
    let transposed = rows > cols;
    let (n, m) = if transposed { (cols, rows) } else { (rows, cols) };
    let cost = |i: usize, j: usize| -> f64 { if transposed { costs[j][i] } else { costs[i][j] } };
    // Jonker-Volgenant style potentials (1-indexed).
    let mut u = vec![0.0f64; n + 1];
    let mut v = vec![0.0f64; m + 1];
    let mut p = vec![0usize; m + 1];
    let mut way = vec![0usize; m + 1];
    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0usize;
        let mut minv = vec![f64::INFINITY; m + 1];
        let mut used = vec![false; m + 1];
        loop {
            used[j0] = true;
            let i0 = p[j0];
            let mut delta = f64::INFINITY;
            let mut j1 = 0usize;
            for j in 1..=m {
                if used[j] {
                    continue;
                }
                let current = cost(i0 - 1, j - 1) - u[i0] - v[j];
                if current < minv[j] {
                    minv[j] = current;
                    way[j] = j0;
                }
                if minv[j] < delta {
                    delta = minv[j];
                    j1 = j;
                }
            }
            if j1 == 0 {
                break;
            }
            for j in 0..=m {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }
    let mut out = Vec::new();
    for (j, assigned) in p.iter().enumerate().skip(1) {
        if *assigned != 0 {
            let (row, col) = (assigned - 1, j - 1);
            out.push(if transposed { (col, row) } else { (row, col) });
        }
    }
    out.sort_unstable();
    out
}
