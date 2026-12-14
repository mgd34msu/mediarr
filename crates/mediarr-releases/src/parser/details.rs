//! What a title says besides the quality: video and audio codecs, HDR, the streaming service,
//! 3D and IMAX, hardcoded subtitles, samples and full discs.
//!
//! Upstream reads most of this from a file's media info rather than from the title; the
//! title-side markers here are the ones its custom format conditions and release profiles are
//! commonly written against. Hardcoded subtitles are Radarr's `ParseHardcodeSubs`, full discs
//! its `BRDISKRegex` and disc image extensions, and the scene check Radarr's and Sonarr's
//! `SceneChecker`.

use super::common::{DISK_EXTENSIONS, path_extension, re};
use super::model::ReleaseDetails;
use super::movie::parse_hardcoded_subs;
use super::netre::{CS, I};
use super::quality::is_brdisk;

re!(
    VIDEO_CODEC,
    I,
    r"(?:^|[-_. \[(])(?:(?<x265>[xh][-_. ]?265|HEVC)|(?<x264>[xh][-_. ]?264|AVC)|(?<av1>AV1)|(?<vp9>VP9)|(?<xvid>X-?vid(?:HD)?)|(?<divx>DivX)|(?<mpeg2>MPEG[-_. ]?2)|(?<vc1>VC[-_. ]?1))(?=$|[-_. \])])"
);
re!(BIT_DEPTH, I, r"(?:^|[-_. \[(])(?:(?<depth>8|10|12)[-_. ]?bits?|(?<hi10>Hi10P?))(?=$|[-_. \])])");
re!(DOLBY_VISION, I, r"(?:^|[-_. \[(])(?:DV|DoVi|Dolby[-_. ]?Vision)(?=$|[-_. \])])");
re!(HDR10_PLUS, I, r"(?:^|[-_. \[(])HDR10(?:\+|P(?:lus)?)(?=$|[-_. \])])");
re!(HDR10, I, r"(?:^|[-_. \[(])HDR10(?=$|[-_. \])])");
re!(HLG, I, r"(?:^|[-_. \[(])HLG(?:10)?(?=$|[-_. \])])");
re!(HDR, I, r"(?:^|[-_. \[(])HDR(?=$|[-_. \])])");
re!(
    AUDIO_CODEC,
    I,
    r"(?:^|[-_. \[(])(?:(?<dtsx>DTS[-_. :]?X)|(?<dtshdma>DTS[-_. ]?HD[-_. ]?MA|DTS[-_. ]?MA)|(?<dtshd>DTS[-_. ]?HD(?:[-_. ]?HRA?)?)|(?<dtses>DTS[-_. ]?ES)|(?<dts>DTS)|(?<truehd>True[-_. ]?HD)|(?<eac3>E-?AC-?3|DD\+|DDP)|(?<ac3>AC-?3|DD)|(?<aac>AAC(?:LC)?)|(?<flac>FLAC)|(?<opus>Opus)|(?<mp3>MP3)|(?<pcm>L?PCM)|(?<alac>ALAC)|(?<vorbis>Vorbis))(?=$|[-_. \])]|\d)"
);
re!(
    AUDIO_CHANNELS,
    I,
    r"(?:DDP?|DD\+|E?AC-?3|AAC(?:LC)?|DTS(?:[-_. ]?(?:HD|MA|X|ES|HRA?))*|True[-_. ]?HD|Atmos|FLAC|L?PCM|Opus)[-_. ]?(?:Atmos[-_. ]?)?(?<channels>[1-9])[. ](?<lfe>[0-2])(?!\d)"
);
re!(
    LOOSE_AUDIO_CHANNELS,
    CS,
    r"(?:^|[-_ \[(.])(?<channels>[1-9])\.(?<lfe>[0-2])(?:ch)?(?=$|[-_ \])]|\.[^0-9])"
);
re!(ATMOS, I, r"(?:^|[-_. \[(+])Atmos(?=$|[-_. \])])");
re!(
    STREAMING_SERVICE,
    CS,
    r"(?:^|[-_. \[(])(?<service>AMZN|NF|DSNP|HMAX|MAX|ATVP|HULU|PCOK|PMTP|iT|STAN|CRAV|ROKU|CR|FUNI|HTSR|SHO|BCORE|MUBI|VUDU|DSCP|RED|YT|NOW|SKST|iP|ALL4|ITVX|MY5|CBC|TVNZ|ZEE5|JC|HS|VIKI|VRV|AUBC|BNGE|FOXTEL|PLAY|CC|NICK|AMC|ANPL|SYFY|DCU|TUBI|PLUZ|FXTL|SVT|NRK|DRTV|TV2|VIAP|CMOR|RTE|SBS|9NOW|7PLUS|10P|KNPY|CRIT)(?=$|[-_. \])])"
);
re!(THREE_D, I, r"(?:^|[-_. \[(])(?:3D|H?SBS|H?OU|Half[-_. ]?(?:SBS|OU))(?=$|[-_. \])])");
re!(IMAX, I, r"(?:^|[-_. \[(])IMAX(?=$|[-_. \])])");
re!(REMASTERED, I, r"(?:^|[-_. \[(])Remastered(?=$|[-_. \])])");
re!(HYBRID, I, r"(?:^|[-_. \[(])Hybrid(?=$|[-_. \])])");
re!(SAMPLE, I, r"(?:^|[-_. \[(])sample(?=$|[-_. \])])");
re!(
    RAW_DISK,
    I,
    r"(?:^|[-_. \[(])(?:BDMV|VIDEO_TS|ISO|BD(?:25|50|66|100)|DVD[59]|COMPLETE[-_. ](?:UHD[-_. ])?BLU[-_. ]?RAY)(?=$|[-_. \])])"
);

