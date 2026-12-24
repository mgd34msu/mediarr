//! Subtitle tracks inside media files: found with ffprobe (or mediainfo), taken out with
//! ffmpeg. Also where the programs are.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mediarr_fs::{Fs, Program};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::language::{Language, SubLang};

/// Finds a program: the path given (a file, or a folder holding it), else the `PATH`.
pub async fn find_program(fs: &Fs, configured: &str, name: &str) -> Option<PathBuf> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if let Ok(meta) = fs.metadata(&path).await {
            if meta.is_file() {
                return Some(path);
            }
            let inside = path.join(name);
            if fs.exists(&inside).await {
                return Some(inside);
            }
        }
        return None;
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if let Ok(meta) = fs.metadata(&candidate).await
            && meta.is_file()
        {
            return Some(candidate);
        }
    }
    None
}

/// One subtitle stream of a media file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stream {
    /// The stream index in the file.
    pub index: i32,
    pub codec: String,
    /// The language tag as the file has it (`eng`, `pt-BR`, `und`).
    pub language: String,
    pub title: String,
    pub forced: bool,
    pub hearing_impaired: bool,
    pub default: bool,
    /// The number of frames (events) the track says it has.
    pub frames: Option<u64>,
    /// Seconds the track says it lasts.
    pub duration: Option<f64>,
    /// The IETF tag, where Matroska has one.
    pub language_ietf: String,
}

/// What ffprobe found in a media file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    pub subtitles: Vec<Stream>,
    /// The language tags of the audio streams.
    pub audio: Vec<String>,
    pub duration: Option<f64>,
    pub fps: Option<f64>,
    /// Whether mediainfo was asked for the languages as well: what was kept with the other
    /// reader than the settings name is read again.
    #[serde(default)]
    pub mediainfo: bool,
}

/// The codecs that are text and can be taken out as such.
pub const TEXT_CODECS: &[&str] = &["ass", "ssa", "subrip", "srt", "webvtt", "mov_text", "text"];

pub fn is_text(codec: &str) -> bool {
    TEXT_CODECS.contains(&codec)
}

fn tag<'a>(stream: &'a Value, name: &str) -> &'a str {
    let tags = &stream["tags"];
    tags.get(name).or_else(|| tags.get(name.to_uppercase())).and_then(Value::as_str).unwrap_or_default()
}

fn hms(text: &str) -> Option<f64> {
    let mut seconds = 0.0;
    for part in text.trim().split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(seconds)
}

/// Reads the streams of a media file with ffprobe.
pub async fn probe(fs: &Fs, ffprobe: &Path, path: &Path) -> Result<Probe, String> {
    let program = Program::new()
        .args(["-v", "error", "-print_format", "json", "-show_streams", "-show_format"])
        .arg(path.as_os_str())
        .timeout(Duration::from_secs(120));
    let output = fs.run_reader(ffprobe, program).await.map_err(|e| format!("ffprobe did not run: {e}"))?;
    if !output.success() {
        return Err(format!("ffprobe failed: {}", output.stderr_text().trim()));
    }
    let data: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("ffprobe said something unreadable: {e}"))?;
    let mut probe = Probe {
        duration: data["format"]["duration"].as_str().and_then(|d| d.parse().ok()),
        ..Probe::default()
    };
    for stream in data["streams"].as_array().map(Vec::as_slice).unwrap_or_default() {
        match stream["codec_type"].as_str().unwrap_or_default() {
            "audio" => probe.audio.push(tag(stream, "language").to_string()),
            "video" if probe.fps.is_none() => {
                if stream["disposition"]["attached_pic"].as_i64() == Some(1) {
                    continue;
                }
                let rate =
                    stream["avg_frame_rate"].as_str().or(stream["r_frame_rate"].as_str()).unwrap_or_default();
                if let Some((n, d)) = rate.split_once('/')
                    && let (Ok(n), Ok(d)) = (n.parse::<f64>(), d.parse::<f64>())
                    && d > 0.0
                    && n > 0.0
                {
                    probe.fps = Some((n / d * 1000.0).round() / 1000.0);
                }
            }
            "subtitle" => {
                let disposition = &stream["disposition"];
                let title = tag(stream, "title").to_string();
                let lower = title.to_lowercase();
                let frames = ["NUMBER_OF_FRAMES", "NUMBER_OF_FRAMES-eng"]
                    .iter()
                    .find_map(|k| stream["tags"].get(*k).and_then(Value::as_str))
                    .and_then(|v| v.parse().ok());
                let duration = ["DURATION", "DURATION-eng", "duration"]
                    .iter()
                    .find_map(|k| stream["tags"].get(*k).and_then(Value::as_str))
                    .and_then(hms);
                probe.subtitles.push(Stream {
                    index: stream["index"].as_i64().unwrap_or_default() as i32,
                    codec: stream["codec_name"].as_str().unwrap_or_default().to_string(),
                    language: tag(stream, "language").to_string(),
                    forced: disposition["forced"].as_i64() == Some(1) || lower.contains("forced"),
                    hearing_impaired: disposition["hearing_impaired"].as_i64() == Some(1)
                        || says_hearing_impaired(&lower),
                    default: disposition["default"].as_i64() == Some(1),
                    title,
                    frames,
                    duration,
                    language_ietf: tag(stream, "language_ietf").to_string(),
                });
            }
            _ => {}
        }
    }
    Ok(probe)
}

