//! Reading a music release's name with the artist and albums a search is for, when the
//! patterns alone cannot read it or take part of the artist's name for the album, as with
//! `Jay-Z-The_Blueprint` (upstream Lidarr's `ParseAlbumTitleWithSearchCriteria`). A name is
//! read only when the artist stands at its start and an album right after it, or after a year.

use chrono::{Datelike, Utc};

use crate::kind::ReleaseKind;
use crate::parser::clean_title_for;
use crate::parser::model::ParsedAlbum;

/// The most words of a name that are looked at as the artist's.
const ARTIST_WORDS: usize = 12;

/// The words of a text, each with the text after it. Apostrophes and combining accents are part
/// of their word.
fn words_with_rest(text: &str) -> Vec<(&str, &str)> {
    let in_word = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '\u{300}'..='\u{36f}');
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(in_word) {
        let from = &rest[start..];
        let (word, after) = from.split_at(from.find(|c| !in_word(c)).unwrap_or(from.len()));
        out.push((word, after));
        rest = after;
    }
    out
}

fn words(text: &str) -> Vec<&str> {
    words_with_rest(text).into_iter().map(|(word, _)| word).collect()
}

/// A release's name without the groups in brackets it starts with, such as a site's tag.
fn without_tags(title: &str) -> &str {
    let mut rest = title.trim_start();
    while let Some(close) = match rest.chars().next() {
        Some('[') => Some(']'),
        Some('(') => Some(')'),
        _ => None,
    } {
        let Some(end) = rest.find(close) else { break };
        rest = rest[end + 1..].trim_start_matches([' ', '.', '_', '-']);
    }
    rest
}

/// A word as it is compared: without case and accents. None for "and", which names write as `&`
/// just as often.
fn compared(word: &str) -> Option<String> {
    Some(clean_title_for(ReleaseKind::Music, word)).filter(|word| !word.is_empty() && word != "and")
}

fn year(word: &str) -> Option<i32> {
    let year = word.parse().ok().filter(|_| word.len() == 4)?;
    (1900..=Utc::now().year() + 1).contains(&year).then_some(year)
}

/// Whether a word after an album's name makes it the name of a later one: a volume or part.
fn another_volume(word: &str) -> bool {
    matches!(word, "ii" | "iii" | "iv" | "vol" | "volume" | "pt" | "part")
        || matches!(word.parse::<u8>(), Ok(2..=9) if word.len() == 1)
}

/// Words that say of what kind, edition, source or format a release is: an album's name is over
/// before them.
const ABOUT_THE_RELEASE: &str = "album ep lp single ost soundtrack remaster remastered deluxe expanded \
    special limited anniversary collectors bonus edition version reissue retail promo proper repack \
    explicit clean mono stereo web webrip digital cd cdda cds cdm cdep cdr disc vinyl dvd dvda sacd bluray \
    flac alac wav ape wavpack lossless hires hi mp3 aac m4a ogg opus vbr cbr v0 v2 kbps khz bit";

/// Whether an album's name is over where `rest` follows it. A name that goes on with other words
/// is that of another album: `Night Walk` is not `Night`.
fn is_over(rest: &str, scene: bool) -> bool {
    let next = rest.trim_start_matches([' ', '_', '.']);
    let Some(first) = next.chars().next() else { return true };
    // Scene names write the spaces of a name as `_` and put `-` between its parts.
    if matches!(first, '(' | '[' | '{') || (scene && first == '-') {
        return true;
    }
    let Some(word) = words(rest).first().map(|word| word.to_lowercase().replace(['\'', '\u{2019}'], ""))
    else {
        return true;
    };
    let about = |word: &str| ABOUT_THE_RELEASE.split_whitespace().any(|known| known == word);
    // `cd1`, `24bit`, `320kbps`, `10th` of an anniversary.
    let bare = word.trim_matches(|c: char| c.is_ascii_digit());
    year(&word).is_some()
        || about(&word)
        || matches!(word.as_str(), "16" | "24" | "192" | "256" | "320")
        || (bare.len() < word.len() && (about(bare) || matches!(bare, "st" | "nd" | "rd" | "th")))
}

/// The artist and album a release's name holds: `is_artist` says whether a text is a name of
/// the artist searched for, and `albums` are the names of all the artist's albums. Of several
/// that fit, the longest is meant, so that a later album is not taken for the one its name
/// starts with.
pub(crate) fn read_album(
    title: &str,
    is_artist: impl Fn(&str) -> bool,
    albums: &[&str],
) -> Option<ParsedAlbum> {
    let title = without_tags(title);
    // Where every part is one word, a scene name has no `_`.
    let scene = title.contains('_') || !title.trim().contains(' ');
    let with_rest = words_with_rest(title);
    let words: Vec<&str> = with_rest.iter().map(|(word, _)| *word).collect();
    // How many words the artist takes, and the name they stand for.
    let (artist_words, artist_name) = (1..=words.len().min(ARTIST_WORDS))
        .rev()
        .map(|n| (n, words[..n].join(" ")))
        .find(|(_, name)| is_artist(name))
        .or_else(|| {
            let various = words.first()?.eq_ignore_ascii_case("va") && is_artist("Various Artists");
            various.then(|| (1, "Various Artists".to_string()))
        })?;
    let (rest, after): (Vec<String>, Vec<&str>) =
        with_rest[artist_words..].iter().filter_map(|(word, after)| Some((compared(word)?, *after))).unzip();
    // Where an album's name can start: after the artist, or after a year that follows it.
    let starts: Vec<usize> = std::iter::once(0)
        .chain(rest.iter().enumerate().filter(|(_, word)| year(word).is_some()).map(|(i, _)| i + 1))
        .collect();
    let (album, start, length) = albums
        .iter()
        .filter_map(|album| {
            let wanted: Vec<String> = self::words(album).into_iter().filter_map(compared).collect();
            let start = *starts.iter().find(|s| {
                !wanted.is_empty()
                    && rest[**s..].starts_with(&wanted)
                    && !rest.get(**s + wanted.len()).is_some_and(|word| another_volume(word))
                    && is_over(after[**s + wanted.len() - 1], scene)
            })?;
            Some((*album, start, wanted.len()))
        })
        .max_by_key(|(album, _, length)| (*length, album.len()))?;
    let release_year = rest[start + length..]
        .iter()
        .find_map(|word| year(word))
        .or_else(|| rest[..start].iter().find_map(|word| year(word)));
    Some(ParsedAlbum {
        artist_name,
        album_title: album.to_string(),
        release_date: release_year.map(|y| y.to_string()),
        release_year,
        ..ParsedAlbum::default()
    })
}