/// What else the title says about the picture and the sound.
pub fn parse_details(title: &str) -> ReleaseDetails {
    let mut details = ReleaseDetails::default();

    if let Some(found) = VIDEO_CODEC.captures(title) {
        details.video_codec = [
            ("x265", "x265"),
            ("x264", "x264"),
            ("av1", "AV1"),
            ("vp9", "VP9"),
            ("xvid", "XviD"),
            ("divx", "DivX"),
            ("mpeg2", "MPEG2"),
            ("vc1", "VC-1"),
        ]
        .into_iter()
        .find(|(group, _)| found.ok(group))
        .map(|(_, name)| name.to_string());
    }

    if let Some(found) = BIT_DEPTH.captures(title) {
        details.video_bit_depth = if found.ok("hi10") { Some(10) } else { found.value("depth").parse().ok() };
    }

    if DOLBY_VISION.is_match(title) {
        details.hdr.push("DV".to_string());
    }
    if HDR10_PLUS.is_match(title) {
        details.hdr.push("HDR10Plus".to_string());
    }
    if HDR10.is_match(title) {
        details.hdr.push("HDR10".to_string());
    }
    if HLG.is_match(title) {
        details.hdr.push("HLG".to_string());
    }
    if HDR.is_match(title) {
        details.hdr.push("HDR".to_string());
    }

    if let Some(found) = AUDIO_CODEC.captures(title) {
        details.audio_codec = [
            ("dtsx", "DTS-X"),
            ("dtshdma", "DTS-HD MA"),
            ("dtshd", "DTS-HD"),
            ("dtses", "DTS-ES"),
            ("dts", "DTS"),
            ("truehd", "TrueHD"),
            ("eac3", "EAC3"),
            ("ac3", "AC3"),
            ("aac", "AAC"),
            ("flac", "FLAC"),
            ("opus", "Opus"),
            ("mp3", "MP3"),
            ("pcm", "PCM"),
            ("alac", "ALAC"),
            ("vorbis", "Vorbis"),
        ]
        .into_iter()
        .find(|(group, _)| found.ok(group))
        .map(|(_, name)| name.to_string());
    }

    let channels = AUDIO_CHANNELS.captures(title).or_else(|| LOOSE_AUDIO_CHANNELS.captures(title));
    if let Some(found) = channels {
        details.audio_channels = Some(format!("{}.{}", found.value("channels"), found.value("lfe")));
    }

    if ATMOS.is_match(title) {
        details.audio_features.push("Atmos".to_string());
    }

    details.streaming_service =
        STREAMING_SERVICE.captures(title).map(|found| found.value("service").to_string());

    if THREE_D.is_match(title) {
        details.flags.push("3D".to_string());
    }
    if IMAX.is_match(title) {
        details.flags.push("IMAX".to_string());
    }
    if REMASTERED.is_match(title) {
        details.flags.push("Remastered".to_string());
    }
    if HYBRID.is_match(title) {
        details.flags.push("Hybrid".to_string());
    }

    details.hardcoded_subs = parse_hardcoded_subs(title);
    details.sample = SAMPLE.is_match(title);
    let extension = path_extension(title);
    details.raw_disk = is_brdisk(title)
        || RAW_DISK.is_match(title)
        || DISK_EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(extension));
    details
}

/// Upstream's `SceneChecker`: a title with dots and no spaces whose release group, quality and
/// title all parse.
pub(crate) fn looks_like_scene(title: &str) -> bool {
    title.contains('.') && !title.contains(' ')
}
