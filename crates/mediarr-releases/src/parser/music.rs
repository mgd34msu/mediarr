//! Music release titles: Lidarr's `Parser.ParseAlbumTitle` and the helpers around it.

use chrono::{Datelike, Utc};

use super::common::{
    has_letter_or_digit, is_password_yenc, non_blank, parse_int, parse_long, re, re_list, remove_accent,
    remove_file_extension, trim_chars,
};
use super::group::lidarr_release_group;
use super::model::ParsedAlbum;
use super::netre::{CS, Caps, I};
use super::quality::parse_audio_quality;
use crate::kind::ReleaseKind;
use crate::quality::QualityModel;

re_list!(
    REPORT_ALBUM_TITLE,
    [
        // ruTracker: (Genre) [Source]? Artist - Discography.
        (
            I,
            r"^(?:\(.+?\))(?:\W*(?:\[(?<source>.+?)\]))?\W*(?<artist>.+?)(?: - )(?<discography>Discography|Discografia).+?(?<startyear>\d{4}).+?(?<endyear>\d{4})"
        ),
        // Artist - Discography with two years.
        (
            I,
            r"^(?<artist>.+?)(?: - )(?:.+?)?(?<discography>Discography|Discografia).+?(?<startyear>\d{4}).+?(?<endyear>\d{4})"
        ),
        // Artist - Discography with an end year.
        (I, r"^(?<artist>.+?)(?: - )(?:.+?)?(?<discography>Discography|Discografia).+?(?<endyear>\d{4})"),
        // Artist Discography with two years.
        (
            I,
            r"^(?<artist>.+?)\W*(?<discography>Discography|Discografia).+?(?<startyear>\d{4}).+?(?<endyear>\d{4})"
        ),
        // Artist Discography with an end year.
        (I, r"^(?<artist>.+?)\W*(?<discography>Discography|Discografia).+?(?<endyear>\d{4})"),
        // Artist Discography.
        (I, r"^(?<artist>.+?)\W*(?<discography>Discography|Discografia)"),
        // ruTracker: (Genre) [Source]? Artist - Album - Year.
        (
            I,
            r"^(?:\(.+?\))(?:\W*(?:\[(?<source>.+?)\]))?\W*(?<artist>.+?)(?: - )(?<album>.+?)(?: - )(?<releaseyear>\d{4})"
        ),
        // Artist-Album-Version-Source-Year: Imagine Dragons-Smoke And Mirrors-Deluxe Edition-2CD-FLAC-2015-JLM.
        (
            I,
            r"^(?<artist>.+?)[-](?<album>.+?)[-](?:[\(|\[]?)(?<version>.+?(?:Edition)?)(?:[\)|\]]?)[-](?<source>\d?CD|WEB).+?(?<releaseyear>\d{4})"
        ),
        // Artist-Album-Source-Year: Dani_Sbert-Togheter-WEB-2017-FURY.
        (I, r"^(?<artist>.+?)[-](?<album>.+?)[-](?<source>\d?CD|WEB).+?(?<releaseyear>\d{4})"),
        // Artist - Album (Year), strict.
        (I, r"^(?:(?<artist>.+?)(?: - )+)(?<album>.+?)\W*\([^\[\]]*?(?<releaseyear>\d{4})"),
        // Artist - Album (Year).
        (I, r"^(?:(?<artist>.+?)(?: - )+)(?<album>.+?)\W*\((?<releaseyear>\d{4})"),
        // Artist - Album - Year [something].
        (I, r"^(?:(?<artist>.+?)(?: - )+)(?<album>.+?)\W*(?: - )(?<releaseyear>\d{4})\W*(?:\(|\[)"),
        // Artist - Album [something] or Artist - Album (something).
        (I, r"^(?:(?<artist>.+?)(?: - )+)(?<album>.+?)\W*(?:\(|\[)"),
        // Artist - Album Year.
        (I, r"^(?:(?<artist>.+?)(?: - )+)(?<album>.+?)\W*(?<releaseyear>\d{4})"),
        // Artist-Album (Year), strict, no space around the hyphen.
        (I, r"^(?:(?<artist>.+?)(?:-)+)(?<album>.+?)\W*\([^\[\]]*?(?<releaseyear>\d{4})"),
        // Artist-Album (Year), no space around the hyphen.
        (I, r"^(?:(?<artist>.+?)(?:-)+)(?<album>.+?)\W*\((?<releaseyear>\d{4})"),
        // Artist-Album [something] or Artist-Album (something).
        (I, r"^(?:(?<artist>.+?)(?:-)+)(?<album>.+?)\W*(?:\(|\[)"),
        // Artist-Album-something-Year.
        (I, r"^(?:(?<artist>.+?)(?:-)+)(?<album>.+?)(?:-.+?)(?<releaseyear>\d{4})"),
        // Artist-Album Year.
        (I, r"^(?:(?<artist>.+?)(?:-)+)(?:(?<album>.+?)(?:-)+)(?<releaseyear>\d{4})"),
        // Artist - Year - Album, with or without spaces around the hyphens.
        (I, r"^(?:(?<artist>.+?)(?:-))(?<releaseyear>\d{4})(?:-)(?<album>[^-]+)"),
        // Artist - Year - Album, with spaces around the hyphens.
        (I, r"^(?:(?<artist>.+?)(?:\s?-\s?))(?<releaseyear>\d{4})(?:\s?-\s?)(?<album>[^-]+)"),
    ]
);

