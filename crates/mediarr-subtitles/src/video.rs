//! The video subtitles are looked for: what its file, its release name and the library say
//! about it (subliminal's `Video`, refined as Bazarr refines it), what a subtitle's release
//! name says (guessit's guess, here from Mediarr's own release parser), and the file hashes
//! providers search by.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mediarr_fs::Fs;
use mediarr_releases::ReleaseKind;
use mediarr_releases::quality::QualitySource;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::language::Language;
use crate::media::{MediaKind, SubtitleMedia};

/// What is known of a video when its subtitles are looked for.
#[derive(Debug, Clone, Default)]
pub struct Video {
    pub kind: MediaKind,
    pub media_file_id: i64,
    pub title_id: i64,
    pub media_type: String,
    pub path: PathBuf,
    pub size: u64,
    /// The film's title, or the series' name.
    pub title: String,
    pub alternative_titles: Vec<String>,
    pub year: Option<i32>,
    /// A series whose name carries no year in release names.
    pub original_series: bool,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub episodes: Vec<i32>,
    pub absolute_episode: Option<i32>,
    /// How many episodes the season has.
    pub season_episodes: Option<i32>,
    pub episode_title: Option<String>,
    pub is_special: bool,
    /// The film's or the episode's IMDb id (`tt0133093`).
    pub imdb_id: Option<String>,
    pub series_imdb_id: Option<String>,
    pub tmdb_id: Option<i64>,
    pub series_tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub series_tvdb_id: Option<i64>,
    pub anidb_id: Option<i64>,
    pub anidb_episode_id: Option<i64>,
    pub anilist_id: Option<i64>,
    /// How far AniDB's episode numbers of a later season are from the library's (from the
    /// anime mapping): episode 1 of season 2 is AniDB's episode 1 + offset.
    pub anidb_season_offset: Option<i32>,
    /// The episode's number on AniDB as the anime mapping gives it. A mapping of single
    /// episodes follows no offset, so the number cannot be worked out from one.
    pub anidb_episode: Option<i32>,
    pub release_group: Option<String>,
    /// The generic source class (`Web`, `TV`, `Disk-HD`...).
    pub source: Option<String>,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub edition: Option<String>,
    pub streaming_service: Option<String>,
    pub other: Vec<String>,
    pub fps: Option<f64>,
    /// Seconds.
    pub duration: Option<f64>,
    pub original_language: Option<Language>,
    pub audio_languages: Vec<Language>,
    /// File hashes by provider family: `opensubtitles`, `napiprojekt`, `shooter`.
    pub hashes: BTreeMap<&'static str, String>,
    /// The release name the file was downloaded as.
    pub scene_name: Option<String>,
    /// The indexer's page of that release, where the providers are asked.
    pub info_url: Option<String>,
    pub is_anime: bool,
}

impl Video {
    pub fn is_movie(&self) -> bool {
        self.kind == MediaKind::Movie
    }

    pub fn is_episode(&self) -> bool {
        self.kind == MediaKind::Episode
    }

    /// The file name, without its folder.
    pub fn file_name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// The file name without its extension.
    pub fn stem(&self) -> String {
        self.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// The name the video is best known by in releases: the scene name, else the file name.
    pub fn release_name(&self) -> String {
        self.scene_name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| self.stem())
    }

    /// The title and its alternatives, without repeats.
    pub fn titles(&self) -> Vec<String> {
        let mut all = vec![self.title.clone()];
        for alt in &self.alternative_titles {
            if !all.iter().any(|t| sanitize(t) == sanitize(alt)) {
                all.push(alt.clone());
            }
        }
        all
    }

    pub fn imdb_number(&self) -> Option<u64> {
        imdb_number(self.imdb_id.as_deref()?)
    }

    pub fn series_imdb_number(&self) -> Option<u64> {
        imdb_number(self.series_imdb_id.as_deref()?)
    }

    /// The episode's number on AniDB: what the mapping says, else the library's number
    /// moved by the season's offset.
    pub fn anidb_episode_number(&self) -> Option<i32> {
        self.anidb_episode.or_else(|| Some(self.episode? + self.anidb_season_offset?))
    }

    /// The IMDb id that identifies what is searched for: the film's, or the series'.
    pub fn main_imdb_id(&self) -> Option<&str> {
        if self.is_movie() { self.imdb_id.as_deref() } else { self.series_imdb_id.as_deref() }
    }

