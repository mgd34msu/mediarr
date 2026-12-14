//! Telling the files of a metadata writer that are already on disk (upstream's
//! `ExistingMetadataImporter` and each writer's `FindMetadataFile`).

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

pub static XBMC_IMAGES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:poster|banner|fanart|clearart|discart|keyart|landscape|logo|backdrop|clearlogo|cover|disc)\.(?:png|jpe?g)")
        .expect("a valid pattern")
});

pub static XBMC_FILE_IMAGES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:-thumb|-poster|-banner|-fanart|-clearart|-discart|-keyart|-landscape|-logo|-backdrop|-clearlogo)\.(?:png|jpe?g)")
        .expect("a valid pattern")
});

pub static XBMC_SEASON_IMAGES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^season(?:\d{2,}|-all|-specials)-(?:poster|banner|fanart)\.(?:png|jpe?g)")
        .expect("a valid pattern")
});

static XBMC_TAGS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<(movie|tvshow|episodedetails|artist|album|musicvideo)>").expect("a valid pattern")
});

static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^0-9])(?:19|20)[0-9]{2}(?:[^0-9]|$)").expect("a valid pattern"));

/// The largest file looked into for the tags of a Kodi file.
pub const LARGEST_NFO: u64 = 10 * 1024 * 1024;

/// Whether the text has some of the tags Kodi's files have.
pub fn is_xbmc_nfo(contents: &str) -> bool {
    XBMC_TAGS.is_match(contents)
}

/// Extensions of files that are subtitles, which are never looked at.
pub const SUBTITLE_EXTENSIONS: [&str; 12] =
    ["srt", "ass", "ssa", "sub", "idx", "vtt", "sup", "smi", "psb", "ttml", "dfxp", "usf"];

/// Whether a file name has the look of a movie's: a name with the year of its release in it.
pub fn looks_like_movie(name: &str) -> bool {
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    YEAR.is_match(&stem)
}