re_list!(
    REJECT_HASHED_RELEASES,
    [
        (CS, r"^[0-9a-zA-Z]{32}"),
        (CS, r"^[a-z0-9]{24}$"),
        (CS, r"^[A-Z]{11}\d{3}$"),
        (CS, r"^[a-z]{12}\d{3}$"),
        (CS, r"^Backup_\d{5,}S\d{2}-\d{2}$"),
        (CS, r"^123$"),
        (I, r"^abc$"),
        (I, r"^b00bs$"),
    ]
);

re!(NORMALIZE, I, r"((?:\b|_)(?<!^)([aà](?!$)|an|the|and|or|of)(?!$)(?:\b|_))|\W|_");
re!(PERCENT, CS, r"(?<=\b\d+)%");
re!(
    SIMPLE_TITLE,
    I,
    r"(?:(480|720|1080|2160|320)[ip]|[xh][\W_]?26[45]|DD\W?5\W1|[<>*|]|848x480|1280x720|1920x1080|3840x2160|4096x2160|(8|10)b(it)?)\s*"
);
re!(
    WEBSITE_PREFIX,
    I,
    r"^(?:\[\s*)?(?:www\.)?[-a-z0-9-]{1,256}\.(?:[a-z]{2,6}\.[a-z]{2,6}|xn--[a-z0-9-]{4,}|[a-z]{2,})\b(?:\s*\]|[ -]{2,})[ -]*"
);
re!(
    WEBSITE_POSTFIX,
    I,
    r"(?:\[\s*)?(?:www\.)?[-a-z0-9-]{1,256}\.(?:xn--[a-z0-9-]{4,}|[a-z]{2,6})\b(?:\s*\])$"
);
re!(
    AIR_DATE,
    I,
    r"^(.*?)(?<!\d)((?<airyear>\d{4})[_.-](?<airmonth>[0-1][0-9])[_.-](?<airday>[0-3][0-9])|(?<airmonth>[0-1][0-9])[_.-](?<airday>[0-3][0-9])[_.-](?<airyear>\d{4}))(?!\d)"
);
re!(
    SIX_DIGIT_AIR_DATE,
    I,
    r"(?<=[_.-])(?<airdate>(?<!\d)(?<airyear>[1-9]\d{1})(?<airmonth>[0-1][0-9])(?<airday>[0-3][0-9]))(?=[_.-])"
);
re!(CLEAN_TORRENT_SUFFIX, I, r"\[(?:ettv|rartv|rarbg|cttv)\]$");
re!(WORD_DELIMITER, CS, r"(\s|\.|,|_|-|=|\|)+");
re!(PUNCTUATION, CS, r"[^\w\s]");
re!(COMMON_WORD, I, r"\b(a|an|the|and|or|of)\b\s?");
re!(DUPLICATE_SPACES, CS, r"\s{2,}");
re!(REQUEST_INFO, CS, r"\[.+?\]");

/// What Lidarr reads from a music release title.
#[derive(Debug, Clone)]
pub(crate) struct AlbumParse {
    pub album: ParsedAlbum,
    pub quality: QualityModel,
    pub release_group: Option<String>,
    pub release_hash: Option<String>,
}