    /// Builds the video from the library's media file, the file name and the scene name.
    pub fn from_media(media: &SubtitleMedia, use_scene_name: bool) -> Video {
        let release_kind = match media.kind {
            MediaKind::Movie => ReleaseKind::Movie,
            MediaKind::Episode => ReleaseKind::Episode,
        };
        let file_guess = Guess::parse(release_kind, &file_stem(&media.path));
        let scene_guess = media
            .scene_name
            .as_deref()
            .filter(|n| use_scene_name && !n.trim().is_empty() && !n.eq_ignore_ascii_case("none"))
            .map(|n| Guess::parse(release_kind, n));
        // The scene name fills in what the path does not say (Bazarr's
        // refine_video_with_scenename), and decides whether the series name carries a year.
        let pick = |f: Option<String>, s: Option<String>| f.filter(|v| !v.is_empty()).or(s);
        let scene = scene_guess.clone().unwrap_or_default();
        let original_series = match &scene_guess {
            Some(g) => g.year.is_none(),
            None => file_guess.year.is_none(),
        };
        Video {
            kind: media.kind,
            media_file_id: media.file_id,
            title_id: media.title_id,
            media_type: media.media_type.clone(),
            path: media.path.clone(),
            size: media.size,
            title: media.title.clone(),
            alternative_titles: media.alternative_titles.clone(),
            year: media.year,
            original_series,
            season: media.season,
            episode: media.episode,
            episodes: if media.episodes.is_empty() {
                media.episode.into_iter().collect()
            } else {
                media.episodes.clone()
            },
            absolute_episode: media.absolute_episode,
            episode_title: media.episode_title.clone(),
            is_special: media.kind == MediaKind::Episode && media.season == Some(0),
            imdb_id: media.imdb_id.clone(),
            series_imdb_id: media.series_imdb_id.clone(),
            tmdb_id: media.tmdb_id,
            series_tmdb_id: media.series_tmdb_id,
            tvdb_id: media.tvdb_id,
            series_tvdb_id: media.series_tvdb_id,
            anidb_id: media.anidb_id,
            anidb_episode_id: media.anidb_episode_id,
            anilist_id: media.anilist_id,
            anidb_season_offset: None,
            anidb_episode: None,
            release_group: media
                .release_group
                .clone()
                .or(scene.release_group.clone())
                .or(file_guess.release_group.clone()),
            source: pick(scene.source.clone(), file_guess.source.clone()),
            resolution: media
                .resolution
                .clone()
                .or(scene.resolution.clone())
                .or(file_guess.resolution.clone()),
            video_codec: media
                .video_codec
                .as_deref()
                .map(normalize_video_codec)
                .or(scene.video_codec.clone())
                .or(file_guess.video_codec.clone()),
            audio_codec: media
                .audio_codec
                .as_deref()
                .map(normalize_audio_codec)
                .or(scene.audio_codec.clone())
                .or(file_guess.audio_codec.clone()),
            edition: media.edition.clone().or(scene.edition.clone()).or(file_guess.edition.clone()),
            streaming_service: scene.streaming_service.clone().or(file_guess.streaming_service.clone()),
            other: if scene.other.is_empty() { file_guess.other.clone() } else { scene.other.clone() },
            fps: media.fps,
            duration: media.duration,
            original_language: media.original_language.as_deref().and_then(Language::parse),
            audio_languages: media.audio_languages.iter().filter_map(|l| Language::parse(l)).collect(),
            hashes: BTreeMap::new(),
            scene_name: media.scene_name.clone(),
            info_url: None,
            season_episodes: media.season_episodes,
            is_anime: media.is_anime,
        }
    }

    /// Computes the hashes the given families need, reading the file through the gate. A file
    /// that cannot be read, or a `.strm` file, gets none.
    pub async fn compute_hashes(&mut self, fs: &Fs, families: &[&'static str]) {
        let is_strm = self.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("strm"));
        if is_strm || families.is_empty() {
            return;
        }
        for family in families {
            if self.hashes.contains_key(family) {
                continue;
            }
            let hash = match *family {
                "opensubtitles" => opensubtitles_hash(fs, &self.path).await,
                "napiprojekt" => napiprojekt_hash(fs, &self.path).await,
                "shooter" => shooter_hash(fs, &self.path).await,
                _ => None,
            };
            if let Some(hash) = hash {
                self.hashes.insert(family, hash);
            }
        }
    }
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The number in an IMDb id: 133093 for `tt0133093`.
pub fn imdb_number(id: &str) -> Option<u64> {
    id.trim().trim_start_matches("tt").trim_start_matches('0').parse().ok()
}

/// What a release name says, in the terms subtitles are matched by.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Guess {
    pub titles: Vec<String>,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episodes: Vec<i32>,
    pub episode_title: Option<String>,
    pub release_group: Option<String>,
    pub source: Option<String>,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub edition: Option<String>,
    pub streaming_service: Option<String>,
    pub other: Vec<String>,
}

