//! What is inside a media file: its streams, as `ffprobe` reports them (upstream's
//! `VideoFileInfoReader` and `MediaInfoFormatter`).
//!
//! The program is found where the media management settings say, or else on the `PATH`; when
//! there is none, files simply have no media information. It is started through the
//! filesystem gate, which lets it run in safe mode too: it only reads.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mediarr_fs::{Fs, Program};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

/// The version of the analysis; files analysed by an older one are analysed again.
pub const SCHEMA_REVISION: i32 = 4;

/// What is in a media file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaInfo {
    pub schema_revision: i32,
    /// `matroska,webm`, `mov,mp4,m4a,3gp,3g2,mj2`...
    pub container: Option<String>,
    /// The codec as ffprobe names it: `h264`, `hevc`, `av1`.
    pub video_format: Option<String>,
    /// As names show it: `h264`, `x265`, `AV1`; see [`video_codec_name`].
    pub video_codec: Option<String>,
    pub video_codec_id: Option<String>,
    pub video_profile: Option<String>,
    pub video_bitrate: Option<i64>,
    pub video_bit_depth: Option<i32>,
    pub video_multi_view_count: i32,
    pub video_color_primaries: Option<String>,
    pub video_transfer_characteristics: Option<String>,
    /// `HDR` or none.
    pub video_dynamic_range: Option<String>,
    /// `DV`, `HDR10`, `HDR10Plus`, `HLG`, `DV HDR10`...
    pub video_dynamic_range_type: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub video_fps: Option<f64>,
    /// `Progressive`, `Interlaced`.
    pub scan_type: Option<String>,
    pub audio_format: Option<String>,
    /// As names show it: `DTS-HD MA`, `TrueHD Atmos`, `EAC3`.
    pub audio_codec: Option<String>,
    pub audio_profile: Option<String>,
    pub audio_bitrate: Option<i64>,
    pub audio_channels: Option<f64>,
    pub audio_stream_count: i32,
    pub audio_sample_rate: Option<i32>,
    pub audio_bits_per_sample: Option<i32>,
    /// ISO 639-2 codes, one per audio stream.
    pub audio_languages: Vec<String>,
    /// ISO 639-2 codes, one per subtitle stream.
    pub subtitles: Vec<String>,
    /// Seconds.
    pub run_time: Option<f64>,
    pub title: Option<String>,
}

impl MediaInfo {
    /// The summary announcements carry.
    pub fn summary(&self) -> crate::announce::MediaInfoSummary {
        crate::announce::MediaInfoSummary {
            video_codec: self.video_codec.clone(),
            video_dynamic_range: self
                .video_dynamic_range_type
                .clone()
                .or_else(|| self.video_dynamic_range.clone()),
            audio_codec: self.audio_codec.clone(),
            audio_channels: self.audio_channels,
            audio_languages: self.audio_languages.clone(),
            subtitles: self.subtitles.clone(),
            width: self.width,
            height: self.height,
        }
    }

    /// The resolution class of the picture, for naming: `2160p`, `1080p`...
    pub fn resolution(&self) -> Option<String> {
        let (w, h) = (self.width?, self.height?);
        let name = if w >= 3200 || h >= 2100 {
            "2160p"
        } else if w >= 1800 || h >= 1000 {
            "1080p"
        } else if w >= 1200 || h >= 700 {
            "720p"
        } else if h >= 560 {
            "576p"
        } else if h >= 400 {
            "480p"
        } else {
            return None;
        };
        Some(name.to_string())
    }
}

/// Where a program that only reads is: the configured path (a file, or a folder holding
/// it), else on the `PATH`. `base` is its name without an extension.
pub fn locate_program(base: &str, configured: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{base}.exe") } else { base.to_string() };
    let exe = exe.as_str();
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if path.is_dir() {
            let inside = path.join(exe);
            return inside.is_file().then_some(inside);
        }
        return path.is_file().then_some(path);
    }
    on_path(exe)
}

/// Finds ffprobe and reads media files with it.
#[derive(Debug, Clone)]
pub struct MediaAnalyzer {
    fs: Fs,
}

fn on_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(name)).find(|candidate| candidate.is_file())
}

impl MediaAnalyzer {
    pub fn new(fs: Fs) -> Self {
        Self { fs }
    }

    /// Where ffprobe is: the configured path (a file, or a folder holding it), else on the
    /// `PATH`.
    pub fn locate(configured: &str) -> Option<PathBuf> {
        locate_program("ffprobe", configured)
    }

