//! What the parsers of the three applications share: file extensions, accents, the cleanup of
//! site prefixes and tracker suffixes (upstream's `ParserCommon`, `FileExtensions`,
//! `MediaFileExtensions` and string extensions).

use std::sync::LazyLock;

use unicode_normalization::UnicodeNormalization;

use super::netre::{CS, I, NetRegex};
use crate::kind::ReleaseKind;
use crate::quality::{self, Quality};

/// Builds a lazily compiled upstream pattern.
macro_rules! re {
    ($name:ident, $opts:expr, $pattern:expr) => {
        pub(crate) static $name: std::sync::LazyLock<$crate::parser::netre::NetRegex> =
            std::sync::LazyLock::new(|| $crate::parser::netre::NetRegex::new($pattern, $opts));
    };
}
pub(crate) use re;

/// Builds a lazily compiled list of upstream patterns.
macro_rules! re_list {
    ($name:ident, [$(($opts:expr, $pattern:expr)),* $(,)?]) => {
        pub(crate) static $name: std::sync::LazyLock<Vec<$crate::parser::netre::NetRegex>> =
            std::sync::LazyLock::new(|| vec![$($crate::parser::netre::NetRegex::new($pattern, $opts)),*]);
    };
}
pub(crate) use re_list;

re!(FILE_EXTENSION, I, r"\.[a-z0-9]{2,4}$");

// Radarr's ParserCommon; Sonarr's parser has the same three patterns.
re!(
    WEBSITE_PREFIX,
    I,
    r"^(?:(?:\[|\()\s*)?(?:www\.)?[-a-z0-9-]{1,256}\.(?<!Naruto-Kun\.)(?:[a-z]{2,6}\.[a-z]{2,6}|xn--[a-z0-9-]{4,}|[a-z]{2,})\b(?:\s*(?:\]|\))|[ -]{2,})[ -]*"
);
re!(
    WEBSITE_POSTFIX,
    I,
    r"(?:\[\s*)?(?:www\.)?[-a-z0-9-]{1,256}\.(?:xn--[a-z0-9-]{4,}|[a-z]{2,6})\b(?:\s*\])$"
);
re!(CLEAN_TORRENT_SUFFIX, I, r"\[(?:ettv|rartv|rarbg|cttv|publichd)\]$");

static NON_SPACING_MARK: LazyLock<NetRegex> = LazyLock::new(|| NetRegex::new(r"\p{Mn}", CS));

/// The extensions of media files of the kind and the quality each implies
/// (`MediaFileExtensions`).
pub(crate) fn media_extensions(kind: ReleaseKind) -> &'static [(&'static str, Quality)] {
    use quality::episode as e;
    use quality::movie as m;
    use quality::music as a;
    static MOVIE: LazyLock<Vec<(&'static str, Quality)>> = LazyLock::new(|| {
        let mut list = vec![(".webm", m::UNKNOWN)];
        list.extend(SD_EXTENSIONS.iter().map(|e| (*e, m::SDTV)));
        list.extend([
            (".img", m::DVD),
            (".iso", m::DVD),
            (".vob", m::DVD),
            (".mkv", m::WEBDL720P),
            (".mk3d", m::WEBDL720P),
            (".ts", m::SDTV),
            (".wtv", m::SDTV),
            (".m2ts", m::BLURAY720P),
        ]);
        list
    });
    static EPISODE: LazyLock<Vec<(&'static str, Quality)>> = LazyLock::new(|| {
        let mut list = vec![(".webm", e::UNKNOWN)];
        list.extend(SD_EXTENSIONS.iter().map(|x| (*x, e::SDTV)));
        list.extend([
            (".img", e::DVD),
            (".iso", e::DVD),
            (".vob", e::DVD),
            (".mkv", e::HDTV720P),
            (".ts", e::HDTV720P),
            (".wtv", e::HDTV720P),
            (".m2ts", e::BLURAY720P),
        ]);
        list
    });
    static MUSIC: [(&str, Quality); 16] = [
        (".mp2", a::UNKNOWN),
        (".mp3", a::UNKNOWN),
        (".m4a", a::UNKNOWN),
        (".m4b", a::UNKNOWN),
        (".m4p", a::UNKNOWN),
        (".ogg", a::UNKNOWN),
        (".oga", a::UNKNOWN),
        (".opus", a::UNKNOWN),
        (".wma", a::WMA),
        (".wav", a::WAV),
        (".wv", a::WAVPACK),
        (".flac", a::FLAC),
        (".ape", a::APE),
        (".aif", a::UNKNOWN),
        (".aiff", a::UNKNOWN),
        (".aifc", a::UNKNOWN),
    ];
    match kind {
        ReleaseKind::Movie => &MOVIE,
        ReleaseKind::Episode => &EPISODE,
        ReleaseKind::Music => &MUSIC,
    }
}