impl Guess {
    /// Reads a release name with Mediarr's release parser.
    pub fn parse(kind: ReleaseKind, name: &str) -> Guess {
        let cleaned = name.trim().trim_end_matches(".srt").trim_end_matches(".ass").trim_end_matches(".sub");
        let parsed = mediarr_releases::parser::parse(kind, cleaned);
        let quality = &parsed.quality.quality;
        let mut guess = Guess {
            release_group: parsed.release_group.clone(),
            source: source_class(quality.source),
            resolution: (quality.resolution > 0).then(|| format!("{}p", quality.resolution)),
            video_codec: parsed.details.video_codec.as_deref().map(normalize_video_codec),
            audio_codec: parsed.details.audio_codec.as_deref().map(normalize_audio_codec),
            streaming_service: parsed.details.streaming_service.clone(),
            other: parsed.details.flags.clone(),
            ..Guess::default()
        };
        if quality.modifier == mediarr_releases::quality::Modifier::Remux {
            guess.other.push("Remux".into());
        }
        if let Some(movie) = &parsed.movie {
            guess.titles = movie.titles.clone();
            guess.year = movie.year;
            guess.edition = movie.edition.clone();
        }
        if let Some(episode) = &parsed.episode {
            guess.titles = episode.series_title_info.all_titles.clone();
            if guess.titles.is_empty() && !episode.series_title.is_empty() {
                guess.titles.push(episode.series_title_info.title_without_year.clone());
            }
            guess.year = episode.series_title_info.year;
            // A name numbered by the series' count states no season.
            let absolute_only =
                episode.episode_numbers.is_empty() && !episode.absolute_episode_numbers.is_empty();
            guess.season = (!absolute_only).then_some(episode.season_number);
            guess.episodes = episode.episode_numbers.clone();
            if guess.episodes.is_empty() && !episode.absolute_episode_numbers.is_empty() {
                guess.episodes = episode.absolute_episode_numbers.clone();
            }
        }
        if guess.titles.is_empty() {
            let simple = cleaned
                .split(['.', '_', ' '])
                .take_while(|w| !w.chars().all(|c| c.is_ascii_digit()) || w.len() != 4);
            let title: Vec<&str> = simple.collect();
            if !title.is_empty() {
                guess.titles.push(title.join(" "));
            }
        }
        guess
    }
}

/// Bazarr's merged formats: sources that are the same for subtitle timing.
pub fn source_class(source: QualitySource) -> Option<String> {
    let class = match source {
        QualitySource::Unknown => return None,
        QualitySource::Cam | QualitySource::Telesync | QualitySource::Telecine | QualitySource::Workprint => {
            "Cam"
        }
        QualitySource::Dvd => "Disk-SD",
        QualitySource::Television | QualitySource::TelevisionRaw => "TV",
        QualitySource::Web | QualitySource::WebRip => "Web",
        QualitySource::Bluray | QualitySource::BlurayRaw => "Disk-HD",
    };
    Some(class.to_string())
}

/// The source class of a word as providers write it: `WEB-DL`, `BluRay`, `HDTV`.
pub fn source_class_of_word(word: &str) -> Option<String> {
    let w = word.to_ascii_lowercase().replace(['-', '.', ' '], "");
    let class = match w.as_str() {
        "webdl" | "web" | "webrip" | "webdlrip" | "amzn" | "nf" | "dsnp" => "Web",
        "bluray" | "bdrip" | "brrip" | "bd" | "bdremux" | "hddvd" | "uhdbluray" | "bdmv" => "Disk-HD",
        "dvd" | "dvdrip" | "dvdscr" | "vhs" | "dvd5" | "dvd9" => "Disk-SD",
        "hdtv" | "tv" | "pdtv" | "sdtv" | "uhdtv" | "hdtvrip" | "tvrip" => "TV",
        "satrip" | "dvb" | "ppv" | "dvbrip" => "Air",
        "cam" | "ts" | "telesync" | "tc" | "telecine" | "hdcam" => "Cam",
        _ => return None,
    };
    Some(class.to_string())
}