    /// Analyses a file; `None` when ffprobe is not there or cannot read the file.
    pub async fn analyze(&self, configured: &str, file: &Path) -> Option<MediaInfo> {
        let program = Self::locate(configured)?;
        let mut probe = self.probe(&program, file, &["-show_format", "-show_streams"]).await?;
        // HDR10+ is marked on the frames and not in the header of the stream, so for a
        // picture that may be it the first frame is read as well.
        if let Some(picture) = pq_picture(&probe) {
            let stream = format!("v:{picture}");
            let first = ["-show_frames", "-read_intervals", "%+#1", "-select_streams", &stream];
            if let Some(frames) = self.probe(&program, file, &first).await {
                add_frame_data(&mut probe, picture, &frames);
            }
        }
        let mut info = from_probe(&probe);
        // A download still has the name of its release.
        let name = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        info.video_codec = video_codec_name(&info, &name);
        Some(info)
    }

    /// What ffprobe says of a file when asked to `show` something of it.
    async fn probe(&self, program: &Path, file: &Path, show: &[&str]) -> Option<Value> {
        let spec = Program::new()
            .args(["-v", "error", "-print_format", "json"])
            .args(show)
            .arg(file.as_os_str())
            .timeout(Duration::from_secs(60));
        let output = match self.fs.run_reader(program, spec).await {
            Ok(output) if output.success() => output,
            Ok(output) => {
                tracing::debug!(file = %file.display(), error = %output.stderr_text(), "ffprobe could not read a file");
                return None;
            }
            Err(error) => {
                tracing::debug!(file = %file.display(), %error, "ffprobe could not be run");
                return None;
            }
        };
        serde_json::from_slice(&output.stdout).ok()
    }
}

/// Whether a video stream is the picture and not a cover, which comes as a video stream too.
fn is_picture(stream: &Value) -> bool {
    stream.get("disposition").and_then(|d| d.get("attached_pic")).and_then(Value::as_i64) != Some(1)
}

fn is_video(stream: &Value) -> bool {
    text(stream, "codec_type").as_deref() == Some("video")
}

/// Which of the video streams the picture is, counted from 0, when it uses the transfer
/// function of HDR10 and HDR10+ (PQ).
fn pq_picture(probe: &Value) -> Option<usize> {
    let streams = probe.get("streams").and_then(Value::as_array)?;
    let (number, picture) =
        streams.iter().filter(|s| is_video(s)).enumerate().find(|(_, s)| is_picture(s))?;
    (text(picture, "color_transfer").as_deref() == Some("smpte2084")).then_some(number)
}