/// Fills in the subtitle languages from mediainfo, which reads Matroska's IETF tags.
pub async fn refine_with_mediainfo(fs: &Fs, mediainfo: &Path, path: &Path, probe: &mut Probe) {
    let program = Program::new().arg("--Output=JSON").arg(path.as_os_str()).timeout(Duration::from_secs(120));
    let Ok(output) = fs.run_reader(mediainfo, program).await else { return };
    let Ok(data) = serde_json::from_slice::<Value>(&output.stdout) else { return };
    for track in data["media"]["track"].as_array().map(Vec::as_slice).unwrap_or_default() {
        if track["@type"].as_str() != Some("Text") {
            continue;
        }
        let (Some(order), Some(language)) = (
            track["StreamOrder"].as_str().and_then(|o| o.parse::<i32>().ok()),
            track["Language"].as_str().filter(|l| !l.is_empty()),
        ) else {
            continue;
        };
        if let Some(stream) = probe.subtitles.iter_mut().find(|s| s.index == order)
            && stream.language_ietf.is_empty()
        {
            stream.language_ietf = language.to_string();
        }
    }
}

/// The words of a track's title.
fn words(title: &str) -> Vec<&str> {
    title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect()
}

/// Whether a track's title, in lower case, marks it for the hearing impaired: `English SDH`,
/// `English [CC]`, but not `non-SDH`.
fn says_hearing_impaired(title: &str) -> bool {
    let words = words(title);
    (0..words.len()).any(|i| {
        let marked = matches!(words[i], "sdh" | "cc")
            || matches!(words[i..], ["hearing", "impaired", ..] | ["closed", "caption" | "captions", ..]);
        marked && !(i > 0 && matches!(words[i - 1], "non" | "no"))
    })
}

/// The regional variant a title names for a track tagged as plain Portuguese or Spanish, as
/// Bazarr reads it.
fn variant_in_title(code2: &str, title: &str) -> Option<&'static str> {
    let words = words(title);
    let any = |exact: &[&str], starts: &[&str]| {
        words.iter().any(|w| exact.contains(w) || starts.iter().any(|s| w.starts_with(s)))
    };
    match code2 {
        "pt" if any(&["br", "pb", "pob", "ptbr"], &["brasil", "brazil"]) => Some("pb"),
        "es" if any(&["419", "mx", "spl"], &["latin", "latam", "mexic", "méxic", "mejic", "argent"])
            || words.windows(2).any(|w| matches!(w, ["es" | "spa", "la"])) =>
        {
            Some("ea")
        }
        _ => None,
    }
}

/// The language of a stream as subtitles count it, with its forced and hearing-impaired
/// marks. Chinese is told apart by its IETF tag or its title, Brazilian Portuguese and Latin
/// American Spanish by their title when the tags name no region. `fallback` is the language of a
/// stream that has none.
pub fn stream_language(stream: &Stream, fallback: Option<Language>) -> Option<SubLang> {
    let ietf = stream.language_ietf.to_lowercase().replace('_', "-");
    let title = stream.title.to_lowercase();
    let language = if matches!(stream.language.as_str(), "chi" | "zho" | "zh") || ietf.starts_with("zh") {
        let traditional = ["zh-hant", "zh-tw", "hant", "zh-hk", "zh-mo"].iter().any(|m| ietf.contains(m))
            || ["traditional", "big5", "繁", "zht", "cantonese", "hong kong"]
                .iter()
                .any(|m| title.contains(m));
        Language::from_code2(if traditional { "zt" } else { "zh" })
    } else if stream.language.is_empty() || stream.language == "und" {
        fallback
    } else {
        let tagged = Language::parse(&stream.language);
        let found = match (tagged, Language::parse(&ietf)) {
            (Some(t), Some(i)) if i.official_code2() == t.code2 => Some(i),
            (Some(t), _) => Some(t),
            (None, other) => other,
        };
        // Many releases name the variant in the track's title only.
        let region_tagged = ietf.contains('-') || stream.language.contains(['-', '_']);
        found.map(|found| {
            (!region_tagged)
                .then(|| variant_in_title(found.code2, &title))
                .flatten()
                .and_then(Language::from_code2)
                .unwrap_or(found)
        })
    }?;
    // The title is read again here: what was probed earlier may not have it.
    let hi = stream.hearing_impaired || says_hearing_impaired(&title);
    Some(SubLang::new(language, stream.forced, hi && !stream.forced))
}