pub fn normalize_video_codec(codec: &str) -> String {
    match codec.to_ascii_lowercase().replace(['.', '-', ' '], "").as_str() {
        "x264" | "h264" | "avc" | "avc1" => "H.264".into(),
        "x265" | "h265" | "hevc" | "hvc1" => "H.265".into(),
        "av1" => "AV1".into(),
        "vp9" => "VP9".into(),
        "xvid" | "mpeg4" => "Xvid".into(),
        "divx" => "DivX".into(),
        "mpeg2" | "mpeg2video" => "MPEG-2".into(),
        "vc1" => "VC-1".into(),
        _ => codec.to_string(),
    }
}

pub fn normalize_audio_codec(codec: &str) -> String {
    match codec.to_ascii_lowercase().replace(['.', ' '], "").as_str() {
        "dtsx" | "dts-x" | "dts:x" => "DTS:X".into(),
        "dts-hdma" | "dts-hd" | "dtshd" | "dtshdma" | "dts-hd ma" => "DTS-HD".into(),
        "dts" | "dts-es" | "dtses" => "DTS".into(),
        "truehd" | "dolbytruehd" | "truehdatmos" => "Dolby TrueHD".into(),
        "eac3" | "e-ac3" | "ddp" | "dd+" | "eac3atmos" => "Dolby Digital Plus".into(),
        "ac3" | "dd" => "Dolby Digital".into(),
        "aac" => "AAC".into(),
        "flac" => "FLAC".into(),
        "opus" => "Opus".into(),
        "mp3" => "MP3".into(),
        "pcm" | "lpcm" => "PCM".into(),
        _ => codec.to_string(),
    }
}

/// subliminal's `sanitize`: lower case, punctuation to spaces, apostrophes dropped.
pub fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\'' | '’' | '`' => {}
            '-' | ':' | '(' | ')' | '.' | ',' | '_' | '!' | '?' | '/' | '&' | '+' | '[' | ']' | '"' => {
                out.push(' ')
            }
            _ => out.extend(c.to_lowercase()),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// subliminal's `sanitize_release_group`: without brackets and their content, lower case.
pub fn sanitize_release_group(group: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in group.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.trim().to_lowercase()
}

/// Groups whose releases are the same video (subliminal's equivalent release groups).
pub fn equivalent_release_groups(group: &str) -> Vec<String> {
    const EQUIVALENT: &[&[&str]] = &[&["lol", "dimension"], &["asap", "immerse", "fleet"], &["avs", "sva"]];
    for set in EQUIVALENT {
        if set.contains(&group) {
            return set.iter().map(|s| s.to_string()).collect();
        }
    }
    vec![group.to_string()]
}

const OS_CHUNK: u64 = 64 * 1024;

/// The OpenSubtitles hash: the size plus the 64-bit little-endian words of the first and last
/// 64 KiB. Also BSPlayer's.
pub async fn opensubtitles_hash(fs: &Fs, path: &Path) -> Option<String> {
    let mut file = fs.open(path).await.ok()?;
    let size = file.metadata().await.ok()?.len();
    if size < OS_CHUNK * 2 {
        return None;
    }
    let mut hash = size;
    let mut buffer = vec![0u8; OS_CHUNK as usize];
    for start in [0, size - OS_CHUNK] {
        file.seek(std::io::SeekFrom::Start(start)).await.ok()?;
        file.read_exact(&mut buffer).await.ok()?;
        for word in buffer.as_chunks::<8>().0 {
            hash = hash.wrapping_add(u64::from_le_bytes(*word));
        }
    }
    Some(format!("{hash:016x}"))
}

/// NapiProjekt's hash: the MD5 of the first 10 MiB.
pub async fn napiprojekt_hash(fs: &Fs, path: &Path) -> Option<String> {
    use md5::Digest;
    let mut file = fs.open(path).await.ok()?;
    let mut buffer = Vec::with_capacity(10 * 1024 * 1024);
    (&mut file).take(10 * 1024 * 1024).read_to_end(&mut buffer).await.ok()?;
    Some(hex::encode(md5::Md5::digest(&buffer)))
}

/// Shooter's hash: the MD5s of four 4 KiB blocks spread over the file, joined by `;`.
pub async fn shooter_hash(fs: &Fs, path: &Path) -> Option<String> {
    use md5::Digest;
    let mut file = fs.open(path).await.ok()?;
    let size = file.metadata().await.ok()?.len();
    if size < 8192 {
        return None;
    }
    let mut parts = Vec::new();
    let mut buffer = vec![0u8; 4096];
    for offset in [4096, size / 3 * 2, size / 3, size - 8192] {
        file.seek(std::io::SeekFrom::Start(offset)).await.ok()?;
        file.read_exact(&mut buffer).await.ok()?;
        parts.push(hex::encode(md5::Md5::digest(&buffer)));
    }
    Some(parts.join(";"))
}
