//! Release group parsing: Radarr's `ReleaseGroupParser` and the `ParseReleaseGroup` of Sonarr
//! and Lidarr.
//!
//! Upstream's release group patterns end in a negative lookbehind that refers back to the
//! optional second part of the group (`(?<!(?:WEB-DL|...)(?:\k<part2>)?)`). The patterns below
//! check the same thing without the reference: the lookbehind is tried where the second part
//! starts, when there is one, and again at the end. A failed check backtracks exactly as the
//! original does, to the group without its second part.

use super::common::{CLEAN_TORRENT_SUFFIX, WEBSITE_PREFIX, parse_int, re, remove_file_extension};
use super::netre::I;
use crate::kind::ReleaseKind;

/// The release group a title names, read by Radarr's rules.
pub fn parse_release_group(title: &str) -> Option<String> {
    radarr_release_group(title)
}

/// The release group a title names, read by the rules of the kind's application.
pub fn parse_release_group_for(kind: ReleaseKind, title: &str) -> Option<String> {
    match kind {
        ReleaseKind::Movie => radarr_release_group(title),
        ReleaseKind::Episode => sonarr_release_group(title),
        ReleaseKind::Music => lidarr_release_group(title),
    }
}

macro_rules! radarr_not_group {
    () => {
        r"(?<!(?:WEB-(DL|Rip)|Blu-Ray|480p|576p|720p|1080p|2160p|DTS-HD|DTS-X|DTS-MA|DTS-ES|-ES|-EN|-CAT|-ENG|-JAP|-GER|-FRA|-FRE|-ITA|-HDRip|\d{1,2}-bit|[ ._]\d{4}-\d{2}|-\d{2}|tmdb(id)?-(?<tmdbid>\d+)|(?<imdbid>tt\d{7,8})))"
    };
}

macro_rules! sonarr_not_group {
    () => {
        r"(?<!(?:HDTV|SDTV|WEB-DL|Blu-Ray|480p|576p|720p|1080p|2160p|DTS-HD|DTS-X|DTS-MA|DTS-ES|-ES|-EN|-CAT|-GER|-FRA|-FRE|-ITA|\d{1,2}-bit|[ ._]\d{4}-\d{2}|-\d{2}))"
    };
}

re!(
    RADARR_RELEASE_GROUP,
    I,
    concat!(
        r"-(?<releasegroup>[a-z0-9]+(?<part2>",
        radarr_not_group!(),
        r"-[a-z0-9]+)?(?!.+?(?:480p|576p|720p|1080p|2160p)))",
        radarr_not_group!(),
        r"(?:\b|[-._ ]|$)|[-._ ]\[(?<releasegroup>[a-z0-9]+)\]$"
    )
);
re!(INVALID_RELEASE_GROUP, I, r"^([se]\d+|[0-9a-f]{8})$");
re!(ANIME_RELEASE_GROUP, I, r"^(?:\[(?<subgroup>(?!\s).+?(?<!\s))\](?:_|-|\s|\.)?)");
re!(
    RADARR_EXCEPTION_EXACT,
    I,
    r"\b(?<releasegroup>KRaLiMaRKo|E\.N\.D|D\-Z0N3|Koten_Gars|BluDragon|ZØNEHD|HQMUX|VARYG|YIFY|YTS(.(MX|LT|AG))?|TMd|Eml HDTeam|LMain|DarQ|BEN THE MEN|TAoE|QxR|126811)\b"
);
re!(
    RADARR_EXCEPTION,
    I,
    r"(?<=[._ \[])(?<releasegroup>(Silence|afm72|Panda|Ghost|MONOLITH|Tigole|Joy|ImE|UTR|t3nzin|Anime Time|Project Angel|Hakata Ramen|HONE|GiLG|Vyndros|SEV|Garshasp|Kappa|Natty|RCVR|SAMPA|YOGI|r00t|EDGE2020|RZeroX|FreetheFish|Anna|Bandi|Qman|theincognito|HDO|DusIctv|DHD|CtrlHD|-ZR-|ADC|XZVN|RH|Kametsu|Celdra)(?=\]|\)))"
);
re!(
    RADARR_CLEAN_RELEASE_GROUP,
    I,
    r"(-(RP|1|NZBGeek|Obfuscated|Obfuscation|Scrambled|sample|Pre|postbot|xpost|Rakuv[a-z0-9]*|WhiteRev|BUYMORE|AsRequested|AlternativeToRequested|GEROV|Z0iDS3N|Chamele0n|4P|4Planet|AlteZachen|RePACKPOST))+$"
);