/// The ffmpeg output format for a text subtitle codec, and the file extension it is kept with.
pub fn output_format(codec: &str) -> (&'static str, &'static str) {
    match codec {
        "ass" | "ssa" => ("ass", "ass"),
        "webvtt" => ("webvtt", "vtt"),
        _ => ("srt", "srt"),
    }
}

/// Takes a text subtitle track out of a media file, through ffmpeg's standard output.
pub async fn extract(
    fs: &Fs,
    ffmpeg: &Path,
    path: &Path,
    index: i32,
    codec: &str,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    if !is_text(codec) {
        return Err(format!("{codec} subtitles are pictures; only text subtitles can be taken out"));
    }
    let (format, _) = output_format(codec);
    let program = Program::new()
        .args(["-nostdin", "-hide_banner", "-v", "error", "-i"])
        .arg(path.as_os_str())
        .args([
            "-map".to_string(),
            format!("0:{index}"),
            "-f".to_string(),
            format.to_string(),
            "pipe:1".to_string(),
        ])
        .timeout(timeout);
    let output = fs.run_program(ffmpeg, program).await.map_err(|e| format!("ffmpeg did not run: {e}"))?;
    if !output.success() || output.stdout.is_empty() {
        return Err(format!("ffmpeg could not take out track {index}: {}", output.stderr_text().trim()));
    }
    Ok(output.stdout)
}

/// The containers whose times count from a clock of their own. ffmpeg takes for their start the
/// first packet of the streams it is told to read.
const CLOCKED: &[&str] = &["ts", "m2ts", "mts", "m2t", "tp", "trp", "mpg", "mpeg", "vob"];

/// The loudness of a media file's speech band in 10 ms frames (decibels), from one audio
/// track (`ordinal`: the n-th audio stream; the first when none is given).
pub async fn speech_energy(
    fs: &Fs,
    ffmpeg: &Path,
    path: &Path,
    ordinal: Option<usize>,
    timeout: Duration,
) -> Result<Vec<f32>, String> {
    const RATE: usize = 2000;
    const FRAME: usize = RATE / 100;
    let map = format!("0:a:{}", ordinal.unwrap_or(0));
    let mut program = Program::new()
        .args(["-nostdin", "-hide_banner", "-v", "error", "-i"])
        .arg(path.as_os_str())
        .args([
            "-map",
            &map,
            "-vn",
            "-sn",
            // The audio can start after the video does. The gap is filled with silence, so that
            // the first sample is at the start of the file, where subtitle times count from.
            "-af",
            "aresample=async=1:first_pts=0,highpass=f=150,lowpass=f=900",
            "-ac",
            "1",
            "-ar",
            "2000",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .timeout(timeout);
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if CLOCKED.contains(&extension.as_str()) {
        // The video is read along and thrown away, so that the start is the video's when the
        // audio comes later.
        program = program.args(["-map", "0:v:0?", "-c", "copy", "-f", "null", "-"]);
    }
    let output = fs.run_program(ffmpeg, program).await.map_err(|e| format!("ffmpeg did not run: {e}"))?;
    if !output.success() {
        return Err(format!("ffmpeg could not decode the audio: {}", output.stderr_text().trim()));
    }
    Ok(output
        .stdout
        .chunks(FRAME * 2)
        .map(|frame| {
            let samples = frame.as_chunks::<2>().0.iter().map(|b| f64::from(i16::from_le_bytes(*b)));
            let (sum, n) = samples.fold((0.0, 0usize), |(s, n), v| (s + v * v, n + 1));
            let rms = if n == 0 { 0.0 } else { (sum / n as f64).sqrt() };
            (20.0 * (rms.max(1.0) / 32768.0).log10()) as f32
        })
        .collect())
}

/// Leaves out tracks that are likely incomplete: shorter than 80% of the file, or with less
/// than a third of the events of the fullest track in the same language. Forced tracks stay.
pub fn drop_incomplete(
    streams: Vec<(Stream, SubLang)>,
    file_duration: Option<f64>,
) -> Vec<(Stream, SubLang)> {
    let most = |code: &str| {
        streams
            .iter()
            .filter(|(_, l)| !l.forced && l.language.code2 == code)
            .filter_map(|(s, _)| s.frames)
            .max()
            .unwrap_or(0)
    };
    let mut keep = Vec::new();
    for (stream, lang) in &streams {
        if lang.forced {
            keep.push((stream.clone(), *lang));
            continue;
        }
        if let (Some(track), Some(file)) = (stream.duration, file_duration) {
            if track >= file * 0.8 {
                keep.push((stream.clone(), *lang));
            }
            continue;
        }
        let max = most(lang.language.code2);
        if max > 0 && stream.frames.is_some_and(|f| f < max / 3) {
            continue;
        }
        keep.push((stream.clone(), *lang));
    }
    keep
}