/// Adds what the first frame says of the picture to what the header of its stream says.
fn add_frame_data(probe: &mut Value, picture: usize, frames: &Value) {
    let Some(found) = frames.pointer("/frames/0/side_data_list").and_then(Value::as_array) else { return };
    let Some(streams) = probe.get_mut("streams").and_then(Value::as_array_mut) else { return };
    let Some(stream) = streams.iter_mut().filter(|s| is_video(s)).nth(picture) else { return };
    let Some(stream) = stream.as_object_mut() else { return };
    let list = stream.entry("side_data_list").or_insert_with(|| Value::Array(Vec::new()));
    if let Some(list) = list.as_array_mut() {
        list.extend(found.iter().cloned());
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn number(value: &Value, key: &str) -> Option<f64> {
    match value.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Bits per second of a stream. Matroska files have them in a tag and not in the stream.
fn bitrate(stream: &Value) -> Option<i64> {
    let tagged = || {
        let tags = stream.get("tags")?;
        number(tags, "BPS").or_else(|| number(tags, "BPS-eng"))
    };
    number(stream, "bit_rate").or_else(tagged).map(|bits| bits as i64)
}

/// Whether the picture is marked as holding one view for each eye.
fn is_stereo(stream: &Value) -> bool {
    stream.get("tags").and_then(|tags| text(tags, "stereo_mode")).is_some_and(|mode| mode != "mono")
}

fn rate(value: &str) -> Option<f64> {
    let (num, den) = value.split_once('/')?;
    let (num, den): (f64, f64) = (num.parse().ok()?, den.parse().ok()?);
    (den > 0.0).then(|| (num / den * 1000.0).round() / 1000.0)
}

fn language(stream: &Value) -> Option<String> {
    let tags = stream.get("tags")?;
    text(tags, "language").or_else(|| text(tags, "LANGUAGE")).filter(|l| l != "und")
}

/// The video codec as names show it, going by the release the file came from: its scene name,
/// or the name the file was downloaded with. An H.264 or H.265 stream does not say whether it
/// is an x264 or x265 encode, so the name is the one the release uses, and `h264` or `h265`
/// when it says neither.
pub fn video_codec_name(info: &MediaInfo, release_name: &str) -> Option<String> {
    match &info.video_format {
        Some(format) => Some(video_codec(
            format,
            info.video_profile.as_deref(),
            info.video_codec_id.as_deref(),
            release_name,
        )),
        None => info.video_codec.clone(),
    }
}

/// The first of the spellings the release name has, else the last of them.
fn spelled(release_name: &str, spellings: [&str; 3]) -> String {
    let name = release_name.to_lowercase();
    let found = spellings.iter().find(|spelling| name.contains(&spelling.to_lowercase()));
    found.unwrap_or(&spellings[2]).to_string()
}

/// Upstream's `MediaInfoFormatter.FormatVideoCodec`.
fn video_codec(format: &str, profile: Option<&str>, codec_tag: Option<&str>, release_name: &str) -> String {
    let tag = codec_tag.unwrap_or_default().to_ascii_lowercase();
    match format.to_ascii_lowercase().as_str() {
        "h264" | "avc" if tag == "x264" => "x264".into(),
        "h264" | "avc" => spelled(release_name, ["AVC", "x264", "h264"]),
        "hevc" | "h265" if tag == "x265" => "x265".into(),
        "hevc" | "h265" => spelled(release_name, ["HEVC", "x265", "h265"]),
        "av1" => "AV1".into(),
        "vp9" => "VP9".into(),
        "vp8" => "VP8".into(),
        "mpeg2video" => "MPEG2".into(),
        "mpeg1video" => "MPEG".into(),
        "vc1" => "VC1".into(),
        "wmv3" | "wmv2" | "wmv1" => "WMV".into(),
        "mpeg4" => match tag.as_str() {
            "xvid" => "XviD".into(),
            "divx" | "dx50" | "div3" => "DivX".into(),
            _ => match profile {
                Some(p) if p.to_ascii_lowercase().contains("advanced simple") => "XviD".into(),
                _ => "MPEG4".into(),
            },
        },
        "msmpeg4v3" | "msmpeg4v2" => "DivX".into(),
        "theora" => "Theora".into(),
        "prores" => "ProRes".into(),
        other => other.to_ascii_uppercase(),
    }
}

/// Upstream's `MediaInfoFormatter.FormatAudioCodec`.
fn audio_codec(format: &str, profile: Option<&str>) -> String {
    let profile = profile.unwrap_or("").to_ascii_lowercase();
    match format.to_ascii_lowercase().as_str() {
        // The whole name of the profile: `DTS-HD MA + DTS:X` is DTS-X and `DTS Express` is not.
        "dts" => match profile.as_str() {
            "dts:x" | "dts-hd ma + dts:x" | "dts-hd ma + dts:x imax" => "DTS-X",
            "dts-hd ma" => "DTS-HD MA",
            "dts-hd hra" => "DTS-HD HRA",
            "dts-es" => "DTS-ES",
            "dts express" => "DTS Express",
            "dts 96/24" => "DTS 96/24",
            _ => "DTS",
        }
        .into(),
        "truehd" if profile.contains("atmos") => "TrueHD Atmos".into(),
        "truehd" => "TrueHD".into(),
        "eac3" if profile.contains("atmos") => "EAC3 Atmos".into(),
        "eac3" => "EAC3".into(),
        "ac3" => "AC3".into(),
        "aac" if profile.contains("xhe") => "xHE-AAC".into(),
        "aac" if profile.contains("he") => "HE-AAC".into(),
        "aac" => "AAC".into(),
        "mp3" => "MP3".into(),
        "mp2" => "MP2".into(),
        "flac" => "FLAC".into(),
        "opus" => "Opus".into(),
        "vorbis" => "Vorbis".into(),
        "alac" => "ALAC".into(),
        "wmav2" | "wmav1" | "wmapro" => "WMA".into(),
        f if f.starts_with("pcm") => "PCM".into(),
        other => other.to_ascii_uppercase(),
    }
}

fn channels(stream: &Value) -> Option<f64> {
    if let Some(layout) = text(stream, "channel_layout") {
        let layout = layout.split('(').next().unwrap_or("").trim().to_string();
        let parsed = match layout.as_str() {
            "mono" => Some(1.0),
            "stereo" => Some(2.0),
            "2.1" => Some(2.1),
            "quad" | "4.0" => Some(4.0),
            "5.0" => Some(5.0),
            "5.1" => Some(5.1),
            "6.1" => Some(6.1),
            "7.1" => Some(7.1),
            _ => None,
        };
        if parsed.is_some() {
            return parsed;
        }
    }
    let n = number(stream, "channels")?;
    Some(match n as i64 {
        6 => 5.1,
        7 => 6.1,
        8 => 7.1,
        other => other as f64,
    })
}

/// Upstream's `GetHdrFormat`.
fn dynamic_range(stream: &Value) -> (Option<String>, Option<String>) {
    let transfer = text(stream, "color_transfer").unwrap_or_default();
    let primaries = text(stream, "color_primaries").unwrap_or_default();
    let side: Vec<(String, &Value)> = stream
        .get("side_data_list")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|s| Some((text(s, "side_data_type")?, s))).collect())
        .unwrap_or_default();
    let has = |marks: &[&str]| side.iter().any(|(kind, _)| marks.iter().any(|mark| kind.contains(mark)));
    let dolby = side.iter().find(|(kind, _)| kind.contains("DOVI")).map(|(_, record)| *record);
    let hdr10_plus = has(&["HDR Dynamic Metadata", "2094-40"]);
    // What HDR10 adds to the PQ transfer function: the data of the mastering display or of
    // the light level of the content.
    let mastered = has(&["Mastering display metadata", "Content light level metadata"]);
    let pq = transfer == "smpte2084";
    let hlg = transfer == "arib-std-b67";
    let wide = primaries == "bt2020";
    let kind = if let Some(record) = dolby {
        // What a player without Dolby Vision gets to see of it.
        Some(match number(record, "dv_bl_signal_compatibility_id").map(|id| id as i64) {
            Some(1 | 6) if hdr10_plus => "DV HDR10Plus",
            Some(1 | 6) => "DV HDR10",
            Some(2) => "DV SDR",
            Some(4) => "DV HLG",
            _ => "DV",
        })
    } else if hdr10_plus {
        Some("HDR10Plus")
    } else if pq {
        Some(if wide && mastered { "HDR10" } else { "PQ" })
    } else if hlg {
        Some("HLG")
    } else {
        None
    };
    (kind.map(|_| "HDR".to_string()), kind.map(str::to_string))
}

/// Media information from ffprobe's JSON.
pub fn from_probe(probe: &Value) -> MediaInfo {
    let streams: Vec<&Value> =
        probe.get("streams").and_then(Value::as_array).map(|s| s.iter().collect()).unwrap_or_default();
    let of = |kind: &str| -> Vec<&Value> {
        streams.iter().copied().filter(|s| text(s, "codec_type").as_deref() == Some(kind)).collect()
    };
    // Cover pictures come as video streams; the first real one is the picture.
    let video = of("video").into_iter().find(|s| is_picture(s));
    let audio = of("audio");
    let subtitles = of("subtitle");
    let format = probe.get("format").cloned().unwrap_or(Value::Null);
    let mut info = MediaInfo { schema_revision: SCHEMA_REVISION, ..MediaInfo::default() };
    info.container = text(&format, "format_name");
    info.run_time = number(&format, "duration");
    info.title = format.get("tags").and_then(|t| text(t, "title"));
    if let Some(video) = video {
        let codec = text(video, "codec_name").unwrap_or_default();
        info.video_profile = text(video, "profile");
        info.video_codec_id = text(video, "codec_tag_string");
        info.video_codec =
            Some(video_codec(&codec, info.video_profile.as_deref(), info.video_codec_id.as_deref(), ""));
        info.video_format = Some(codec);
        info.width = number(video, "width").map(|w| w as i32);
        info.height = number(video, "height").map(|h| h as i32);
        info.video_bitrate = bitrate(video);
        info.video_bit_depth = number(video, "bits_per_raw_sample").map(|b| b as i32).or_else(|| {
            text(video, "pix_fmt").map(|p| {
                if p.contains("10") {
                    10
                } else if p.contains("12") {
                    12
                } else {
                    8
                }
            })
        });
        info.video_fps = text(video, "avg_frame_rate")
            .and_then(|r| rate(&r))
            .or_else(|| text(video, "r_frame_rate").and_then(|r| rate(&r)));
        info.scan_type = text(video, "field_order")
            .map(|f| if f == "progressive" { "Progressive".into() } else { "Interlaced".into() });
        info.video_color_primaries = text(video, "color_primaries");
        info.video_transfer_characteristics = text(video, "color_transfer");
        let (range, kind) = dynamic_range(video);
        info.video_dynamic_range = range;
        info.video_dynamic_range_type = kind;
        info.video_multi_view_count = if is_stereo(video) { 2 } else { 1 };
    }
    info.audio_stream_count = audio.len() as i32;
    if let Some(first) = audio.first() {
        let format_name = text(first, "codec_name").unwrap_or_default();
        info.audio_profile = text(first, "profile");
        info.audio_codec = Some(audio_codec(&format_name, info.audio_profile.as_deref()));
        info.audio_format = Some(format_name);
        info.audio_bitrate = bitrate(first);
        info.audio_channels = channels(first);
        info.audio_sample_rate = number(first, "sample_rate").map(|r| r as i32);
        info.audio_bits_per_sample = number(first, "bits_per_raw_sample")
            .or_else(|| number(first, "bits_per_sample"))
            .map(|b| b as i32)
            .filter(|b| *b > 0);
    }
    info.audio_languages = audio.iter().filter_map(|s| language(s)).collect();
    info.subtitles = subtitles.iter().filter_map(|s| language(s)).collect();
    info
}
