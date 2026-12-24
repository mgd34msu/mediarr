//! Embedded subtitles: the text subtitle tracks inside the media file itself, taken out with
//! ffmpeg.

use std::time::Duration;

use serde_json::json;

use super::{Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::embedded;
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::score;
use crate::video::Video;

pub struct Embedded;

const CODECS: &[(&str, &str)] =
    &[("ass", "ASS"), ("subrip", "SubRip"), ("webvtt", "WebVTT"), ("mov_text", "MP4 (mov_text)")];

#[async_trait::async_trait]
impl Provider for Embedded {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("embeddedsubtitles", "Embedded Subtitles", "")
            .describe("Embedded subtitles from the media file itself, taken out with ffmpeg")
            .fields(vec![
                F::chips(
                    "included_codecs",
                    "Allowed codecs (subrip, ass, webvtt, mov_text); empty allows all",
                )
                .with_default(json!(CODECS.iter().map(|(c, _)| *c).collect::<Vec<_>>())),
                F::number("timeout", "Extraction timeout in seconds", 600),
                F::switch(
                    "hi_fallback",
                    "Use HI subtitles as a fallback (don't enable it if you have a HI language profile)",
                    false,
                ),
                F::switch(
                    "unknown_as_fallback",
                    "Use subtitles with unknown info/language as fallback language",
                    false,
                ),
                F::text("fallback_lang", "Fallback language").with_default(json!("en")),
                F::switch("use_mediainfo", "Use mediainfo to refine language detection", false),
                F::switch(
                    "prefer_embedded",
                    "Prefer embedded subtitles over others from the same language",
                    false,
                ),
            ])
            .hashes(&[])
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        if video.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("strm")) {
            return Ok(Vec::new());
        }
        let ffprobe = cx.tools.ffprobe.clone().ok_or_else(|| cx.config_error("ffprobe was not found"))?;
        // What fails here or in the download concerns this one file, so the provider is not
        // paused for the others.
        let mut probe = embedded::probe(&cx.fs, &ffprobe, &video.path)
            .await
            .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
        if cx.flag("use_mediainfo")
            && let Some(mediainfo) = &cx.tools.mediainfo
        {
            embedded::refine_with_mediainfo(&cx.fs, mediainfo, &video.path, &mut probe).await;
        }
        let codecs = {
            let listed = cx.list("included_codecs");
            if listed.is_empty() { CODECS.iter().map(|(c, _)| c.to_string()).collect() } else { listed }
        };
        let fallback = if cx.flag("unknown_as_fallback") {
            Language::from_code2(&cx.text("fallback_lang")).or_else(|| Language::from_code2("en"))
        } else {
            None
        };
        let mut streams: Vec<(embedded::Stream, SubLang)> = Vec::new();
        let mut untagged = Vec::new();
        for stream in &probe.subtitles {
            let codec = if stream.codec == "srt" { "subrip" } else { stream.codec.as_str() };
            if !codecs.iter().any(|c| c == codec) || !embedded::is_text(&stream.codec) {
                continue;
            }
            let Some(lang) = embedded::stream_language(stream, fallback) else { continue };
            let unknown = stream.language.is_empty() || stream.language == "und";
            if unknown {
                untagged.push((stream.clone(), lang));
            } else {
                streams.push((stream.clone(), lang));
            }
        }
        // A track with no language counts only where no other track has the same marks, also
        // one that comes after it in the file.
        for (stream, lang) in untagged {
            if !streams
                .iter()
                .any(|(_, l)| l.language == lang.language && l.forced == lang.forced && l.hi == lang.hi)
            {
                streams.push((stream, lang));
            }
        }
        let mut streams = embedded::drop_incomplete(streams, probe.duration);
        if cx.flag("hi_fallback") {
            for wanted in languages {
                let same: Vec<usize> = streams
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, l))| {
                        l.language.code3 == wanted.language.code3 && l.forced == wanted.forced
                    })
                    .map(|(i, _)| i)
                    .collect();
                if !same.is_empty() && same.iter().all(|i| streams[*i].1.hi) {
                    for i in same {
                        streams[i].1.hi = false;
                    }
                }
            }
        }
        let only_forced = languages.iter().all(|l| l.forced);
        let also_forced = languages.iter().any(|l| l.forced);
        // With the preference on, a track of the file counts as matching in every respect, which
        // puts it before other subtitles of the same score.
        let preferred: &[&str] = match (cx.flag("prefer_embedded"), video.is_movie()) {
            (false, _) => &[],
            (true, true) => score::MOVIE_KEYS,
            (true, false) => score::EPISODE_KEYS,
        };
        let stem = video.stem();
        let mut out = Vec::new();
        for (stream, lang) in streams {
            if !languages.iter().any(|l| l.language == lang.language) {
                continue;
            }
            if only_forced && !lang.forced {
                continue;
            }
            if lang.forced && !also_forced {
                continue;
            }
            let suffix = match (lang.forced, lang.hi) {
                (true, _) => format!("{}.forced", lang.language.code2),
                (false, true) => format!("{}.hi", lang.language.code2),
                _ => lang.language.code2.to_string(),
            };
            let mut found =
                Found::new(self.info().key, format!("{}_{}", video.path.display(), stream.index), lang)
                    .release(format!("{stem}.{suffix}"))
                    .link(video.path.display().to_string())
                    .matched(&["hash"])
                    .matched(preferred)
                    .data(json!({"index": stream.index, "codec": stream.codec}));
            found.hi_verifiable = true;
            if lang.hi {
                found = found.matched(&["hearing_impaired"]);
            }
            out.push(found);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let ffmpeg = cx.tools.ffmpeg.clone().ok_or_else(|| cx.config_error("ffmpeg was not found"))?;
        let index = found.data.get("index").and_then(|v| v.as_i64()).unwrap_or_default() as i32;
        let codec = found.data_str("codec");
        let path = std::path::PathBuf::from(found.page_link.clone().unwrap_or_default());
        let timeout = Duration::from_secs(cx.number("timeout", 600.0).max(30.0) as u64);
        embedded::extract(&cx.fs, &ffmpeg, &path, index, &codec, timeout)
            .await
            .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        match (&cx.tools.ffprobe, &cx.tools.ffmpeg) {
            (Some(probe), Some(mpeg)) => {
                Ok(format!("ffprobe at {} and ffmpeg at {}", probe.display(), mpeg.display()))
            }
            (None, _) => {
                Err(cx.config_error("ffprobe was not found; set its path under Subtitles › General"))
            }
            (_, None) => Err(cx.config_error("ffmpeg was not found; set its path under Subtitles › General")),
        }
    }
}