fn validate(title: &str) -> bool {
    if is_password_yenc(title) || !has_letter_or_digit(title) {
        return false;
    }
    let without_extension = remove_file_extension(ReleaseKind::Music, title);
    !REJECT_HASHED_RELEASES.iter().any(|r| r.is_match(&without_extension))
}

/// Lidarr's `ParseAlbumTitle`.
pub(crate) fn parse_album_title(title: &str) -> Option<AlbumParse> {
    if !validate(title) {
        return None;
    }
    let release_title = remove_file_extension(ReleaseKind::Music, title);
    let simple_title = SIMPLE_TITLE.replace(&release_title, "");
    let simple_title = WEBSITE_PREFIX.replace(&simple_title, "");
    let simple_title = WEBSITE_POSTFIX.replace(&simple_title, "");
    let mut simple_title = CLEAN_TORRENT_SUFFIX.replace(&simple_title, "");

    if let Some(found) = AIR_DATE.captures(&simple_title) {
        simple_title = format!(
            "{}{}.{}.{}",
            found.number(1).map_or("", |c| c.text),
            found.value("airyear"),
            found.value("airmonth"),
            found.value("airday")
        );
    }
    if let Some(found) = SIX_DIGIT_AIR_DATE.captures(&simple_title) {
        let (year, month, day) = (found.value("airyear"), found.value("airmonth"), found.value("airday"));
        if month != "00" || day != "00" {
            let fixed = format!("20{year}.{month}.{day}");
            let airdate = found.value("airdate").to_string();
            simple_title = simple_title.replace(&airdate, &fixed);
        }
    }

    for regex in REPORT_ALBUM_TITLE.iter() {
        let Some(found) = regex.captures(&simple_title) else {
            continue;
        };
        let album = parse_match(&found);
        let quality = parse_audio_quality(title, None, 0, 0);
        let mut release_group = lidarr_release_group(&release_title);
        if let Some(subgroup) = found.get("subgroup").and_then(|g| non_blank(g.text)) {
            release_group = Some(subgroup);
        }
        let release_hash = found.get("hash").and_then(|hash| {
            let value = trim_chars(hash.text, &['[', ']']);
            if value == "1280x720" { None } else { non_blank(value) }
        });
        return Some(AlbumParse { album, quality, release_group, release_hash });
    }
    None
}

fn clean_part(text: &str) -> String {
    let text = text.replace(['.', '_'], " ");
    trim_chars(&REQUEST_INFO.replace(&text, ""), &[' ']).to_string()
}

/// `ParseAlbumMatchCollection`.
fn parse_match(found: &Caps<'_, '_>) -> ParsedAlbum {
    let artist_name = clean_part(found.value("artist"));
    let album_title = clean_part(found.value("album"));
    let release_version = clean_part(found.value("version"));

    // `ExtractYear`: years before 1900 or after next year are not taken.
    let release_year = found.get("releaseyear").and_then(|y| parse_int(y.text)).filter(|year| {
        let current = Utc::now().year();
        *year >= 1900 && *year <= current + 1
    });

    let mut album = ParsedAlbum {
        artist_name,
        album_title,
        release_date: release_year.map(|y| y.to_string()),
        release_year,
        release_version: non_blank(&release_version),
        ..ParsedAlbum::default()
    };

    if found.ok("discography") {
        let start = parse_int(found.value("startyear")).unwrap_or(0);
        let end = parse_int(found.value("endyear")).unwrap_or(0);
        album.discography = true;
        if start > 0 && end > 0 {
            album.discography_start = Some(start);
            album.discography_end = Some(end);
        } else if end > 0 {
            album.discography_end = Some(end);
        }
        album.album_title = "Discography".to_string();
    }
    album
}

/// Lidarr's `CleanArtistName`: the name as Lidarr compares it.
pub(crate) fn clean_artist_name(name: &str) -> String {
    if parse_long(name).is_some() {
        return name.to_string();
    }
    let name = PERCENT.replace(name, "percent");
    remove_accent(&NORMALIZE.replace(&name, "").to_lowercase())
}

/// Lidarr's `NormalizeTitle`.
pub(crate) fn normalize_title(title: &str) -> String {
    let title = WORD_DELIMITER.replace(title, " ");
    let title = PUNCTUATION.replace(&title, "");
    let title = COMMON_WORD.replace(&title, "");
    let title = DUPLICATE_SPACES.replace(&title, " ");
    title.trim().to_lowercase()
}