re!(
    SONARR_RELEASE_GROUP,
    I,
    concat!(
        r"-(?<releasegroup>[A-Za-zÀ-ÖØ-öø-ÿ0-9]+(?<part2>",
        sonarr_not_group!(),
        r"-[A-Za-zÀ-ÖØ-öø-ÿ0-9]+)?(?!.+?(?:HDTV|SDTV|480p|576p|720p|1080p|2160p)))",
        sonarr_not_group!(),
        r"(?:\b|[-._ ]|$)|[-._ ]\[(?<releasegroup>[A-Za-zÀ-ÖØ-öø-ÿ0-9]+)\]$"
    )
);
re!(
    SONARR_EXCEPTION_EXACT,
    I,
    r"(?<releasegroup>(?:D\-Z0N3|Fight-BB|VARYG|E\.N\.D|KRaLiMaRKo|BluDragon|DarQ|KCRT|BEN[_. ]THE[_. ]MEN|TAoE|QxR|Vialle)\b)"
);
re!(
    SONARR_EXCEPTION,
    I,
    r"(?<=[._ \[])(?<releasegroup>(Joy|ImE|UTR|t3nzin|Anime Time|Project Angel|Hakata Ramen|HONE|Vyndros|SEV|Garshasp|Kappa|Natty|RCVR|SAMPA|YOGI|r00t|EDGE2020|Celdra)(?=\]|\)))"
);
// Encoders who release through QxR or another group. Their name stands for the release only
// where the group itself is not named.
re!(
    SONARR_EXCEPTION_MEMBER,
    I,
    r"(?<=[._ \[])(?<releasegroup>(Silence|afm72|Panda|Ghost|MONOLITH|Tigole|RZeroX)(?=\]|\)))"
);
re!(
    SONARR_CLEAN_RELEASE_GROUP,
    I,
    r"^(.*?[-._ ](S\d+E\d+)[-._ ])|(-(RP|1|NZBGeek|\[N-Z-B\]|Obfuscated|Scrambled|sample|Pre|postbot|xpost|Rakuv[a-z0-9]*|WhiteRev|BUYMORE|AsRequested|AlternativeToRequested|GEROV|Z0iDS3N|Chamele0n|4P|4Planet|AlteZachen|RePACKPOST))+$"
);

// The second form, a name in brackets at the end, also leaves out the words that name a
// format: `Album [FLAC]` names no group.
re!(
    LIDARR_RELEASE_GROUP,
    I,
    r"-(?<releasegroup>[a-z0-9]+(?!.+?(?:MP3|ALAC|FLAC|WEB)))(?<!.*?MP3|ALAC|FLAC|WEB)(?:\b|[-._ ]|$)|[-._ ]\[(?!(?:MP3|ALAC|FLAC|WEB|AAC|OGG|WAV|CD|V0|V2|16bit|24bit)\])(?<releasegroup>[a-z0-9]+)\]$"
);
re!(LIDARR_EXCEPTION_EXACT, I, r"(?<releasegroup>(?:D\-Z0N3|Fight-BB|VARYG|E\.N\.D)\b)");
re!(
    LIDARR_EXCEPTION,
    I,
    r"(?<=[._ \[])(?<releasegroup>(Silence|afm72|Panda|Ghost|MONOLITH|Tigole|Joy|ImE|UTR|t3nzin|Anime Time|Project Angel|Hakata Ramen|HONE|Vyndros|SEV|Garshasp|Kappa|Natty|RCVR|SAMPA|YOGI|r00t|EDGE2020|RZeroX)(?=\]|\)))"
);
re!(
    LIDARR_CLEAN_RELEASE_GROUP,
    I,
    r"^(.*?[-._ ])|(-(RP|1|NZBGeek|Obfuscated|Scrambled|sample|Pre|postbot|xpost|Rakuv[a-z0-9]*|WhiteRev|BUYMORE|AsRequested|AlternativeToRequested|GEROV|Z0iDS3N|Chamele0n|4P|4Planet|AlteZachen|RePACKPOST))+$"
);
re!(
    LIDARR_WEBSITE_PREFIX,
    I,
    r"^(?:\[\s*)?(?:www\.)?[-a-z0-9-]{1,256}\.(?:[a-z]{2,6}\.[a-z]{2,6}|xn--[a-z0-9-]{4,}|[a-z]{2,})\b(?:\s*\]|[ -]{2,})[ -]*"
);
re!(LIDARR_RELEASE_TOKEN_PREFIX, I, r"^(\[(TR24|OF)\])*\s*");