/// The extensions both Radarr and Sonarr take for standard definition television.
const SD_EXTENSIONS: [&str; 38] = [
    ".m4v", ".3gp", ".nsv", ".ty", ".strm", ".rm", ".rmvb", ".m3u", ".ifo", ".mov", ".qt", ".divx", ".xvid",
    ".bivx", ".nrg", ".pva", ".wmv", ".asf", ".asx", ".ogm", ".ogv", ".m2v", ".avi", ".bin", ".dat",
    ".dvr-ms", ".mpg", ".mpeg", ".mp4", ".avc", ".vp3", ".svq3", ".nuv", ".viv", ".dv", ".fli", ".flv",
    ".wpl",
];

/// The extensions of disc images (`MediaFileExtensions.DiskExtensions`).
pub(crate) const DISK_EXTENSIONS: [&str; 3] = [".img", ".iso", ".vob"];

/// The quality a file extension implies (`GetQualityForExtension`): unknown when it implies none.
pub(crate) fn quality_for_extension(kind: ReleaseKind, extension: &str) -> Quality {
    media_extensions(kind)
        .iter()
        .find(|(e, _)| e.eq_ignore_ascii_case(extension))
        .map_or_else(|| quality::unknown(kind), |(_, q)| *q)
}

/// `Path.GetExtension`: from the last dot of the file name, empty when there is none.
pub(crate) fn path_extension(name: &str) -> &str {
    let file = name.rsplit('/').next().unwrap_or(name);
    match file.rfind('.') {
        Some(dot) if dot + 1 < file.len() => &file[dot..],
        _ => "",
    }
}

/// `RemoveFileExtension`: drops the extension when it is one of a media file of the kind or of
/// a usenet file.
pub(crate) fn remove_file_extension(kind: ReleaseKind, title: &str) -> String {
    FILE_EXTENSION.replace_with(title, |caps| {
        let extension = caps.whole().text.to_lowercase();
        let media = media_extensions(kind).iter().any(|(e, _)| *e == extension);
        if media || extension == ".par2" || extension == ".nzb" {
            String::new()
        } else {
            caps.whole().text.to_string()
        }
    })
}

/// Undoes a title written backwards: the title without its extension, reversed, then the
/// extension.
pub(crate) fn reverse_title(kind: ReleaseKind, title: &str) -> String {
    let without_extension = remove_file_extension(kind, title);
    let reversed: String = without_extension.chars().rev().collect();
    let rest = title.get(without_extension.len()..).unwrap_or("");
    format!("{reversed}{rest}")
}

/// `RemoveAccent`: decomposes the text and drops the non-spacing marks.
pub(crate) fn remove_accent(text: &str) -> String {
    let decomposed: String = text.nfd().collect();
    NON_SPACING_MARK.replace(&decomposed, "")
}

/// Whether the text has a letter or a digit (`title.Any(char.IsLetterOrDigit)`).
pub(crate) fn has_letter_or_digit(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Upstream rejects titles of encrypted posts.
pub(crate) fn is_password_yenc(title: &str) -> bool {
    let lower = title.to_lowercase();
    lower.contains("password") && lower.contains("yenc")
}

/// `ContainsIgnoreCase`.
pub(crate) fn contains_ignore_case(text: &str, needle: &str) -> bool {
    text.to_lowercase().contains(&needle.to_lowercase())
}

/// `int.TryParse` with the invariant culture: optional white space and sign, ASCII digits.
pub(crate) fn parse_int(text: &str) -> Option<i32> {
    let trimmed = text.trim();
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    trimmed.strip_prefix('+').unwrap_or(trimmed).parse::<i32>().ok()
}

/// `long.TryParse`.
pub(crate) fn parse_long(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    trimmed.strip_prefix('+').unwrap_or(trimmed).parse::<i64>().ok()
}

/// `string.Trim(chars)`.
pub(crate) fn trim_chars<'a>(text: &'a str, chars: &[char]) -> &'a str {
    text.trim_matches(|c| chars.contains(&c))
}

/// Cuts the text at a byte offset that came from another string, moving forward to the next
/// character boundary when the offset falls inside a character.
pub(crate) fn tail_from(text: &str, offset: usize) -> &str {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset += 1;
    }
    &text[offset..]
}

/// A value that is not blank.
pub(crate) fn non_blank(text: &str) -> Option<String> {
    if text.trim().is_empty() { None } else { Some(text.to_string()) }
}
