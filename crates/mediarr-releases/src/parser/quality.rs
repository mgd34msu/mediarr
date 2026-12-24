//! Quality parsing: Radarr's, Sonarr's and Lidarr's `QualityParser`, with the
//! `QualityFinder` of each.

use super::common::{contains_ignore_case, path_extension, quality_for_extension, re};
use super::netre::{CS, I, IX};
use crate::kind::ReleaseKind;
use crate::quality::{
    self, DetectionSource, Modifier, Quality, QualityModel, QualitySource, episode as e, movie as m,
    music as a,
};

/// The quality a name gives a release of the kind.
pub fn parse_quality(kind: ReleaseKind, name: &str) -> QualityModel {
    match kind {
        ReleaseKind::Movie => parse_video(VideoRules::Radarr, name),
        ReleaseKind::Episode => parse_video(VideoRules::Sonarr, name),
        ReleaseKind::Music => parse_audio_quality(name, None, 0, 0),
    }
}

/// The quality of the name alone, without the extension fallback (`ParseQualityName`).
pub(crate) fn parse_quality_name(kind: ReleaseKind, name: &str) -> QualityModel {
    match kind {
        ReleaseKind::Movie => parse_video_name(VideoRules::Radarr, name),
        ReleaseKind::Episode => parse_video_name(VideoRules::Sonarr, name),
        ReleaseKind::Music => parse_audio_quality(name, None, 0, 0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VideoRules {
    Radarr,
    Sonarr,
}

impl VideoRules {
    fn kind(self) -> ReleaseKind {
        match self {
            VideoRules::Radarr => ReleaseKind::Movie,
            VideoRules::Sonarr => ReleaseKind::Episode,
        }
    }
}

re!(
    RADARR_SOURCE,
    IX,
    r"\b(?:
        (?<bluray>M?Blu[-_. ]?Ray|HD[-_. ]?DVD|BD(?!$)|UHD2?BD|BDISO|BDMux|BD25|BD50|BR[-_. ]?DISK)|
        (?<webdl>WEB[-_. ]?DL(?:mux)?|AmazonHD|AmazonSD|iTunesHD|MaxdomeHD|NetflixU?HD|WebHD|HBOMaxHD|DisneyHD|[. ]WEB[. ](?:[xh][ .]?26[456]|AVC|HEVC|DDP?5[. ]1)|[. ](?-i:WEB)$|(?:\d{3,4}0p)[-. ](?:Hybrid[-_. ]?)?WEB[-. ]|[-. ]WEB[-. ]\d{3,4}0p|\b\s\/\sWEB\s\/\s\b|(?:AMZN|NF|DP)[. -]WEB[. -](?!Rip))|
        (?<webrip>WebRip|Web-Rip|WEBMux)|
        (?<hdtv>HDTV)|
        (?<bdrip>BDRip|BDLight|HD[-_. ]?DVDRip|UHDBDRip)|
        (?<brrip>BRRip)|
        (?<dvdr>\d?x?M?DVD-?[R59])|
        (?<dvd>DVD(?!-R)|DVDRip|xvidvd)|
        (?<dsr>WS[-_. ]DSR|DSR)|
        (?<regional>R[0-9]{1}|REGIONAL)|
        (?<scr>SCR|SCREENER|DVDSCR|DVDSCREENER)|
        (?<ts>TS[-_. ]|TELESYNCH?|HD-TS|HDTS|PDVD|TSRip|HDTSRip)|
        (?<tc>TC|TELECINE|HD-TC|HDTC)|
        (?<cam>CAMRIP|(?:NEW)?CAM|HD-?CAM(?:Rip)?|HQCAM)|
        (?<wp>WORKPRINT|WP)|
        (?<pdtv>PDTV)|
        (?<sdtv>SDTV)|
        (?<tvrip>TVRip)
        )(?:\b|$|[ .])"
);

re!(
    SONARR_SOURCE,
    IX,
    r"\b(?:
        (?<bluray>BluRay|Blu-Ray|HD-?DVD|BDMux|BD(?!$))|
        (?<webdl>WEB[-_. ]DL(?:mux)?|WEBDL|AmazonHD|AmazonSD|iTunesHD|MaxdomeHD|NetflixU?HD|WebHD|HBOMaxHD|DisneyHD|[. ]WEB[. ](?:[xh][ .]?26[456]|AVC|HEVC|EAC3|DDP?[ .]?5[. ]1)|[. ](?-i:WEB)$|(?:720|1080|2160)p[-. ]WEB[-. ]|[-. ]WEB[-. ](?:720|1080|2160)p|\b\s\/\sWEB\s\/\s\b|(?:AMZN|ATVP|DP|NF)[. -]WEB[. -](?!Rip))|
        (?<webrip>WebRip|Web-Rip|WEBMux)|
        (?<hdtv>HDTV)|
        (?<bdrip>BDRip|BDLight)|
        (?<brrip>BRRip)|
        (?<dvd>DVD|DVDRip|NTSC|PAL|xvidvd)|
        (?<dsr>WS[-_. ]DSR|DSR)|
        (?<pdtv>PDTV)|
        (?<sdtv>SDTV)|
        (?<tvrip>TVRip)
        )(?:\b|$|[ .])"
);

re!(RAW_HD, I, r"\b(?<rawhd>RawHD|Raw[-_. ]HD)\b");
re!(MPEG2, CS, r"\b(?<mpeg2>MPEG[-_. ]?2)\b");
re!(
    BRDISK,
    I,
    r"^(?!.*\b((?<!HD[._ -]|HD)DVD|BDRip|720p|MKV|XviD|WMV|d3g|(BD)?REMUX|^(?=.*1080p)(?=.*HEVC)|[xh][-_. ]?26[456]|German.*[DM]L|((?<=\d{4}).*German.*([DM]L)?)(?=.*\b(AVC|HEVC|VC[-_. ]?1|MVC|MPEG[-_. ]?2)\b))\b)(((?=.*\b(Blu[-_. ]?ray|BD|HD[-_. ]?DVD)\b)(?=.*\b(AVC|HEVC|VC[-_. ]?1|MVC|MPEG[-_. ]?2|BDMV|ISO)\b))|^((?=.*\b(((?=.*\b((.*_)?COMPLETE.*|Dis[ck])\b)(?=.*(Blu[-_. ]?ray|HD[-_. ]?DVD)))|3D[-_. ]?BD|BR[-_. ]?DISK|Full[-_. ]?Blu[-_. ]?ray|^((?=.*((BD|UHD)[-_. ]?(25|50|66|100|ISO)))))))).*"
);
re!(PROPER, I, r"\b(?<proper>proper)\b");
re!(REPACK, I, r"\b(?<repack>repack\d?|rerip\d?)\b");
re!(
    RADARR_VERSION,
    I,
    r"\d[-._ ]?v(?<version>\d)[-._ ]|\[v(?<version>\d)\]|repack(?<version>\d)|rerip(?<version>\d)"
);
re!(
    SONARR_VERSION,
    I,
    r"\d[-._ ]?v(?<version>\d)[-._ ]|\[v(?<version>\d)\]|repack(?<version>\d)|rerip(?<version>\d)|(?:480|576|720|1080|2160)p[._ ]v(?<version>\d)"
);
re!(REAL, CS, r"\b(?<real>REAL)\b");
re!(
    RADARR_RESOLUTION,
    I,
    r"\b(?:(?<R360p>360p)|(?<R480p>480p|480i|640x480|848x480)|(?<R540p>540p)|(?<R576p>576p)|(?<R720p>720p|1280x720|960p)|(?<R1080p>1080p|1920x1080|1440p|FHD|1080i|4kto1080p)|(?<R2160p>2160p|3840x2160|4k[-_. ](?:UHD|HEVC|BD|H\.?26[56])|(?:UHD|HEVC|BD|H\.?26[56])[-_. ]4k))\b"
);
re!(
    SONARR_RESOLUTION,
    I,
    r"\b(?:(?<R360p>360p)|(?<R480p>480p|480i|640x480|848x480)|(?<R540p>540p)|(?<R576p>576p)|(?<R720p>720p|1280x720|960p)|(?<R1080p>1080p|1920x1080|1440p|FHD|1080i|4kto1080p)|(?<R2160p>2160p|3840x2160|4k[-_. ](?:UHD|HEVC|BD|H26[56])|(?:UHD|HEVC|BD|H26[56])[-_. ]4k))\b"
);
re!(ALTERNATIVE_RESOLUTION, I, r"\b(?<R2160p>UHD)\b|(?<R2160p>\[4K\])");
re!(RADARR_CODEC, I, r"\b(?:(?<x264>x264)|(?<h264>h264)|(?<xvidhd>XvidHD)|(?<xvid>X-?vid)|(?<divx>divx))\b");
re!(SONARR_CODEC, I, r"\b(?:(?<x264>x264)|(?<h264>h264)|(?<xvidhd>XvidHD)|(?<xvid>Xvid)|(?<divx>divx))\b");
re!(OTHER_SOURCE, I, r"(?<hdtv>HD[-_. ]TV)|(?<sdtv>SD[-_. ]TV)");
re!(ANIME_BLURAY, I, r"bd(?:720|1080|2160)|(?<=[-_. (\[])bd(?=[-_. )\]])");
re!(ANIME_WEBDL, I, r"\[WEB\]|[\[\(]WEB[ .]");
re!(HIGH_DEF_PDTV, I, r"hr[-_. ]ws");
re!(
    RADARR_REMUX,
    I,
    r"(?:[_. \[]|\d{4}p-|\bHybrid-)(?<remux>(?:(BD|UHD)[-_. ]?)?Remux)\b|(?<remux>(?:(BD|UHD)[-_. ]?)?Remux[_. ]\d{4}p)"
);
re!(
    SONARR_REMUX,
    I,
    r"(?:[_. ]|\d{4}p-|\bHybrid-)(?<remux>(?:(BD|UHD)[-_. ]?)?Remux)\b|(?<remux>(?:(BD|UHD)[-_. ]?)?Remux[_. ]\d{4}p)"
);
re!(
    GERMAN_REMUX,
    I,
    r"((?<=\d{4}).*German.*([DM]L)?)(?=.*\b(AVC|HEVC|VC[_. -]?1|MVC|MPEG[_. -]?2))(?=.*Blu-?ray)"
);

/// Whether the name is of a full Blu-ray disc (Radarr's `BRDISKRegex`).
pub(crate) fn is_brdisk(name: &str) -> bool {
    BRDISK.is_match(&name.replace('_', " "))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resolution {
    Unknown,
    R360p,
    R480p,
    R540p,
    R576p,
    R720p,
    R1080p,
    R2160p,
}

fn parse_resolution(rules: VideoRules, name: &str) -> Resolution {
    let regex = match rules {
        VideoRules::Radarr => &RADARR_RESOLUTION,
        VideoRules::Sonarr => &SONARR_RESOLUTION,
    };
    let found = regex.captures(name);
    let alternative = ALTERNATIVE_RESOLUTION.captures(name);
    if found.is_none() && alternative.is_none() {
        return Resolution::Unknown;
    }
    let has = |group: &str| found.as_ref().is_some_and(|c| c.ok(group));
    if has("R360p") {
        Resolution::R360p
    } else if has("R480p") {
        Resolution::R480p
    } else if has("R540p") {
        Resolution::R540p
    } else if has("R576p") {
        Resolution::R576p
    } else if has("R720p") {
        Resolution::R720p
    } else if has("R1080p") {
        Resolution::R1080p
    } else if has("R2160p") || alternative.as_ref().is_some_and(|c| c.ok("R2160p")) {
        Resolution::R2160p
    } else {
        Resolution::Unknown
    }
}

fn resolution_lines(resolution: Resolution) -> i32 {
    match resolution {
        Resolution::Unknown => 0,
        Resolution::R360p => 360,
        Resolution::R480p => 480,
        Resolution::R540p => 540,
        Resolution::R576p => 576,
        Resolution::R720p => 720,
        Resolution::R1080p => 1080,
        Resolution::R2160p => 2160,
    }
}

fn is_sd(resolution: Resolution) -> bool {
    matches!(resolution, Resolution::R360p | Resolution::R480p | Resolution::R540p | Resolution::R576p)
}

/// `ParseQualityModifiers`: version, proper, repack and real.
fn parse_modifiers(
    version_regex: &super::netre::NetRegex,
    name: &str,
    normalized: &str,
    kind: ReleaseKind,
) -> QualityModel {
    let mut result = QualityModel::unknown(kind);
    let version = version_regex.captures(normalized).and_then(|c| c.value("version").parse::<i32>().ok());
    if let Some(version) = version {
        result.revision.version = version;
        result.revision_detection = DetectionSource::Name;
    }
    if PROPER.is_match(normalized) {
        result.revision.version = version.map_or(2, |v| v + 1);
        result.revision_detection = DetectionSource::Name;
    }
    if REPACK.is_match(normalized) {
        result.revision.version = version.map_or(2, |v| v + 1);
        result.revision.is_repack = true;
        result.revision_detection = DetectionSource::Name;
    }
    let real = REAL.count(name);
    if real > 0 {
        result.revision.real = i32::try_from(real).unwrap_or(i32::MAX);
        result.revision_detection = DetectionSource::Name;
    }
    result
}

/// `ParseQuality`: the name, then the extension.
fn parse_video(rules: VideoRules, name: &str) -> QualityModel {
    let kind = rules.kind();
    if name.trim().is_empty() {
        return QualityModel::unknown(kind);
    }
    let name = name.trim();
    let mut result = parse_video_name(rules, name);
    if result.quality.id == 0 && !name.contains('\0') {
        result.quality = quality_for_extension(kind, path_extension(name));
        result.source_detection = DetectionSource::Extension;
        result.resolution_detection = DetectionSource::Extension;
        if rules == VideoRules::Radarr {
            result.modifier_detection = DetectionSource::Extension;
        }
    }
    result
}

/// `ParseQualityName` of Radarr and Sonarr.
fn parse_video_name(rules: VideoRules, name: &str) -> QualityModel {
    let kind = rules.kind();
    let radarr = rules == VideoRules::Radarr;
    let normalized = name.replace('_', " ");
    let normalized = normalized.trim();
    let version_regex = if radarr { &*RADARR_VERSION } else { &*SONARR_VERSION };
    let mut result = parse_modifiers(version_regex, name, normalized, kind);

    // Sonarr looks for raw HD before anything else.
    if !radarr && RAW_HD.is_match(normalized) {
        result.source_detection = DetectionSource::Name;
        result.resolution_detection = DetectionSource::Name;
        result.quality = e::RAWHD;
        return result;
    }

    let source_regex = if radarr { &*RADARR_SOURCE } else { &*SONARR_SOURCE };
    let source_match = source_regex.captures_all(normalized).pop();
    let resolution = parse_resolution(rules, normalized);
    let codec_regex = if radarr { &*RADARR_CODEC } else { &*SONARR_CODEC };
    let codec = codec_regex.captures(normalized);
    let codec_has = |group: &str| codec.as_ref().is_some_and(|c| c.ok(group));
    let remux = if radarr {
        RADARR_REMUX.is_match(normalized) || GERMAN_REMUX.is_match(normalized)
    } else {
        SONARR_REMUX.is_match(normalized)
    };
    let brdisk = radarr && BRDISK.is_match(normalized);

    if radarr && RAW_HD.is_match(normalized) && !brdisk {
        result.source_detection = DetectionSource::Name;
        result.resolution_detection = DetectionSource::Name;
        result.quality = m::RAWHD;
        return result;
    }

    if resolution != Resolution::Unknown {
        result.resolution_detection = DetectionSource::Name;
    }

    // The qualities of the kind, by their upstream names.
    let (remux1080, remux2160) =
        if radarr { (m::REMUX1080P, m::REMUX2160P) } else { (e::BLURAY1080P_REMUX, e::BLURAY2160P_REMUX) };
    let q = |movie: Quality, episode: Quality| if radarr { movie } else { episode };

    if let Some(source) = &source_match {
        result.source_detection = DetectionSource::Name;
        let has = |group: &str| source.ok(group);

        if has("bluray") {
            if brdisk {
                result.quality = m::BRDISK;
                return result;
            }
            if codec_has("xvid") || codec_has("divx") {
                result.quality = q(m::BLURAY480P, e::BLURAY480P);
                return result;
            }
            if resolution == Resolution::R2160p {
                result.quality = if remux { remux2160 } else { q(m::BLURAY2160P, e::BLURAY2160P) };
                return result;
            }
            if resolution == Resolution::R1080p {
                result.quality = if remux { remux1080 } else { q(m::BLURAY1080P, e::BLURAY1080P) };
                return result;
            }
            if radarr && resolution == Resolution::R720p {
                result.quality = m::BLURAY720P;
                return result;
            }
            if resolution == Resolution::R576p {
                result.quality = q(m::BLURAY576P, e::BLURAY576P);
                return result;
            }
            if matches!(resolution, Resolution::R360p | Resolution::R480p | Resolution::R540p) {
                result.quality = q(m::BLURAY480P, e::BLURAY480P);
                return result;
            }
            // A remux without a resolution is taken as 1080p; a 720p remux stays Blu-ray 720p.
            if remux && resolution != Resolution::R720p {
                result.quality = remux1080;
                return result;
            }
            result.quality = q(m::BLURAY720P, e::BLURAY720P);
            return result;
        }

        if has("webdl") {
            result.quality = match resolution {
                Resolution::R2160p => q(m::WEBDL2160P, e::WEBDL2160P),
                Resolution::R1080p => q(m::WEBDL1080P, e::WEBDL1080P),
                Resolution::R720p => q(m::WEBDL720P, e::WEBDL720P),
                _ if name.contains("[WEBDL]") => q(m::WEBDL720P, e::WEBDL720P),
                _ => q(m::WEBDL480P, e::WEBDL480P),
            };
            return result;
        }

        if has("webrip") {
            result.quality = match resolution {
                Resolution::R2160p => q(m::WEBRIP2160P, e::WEBRIP2160P),
                Resolution::R1080p => q(m::WEBRIP1080P, e::WEBRIP1080P),
                Resolution::R720p => q(m::WEBRIP720P, e::WEBRIP720P),
                _ => q(m::WEBRIP480P, e::WEBRIP480P),
            };
            return result;
        }

        if radarr {
            if has("scr") {
                result.quality = m::DVDSCR;
                return result;
            }
            if has("cam") {
                result.quality = m::CAM;
                return result;
            }
            if has("ts") {
                let mut telesync = m::TELESYNC;
                telesync.resolution = resolution_lines(resolution);
                result.quality = telesync;
                return result;
            }
            if has("tc") {
                result.quality = m::TELECINE;
                return result;
            }
            if has("wp") {
                result.quality = m::WORKPRINT;
                return result;
            }
            if has("regional") {
                result.quality = m::REGIONAL;
                return result;
            }
        }

        if has("hdtv") {
            result.quality = if MPEG2.is_match(normalized) {
                q(m::RAWHD, e::RAWHD)
            } else {
                match resolution {
                    Resolution::R2160p => q(m::HDTV2160P, e::HDTV2160P),
                    Resolution::R1080p => q(m::HDTV1080P, e::HDTV1080P),
                    Resolution::R720p => q(m::HDTV720P, e::HDTV720P),
                    _ if name.contains("[HDTV]") => q(m::HDTV720P, e::HDTV720P),
                    _ => q(m::SDTV, e::SDTV),
                }
            };
            return result;
        }

        if has("bdrip") || has("brrip") {
            result.quality = match resolution {
                Resolution::R720p => q(m::BLURAY720P, e::BLURAY720P),
                Resolution::R1080p => q(m::BLURAY1080P, e::BLURAY1080P),
                Resolution::R2160p => q(m::BLURAY2160P, e::BLURAY2160P),
                Resolution::R576p if radarr => m::BLURAY576P,
                _ => q(m::BLURAY480P, e::BLURAY480P),
            };
            return result;
        }

        if radarr && has("dvdr") {
            result.quality = m::DVDR;
            return result;
        }

        if has("dvd") {
            result.quality = q(m::DVD, e::DVD);
            return result;
        }

        if has("pdtv") || has("sdtv") || has("dsr") || has("tvrip") {
            if resolution == Resolution::R1080p || contains_ignore_case(normalized, "1080p") {
                result.quality = q(m::HDTV1080P, e::HDTV1080P);
                return result;
            }
            if resolution == Resolution::R720p || contains_ignore_case(normalized, "720p") {
                result.quality = q(m::HDTV720P, e::HDTV720P);
                return result;
            }
            if HIGH_DEF_PDTV.is_match(normalized) {
                result.resolution_detection = DetectionSource::Name;
                result.quality = q(m::HDTV720P, e::HDTV720P);
                return result;
            }
            result.quality = q(m::SDTV, e::SDTV);
            return result;
        }
    }

    if source_match.is_none() && remux && resolution != Resolution::Unknown {
        result.source_detection = DetectionSource::Unknown;
        match resolution {
            Resolution::R480p => {
                result.quality = q(m::BLURAY480P, e::BLURAY480P);
                return result;
            }
            Resolution::R720p => {
                result.quality = q(m::BLURAY720P, e::BLURAY720P);
                return result;
            }
            Resolution::R2160p => {
                result.quality = remux2160;
                return result;
            }
            Resolution::R1080p => {
                result.quality = remux1080;
                return result;
            }
            _ => {}
        }
    }

    // Anime Blu-ray.
    if ANIME_BLURAY.is_match(normalized) {
        result.source_detection = DetectionSource::Name;
        if is_sd(resolution) || contains_ignore_case(normalized, "480p") {
            result.resolution_detection = DetectionSource::Name;
            result.quality = q(m::DVD, e::DVD);
            return result;
        }
        if resolution == Resolution::R1080p || contains_ignore_case(normalized, "1080p") {
            result.resolution_detection = DetectionSource::Name;
            result.quality = if remux { remux1080 } else { q(m::BLURAY1080P, e::BLURAY1080P) };
            return result;
        }
        if resolution == Resolution::R2160p || contains_ignore_case(normalized, "2160p") {
            result.resolution_detection = DetectionSource::Name;
            result.quality = if remux { remux2160 } else { q(m::BLURAY2160P, e::BLURAY2160P) };
            return result;
        }
        if remux && resolution != Resolution::R720p {
            result.quality = remux1080;
            return result;
        }
        result.quality = q(m::BLURAY720P, e::BLURAY720P);
        return result;
    }

    // Anime WEB-DL.
    if ANIME_WEBDL.is_match(normalized) {
        result.source_detection = DetectionSource::Name;
        if is_sd(resolution) || contains_ignore_case(normalized, "480p") {
            result.resolution_detection = DetectionSource::Name;
            result.quality = q(m::WEBDL480P, e::WEBDL480P);
            return result;
        }
        if resolution == Resolution::R1080p || contains_ignore_case(normalized, "1080p") {
            result.resolution_detection = DetectionSource::Name;
            result.quality = q(m::WEBDL1080P, e::WEBDL1080P);
            return result;
        }
        if resolution == Resolution::R2160p || contains_ignore_case(normalized, "2160p") {
            result.resolution_detection = DetectionSource::Name;
            result.quality = q(m::WEBDL2160P, e::WEBDL2160P);
            return result;
        }
        result.quality = q(m::WEBDL720P, e::WEBDL720P);
        return result;
    }

    if resolution != Resolution::Unknown {
        let mut source = QualitySource::Unknown;
        let mut modifier = Modifier::None;
        if remux {
            result.source_detection = DetectionSource::Name;
            if radarr {
                source = QualitySource::Bluray;
                modifier = Modifier::Remux;
            } else {
                source = QualitySource::BlurayRaw;
            }
        } else {
            let by_extension = quality_for_extension(kind, path_extension(name));
            if by_extension.id != 0 {
                result.source_detection = DetectionSource::Extension;
                source = by_extension.source;
            }
        }
        let find = |lines: i32| find_by_source_and_resolution(kind, source, lines, modifier);
        let unknown_source = source == QualitySource::Unknown;
        if resolution == Resolution::R2160p {
            result.resolution_detection = DetectionSource::Name;
            result.quality = if unknown_source { q(m::HDTV2160P, e::HDTV2160P) } else { find(2160) };
            return result;
        }
        if resolution == Resolution::R1080p {
            result.resolution_detection = DetectionSource::Name;
            result.quality = if unknown_source { q(m::HDTV1080P, e::HDTV1080P) } else { find(1080) };
            return result;
        }
        if resolution == Resolution::R720p {
            result.resolution_detection = DetectionSource::Name;
            result.quality = if unknown_source { q(m::HDTV720P, e::HDTV720P) } else { find(720) };
            return result;
        }
        if is_sd(resolution) {
            result.resolution_detection = DetectionSource::Name;
            result.quality = if unknown_source { q(m::SDTV, e::SDTV) } else { find(480) };
            return result;
        }
    }

    if codec_has("x264") {
        result.quality = q(m::SDTV, e::SDTV);
        return result;
    }

    // Radarr compares this one without case, Sonarr with it.
    let has_848 =
        if radarr { contains_ignore_case(normalized, "848x480") } else { normalized.contains("848x480") };
    if has_848 {
        result.resolution_detection = DetectionSource::Name;
        if normalized.contains("dvd") {
            result.source_detection = DetectionSource::Name;
            result.quality = q(m::DVD, e::DVD);
        } else if contains_ignore_case(normalized, "bluray") {
            result.source_detection = DetectionSource::Name;
            result.quality = q(m::BLURAY480P, e::BLURAY480P);
        } else {
            result.quality = q(m::SDTV, e::SDTV);
        }
        return result;
    }

    if contains_ignore_case(normalized, "1280x720") {
        result.resolution_detection = DetectionSource::Name;
        if contains_ignore_case(normalized, "bluray") {
            result.source_detection = DetectionSource::Name;
            result.quality = q(m::BLURAY720P, e::BLURAY720P);
        } else {
            result.quality = q(m::HDTV720P, e::HDTV720P);
        }
        return result;
    }

    if contains_ignore_case(normalized, "1920x1080") {
        result.resolution_detection = DetectionSource::Name;
        if contains_ignore_case(normalized, "bluray") {
            result.source_detection = DetectionSource::Name;
            result.quality = q(m::BLURAY1080P, e::BLURAY1080P);
        } else {
            result.quality = q(m::HDTV1080P, e::HDTV1080P);
        }
        return result;
    }

    for (token, movie, episode) in [
        ("bluray720p", m::BLURAY720P, e::BLURAY720P),
        ("bluray1080p", m::BLURAY1080P, e::BLURAY1080P),
        ("bluray2160p", m::BLURAY2160P, e::BLURAY2160P),
    ] {
        if contains_ignore_case(normalized, token) {
            result.source_detection = DetectionSource::Name;
            result.resolution_detection = DetectionSource::Name;
            result.quality = q(movie, episode);
            return result;
        }
    }

    if let Some(other) = OTHER_SOURCE.captures(normalized) {
        let found = if other.ok("sdtv") {
            Some(q(m::SDTV, e::SDTV))
        } else if other.ok("hdtv") {
            Some(q(m::HDTV720P, e::HDTV720P))
        } else {
            None
        };
        if let Some(found) = found {
            result.source_detection = DetectionSource::Name;
            result.quality = found;
        }
    }

    result
}

/// `QualityFinder.FindBySourceAndResolution` of Radarr (with the modifier) and Sonarr.
fn find_by_source_and_resolution(
    kind: ReleaseKind,
    source: QualitySource,
    resolution: i32,
    modifier: Modifier,
) -> Quality {
    let all = quality::catalog(kind);
    let order = |s: QualitySource| s.upstream_id(kind);
    match kind {
        ReleaseKind::Movie => {
            if let Some(found) = all
                .iter()
                .find(|q| q.source == source && q.resolution == resolution && q.modifier == modifier)
            {
                return *found;
            }
            let unknown_resolution: Vec<&Quality> = all
                .iter()
                .filter(|q| q.source == source && q.resolution == 0 && q.modifier == modifier && q.id != 0)
                .collect();
            if unknown_resolution.len() == 1 {
                return *unknown_resolution[0];
            }
            if let Some(found) = unknown_resolution.iter().find(|q| order(q.source) >= order(source)) {
                return **found;
            }
            let mut same: Vec<&Quality> =
                all.iter().filter(|q| q.modifier == modifier && q.resolution == resolution).collect();
            same.sort_by_key(|q| order(q.source));
            same.iter().find(|q| order(q.source) >= order(source)).map_or(m::UNKNOWN, |q| **q)
        }
        _ => {
            if let Some(found) = all.iter().find(|q| q.source == source && q.resolution == resolution) {
                return *found;
            }
            // 576p releases of television or web sources are not rolled up to Blu-ray 576p.
            if resolution < 720 {
                match source {
                    QualitySource::Television => return e::SDTV,
                    QualitySource::Web => return e::WEBDL480P,
                    QualitySource::WebRip => return e::WEBRIP480P,
                    _ => {}
                }
            }
            let mut same: Vec<&Quality> = all.iter().filter(|q| q.resolution == resolution).collect();
            same.sort_by_key(|q| order(q.source));
            same.iter().find(|q| order(q.source) >= order(source)).map_or(e::UNKNOWN, |q| **q)
        }
    }
}

// Lidarr.

re!(
    MUSIC_VERSION,
    I,
    r"(?:\d(?<!\bMP3\b))[-._ ]?v(?<version>\d)[-._ ]|\[v(?<version>\d)\]|repack(?<version>\d)|rerip(?<version>\d)"
);
re!(
    BIT_RATE,
    IX,
    r"\b(?:(?<B096>96[ ]?kbps|96|[\[\(].*96.*[\]\)])|
        (?<B128>128[ ]?kbps|128|[\[\(].*128.*[\]\)])|
        (?<B160>160[ ]?kbps|160|[\[\(].*160.*[\]\)]|q5)|
        (?<B192>192[ ]?kbps|192|[\[\(].*192.*[\]\)]|q6)|
        (?<B224>224[ ]?kbps|224|[\[\(].*224.*[\]\)]|q7)|
        (?<B256>256[ ]?kbps|256|itunes\splus|[\[\(].*256.*[\]\)]|q8)|
        (?<B320>320[ ]?kbps|320|[\[\(].*320.*[\]\)]|q9)|
        (?<B500>500[ ]?kbps|500|[\[\(].*500.*[\]\)]|q10)|
        (?<VBRV0>V0[ ]?kbps|V0|[\[\(].*V0.*[\]\)])|
        (?<VBRV2>V2[ ]?kbps|V2|[\[\(].*V2.*[\]\)]))\b"
);
re!(
    SAMPLE_SIZE,
    CS,
    r"\b(?:(?<S24>24[-._ ]?bit|flac24(?:[-._ ]?bit)?|tr24|24-(?:44|48|96|192)|[\[\(].*24bit.*[\]\)]))\b"
);
re!(
    AUDIO_CODEC,
    I,
    r"\b(?:(?<MP1>MPEG Version \d(.5)? Audio, Layer 1|MP1)|(?<MP2>MPEG Version \d(.5)? Audio, Layer 2|MP2)|(?<MP3VBR>MP3.*VBR|MPEG Version \d(.5)? Audio, Layer 3 vbr)|(?<MP3CBR>MP3|MPEG Version \d(.5)? Audio, Layer 3)|(?<FLAC>(web)?flac(?:24(?:[-._ ]?bit)?)?|TR24)|(?<WAVPACK>wavpack|wv)|(?<ALAC>alac)|(?<WMA>WMA\d?)|(?<WAV>WAV|PCM)|(?<AAC>M4A|M4P|M4B|AAC|mp4a|MPEG-4 Audio(?!.*alac))|(?<OGG>OGG|OGA|Vorbis))\b|(?<APE>monkey's audio|[\[|\(].*\bape\b.*[\]|\)])|(?<OPUS>Opus Version \d(.5)? Audio|[\[|\(].*\bopus\b.*[\]|\)])"
);
re!(WEB, I, r"\b(?<web>WEB)(?:\b|$|[ .])");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Codec {
    Mp1,
    Mp2,
    Mp3Cbr,
    Mp3Vbr,
    Flac,
    Alac,
    Ape,
    WavPack,
    Wma,
    Aac,
    Ogg,
    Opus,
    Wav,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BitRate {
    B096,
    B128,
    B160,
    B192,
    B224,
    B256,
    B320,
    B500,
    VbrV0,
    VbrV2,
    Unknown,
}

fn parse_codec(name: &str) -> Codec {
    if name.trim().is_empty() {
        return Codec::Unknown;
    }
    let Some(found) = AUDIO_CODEC.captures(name) else {
        return Codec::Unknown;
    };
    for (group, codec) in [
        ("FLAC", Codec::Flac),
        ("ALAC", Codec::Alac),
        ("WMA", Codec::Wma),
        ("WAV", Codec::Wav),
        ("AAC", Codec::Aac),
        ("OGG", Codec::Ogg),
        ("OPUS", Codec::Opus),
        ("MP1", Codec::Mp1),
        ("MP2", Codec::Mp2),
        ("MP3VBR", Codec::Mp3Vbr),
        ("MP3CBR", Codec::Mp3Cbr),
        ("WAVPACK", Codec::WavPack),
        ("APE", Codec::Ape),
    ] {
        if found.ok(group) {
            return codec;
        }
    }
    Codec::Unknown
}

fn parse_bit_rate(name: &str) -> BitRate {
    let Some(found) = BIT_RATE.captures(name) else {
        return BitRate::Unknown;
    };
    for (group, rate) in [
        ("B096", BitRate::B096),
        ("B128", BitRate::B128),
        ("B160", BitRate::B160),
        ("B192", BitRate::B192),
        ("B224", BitRate::B224),
        ("B256", BitRate::B256),
        ("B320", BitRate::B320),
        ("B500", BitRate::B500),
        ("VBRV0", BitRate::VbrV0),
        ("VBRV2", BitRate::VbrV2),
    ] {
        if found.ok(group) {
            return rate;
        }
    }
    BitRate::Unknown
}

/// Lidarr's `FindQuality`, for a codec named by a file's tags and its bitrate and sample size.
fn find_audio_quality(codec: Codec, bitrate: i32, sample_size: i32) -> Quality {
    match codec {
        Codec::Mp1 | Codec::Mp2 | Codec::Unknown => a::UNKNOWN,
        Codec::Mp3Vbr => a::MP3_VBR,
        Codec::Mp3Cbr => match bitrate {
            8 => a::MP3_008,
            16 => a::MP3_016,
            24 => a::MP3_024,
            32 => a::MP3_032,
            40 => a::MP3_040,
            48 => a::MP3_048,
            56 => a::MP3_056,
            64 => a::MP3_064,
            80 => a::MP3_080,
            96 => a::MP3_096,
            112 => a::MP3_112,
            128 => a::MP3_128,
            160 => a::MP3_160,
            192 => a::MP3_192,
            224 => a::MP3_224,
            256 => a::MP3_256,
            320 => a::MP3_320,
            _ => a::UNKNOWN,
        },
        Codec::Flac => {
            if sample_size == 24 {
                a::FLAC_24
            } else {
                a::FLAC
            }
        }
        Codec::Alac => {
            if sample_size == 24 {
                a::ALAC_24
            } else {
                a::ALAC
            }
        }
        Codec::WavPack => a::WAVPACK,
        Codec::Ape => a::APE,
        Codec::Wma => a::WMA,
        Codec::Wav => a::WAV,
        Codec::Aac => match bitrate {
            192 => a::AAC_192,
            256 => a::AAC_256,
            320 => a::AAC_320,
            _ => a::AAC_VBR,
        },
        Codec::Ogg => match bitrate {
            160 => a::VORBIS_Q5,
            192 => a::VORBIS_Q6,
            224 => a::VORBIS_Q7,
            256 => a::VORBIS_Q8,
            320 => a::VORBIS_Q9,
            500 => a::VORBIS_Q10,
            _ => a::UNKNOWN,
        },
        Codec::Opus => match bitrate {
            b if b < 130 => a::UNKNOWN,
            b if b < 180 => a::VORBIS_Q5,
            b if b < 205 => a::VORBIS_Q6,
            b if b < 240 => a::VORBIS_Q7,
            b if b < 290 => a::VORBIS_Q8,
            b if b < 410 => a::VORBIS_Q9,
            _ => a::VORBIS_Q10,
        },
    }
}

/// Lidarr's `ParseQuality`: the quality of a music release or file from its name, or from the
/// codec description, bitrate (kbps) and sample size (bits) read from a file's tags.
pub fn parse_audio_quality(
    name: &str,
    description: Option<&str>,
    bitrate: i32,
    sample_size: i32,
) -> QualityModel {
    let kind = ReleaseKind::Music;
    let description = description.filter(|d| !d.trim().is_empty());
    if name.trim().is_empty() && description.is_none() {
        return QualityModel::unknown(kind);
    }
    let normalized = name.replace('_', " ").trim().to_lowercase();
    let mut result = parse_modifiers(&MUSIC_VERSION, name, &normalized, kind);

    if let Some(description) = description {
        let quality = find_audio_quality(parse_codec(description), bitrate, sample_size);
        if quality.id != 0 {
            result.quality = quality;
            result.source_detection = DetectionSource::MediaInfo;
            return result;
        }
    }

    let codec = parse_codec(&normalized);
    let rate = parse_bit_rate(&normalized);
    let s24 = SAMPLE_SIZE.captures(&normalized).is_some_and(|c| c.ok("S24"));

    result.quality = match codec {
        Codec::Mp1 | Codec::Mp2 => a::UNKNOWN,
        Codec::Mp3Vbr => match rate {
            BitRate::VbrV0 => a::MP3_VBR,
            BitRate::VbrV2 => a::MP3_VBR_V2,
            _ => a::UNKNOWN,
        },
        Codec::Mp3Cbr => match rate {
            BitRate::B096 => a::MP3_096,
            BitRate::B128 => a::MP3_128,
            BitRate::B160 => a::MP3_160,
            BitRate::B192 => a::MP3_192,
            BitRate::B256 => a::MP3_256,
            BitRate::B320 => a::MP3_320,
            _ => a::UNKNOWN,
        },
        Codec::Flac => {
            if s24 {
                a::FLAC_24
            } else {
                a::FLAC
            }
        }
        Codec::Alac => {
            if s24 {
                a::ALAC_24
            } else {
                a::ALAC
            }
        }
        Codec::WavPack => a::WAVPACK,
        Codec::Ape => a::APE,
        Codec::Wma => a::WMA,
        Codec::Wav => a::WAV,
        Codec::Aac => match rate {
            BitRate::B192 => a::AAC_192,
            BitRate::B256 => a::AAC_256,
            BitRate::B320 => a::AAC_320,
            _ => a::AAC_VBR,
        },
        Codec::Ogg | Codec::Opus => match rate {
            BitRate::B160 => a::VORBIS_Q5,
            BitRate::B192 => a::VORBIS_Q6,
            BitRate::B224 => a::VORBIS_Q7,
            BitRate::B256 => a::VORBIS_Q8,
            BitRate::B320 => a::VORBIS_Q9,
            BitRate::B500 => a::VORBIS_Q10,
            _ => a::UNKNOWN,
        },
        Codec::Unknown => match rate {
            BitRate::B192 => a::MP3_192,
            BitRate::B256 => a::MP3_256,
            BitRate::B320 => a::MP3_320,
            _ if WEB.is_match(&normalized) => a::MP3_320,
            _ => a::UNKNOWN,
        },
    };

    if result.quality.id == 0 && !name.contains('\0') {
        result.quality = quality_for_extension(kind, path_extension(name));
        result.source_detection = DetectionSource::Extension;
    }
    result
}