/// The last match's group, unless it is a number (or, for Radarr and Sonarr, looks like an
/// episode number or a hash).
fn last_group(regex: &super::netre::NetRegex, title: &str, check_invalid: bool) -> Option<String> {
    let matches = regex.captures_all(title);
    let last = matches.last()?;
    let group = last.value("releasegroup");
    if parse_int(group).is_some() {
        return None;
    }
    if check_invalid && INVALID_RELEASE_GROUP.is_match(group) {
        return None;
    }
    Some(group.to_string())
}

fn last_exception(regex: &super::netre::NetRegex, title: &str) -> Option<String> {
    regex.captures_all(title).last().map(|m| m.value("releasegroup").to_string())
}

/// Radarr's `ReleaseGroupParser.ParseReleaseGroup`.
pub(crate) fn radarr_release_group(title: &str) -> Option<String> {
    let title = remove_file_extension(ReleaseKind::Movie, title.trim());
    let title = WEBSITE_PREFIX.replace(&title, "");
    let title = CLEAN_TORRENT_SUFFIX.replace(&title, "");
    if let Some(anime) = ANIME_RELEASE_GROUP.captures(&title) {
        return Some(anime.value("subgroup").to_string());
    }
    let title = RADARR_CLEAN_RELEASE_GROUP.replace(&title, "");
    if let Some(group) = last_exception(&RADARR_EXCEPTION_EXACT, &title) {
        return Some(group);
    }
    if let Some(group) = last_exception(&RADARR_EXCEPTION, &title) {
        return Some(group);
    }
    last_group(&RADARR_RELEASE_GROUP, &title, true)
}

/// Sonarr's `ParseReleaseGroup`.
pub(crate) fn sonarr_release_group(title: &str) -> Option<String> {
    let mut title = remove_file_extension(ReleaseKind::Episode, title.trim());
    for (regex, replacement) in super::episode::PRE_SUBSTITUTION.iter() {
        if regex.try_replace(&mut title, replacement) {
            break;
        }
    }
    let title = WEBSITE_PREFIX.replace(&title, "");
    let title = CLEAN_TORRENT_SUFFIX.replace(&title, "");
    if let Some(anime) = ANIME_RELEASE_GROUP.captures(&title) {
        return Some(anime.value("subgroup").to_string());
    }
    let title = SONARR_CLEAN_RELEASE_GROUP.replace(&title, "");
    if let Some(group) = last_exception(&SONARR_EXCEPTION, &title) {
        return Some(group);
    }
    if let Some(group) = last_exception(&SONARR_EXCEPTION_EXACT, &title) {
        return Some(group);
    }
    if let Some(group) = last_exception(&SONARR_EXCEPTION_MEMBER, &title) {
        return Some(group);
    }
    last_group(&SONARR_RELEASE_GROUP, &title, true)
}

/// Lidarr's `ParseReleaseGroup`.
pub(crate) fn lidarr_release_group(title: &str) -> Option<String> {
    let title = remove_file_extension(ReleaseKind::Music, title.trim());
    let title = LIDARR_WEBSITE_PREFIX.replace(&title, "");
    let title = LIDARR_RELEASE_TOKEN_PREFIX.replace(&title, "");
    if let Some(anime) = ANIME_RELEASE_GROUP.captures(&title) {
        return Some(anime.value("subgroup").to_string());
    }
    let title = LIDARR_CLEAN_RELEASE_GROUP.replace(&title, "");
    if let Some(group) = last_exception(&LIDARR_EXCEPTION, &title) {
        return Some(group);
    }
    if let Some(group) = last_exception(&LIDARR_EXCEPTION_EXACT, &title) {
        return Some(group);
    }
    last_group(&LIDARR_RELEASE_GROUP, &title, false)
}
