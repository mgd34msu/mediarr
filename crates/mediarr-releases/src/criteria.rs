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

/// The words of a text. Apostrophes and combining accents are part of their word.
fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '\u{300}'..='\u{36f}')))
        .filter(|word| !word.is_empty())
        .collect()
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

/// Words as they are compared: without case and accents, and without "and", which names
/// write as `&` just as often.
fn compared(words: &[&str]) -> Vec<String> {
    words
        .iter()
        .map(|word| clean_title_for(ReleaseKind::Music, word))
        .filter(|word| !word.is_empty() && word != "and")
        .collect()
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

/// The artist and album a release's name holds: `is_artist` says whether a text is a name of
/// the artist searched for, and `albums` are the names of all the artist's albums. Of several
/// that fit, the longest is meant, so that a later album is not taken for the one its name
/// starts with.
pub(crate) fn read_album(
    title: &str,
    is_artist: impl Fn(&str) -> bool,
    albums: &[&str],
) -> Option<ParsedAlbum> {
    let words = words(without_tags(title));
    // How many words the artist takes, and the name they stand for.
    let (artist_words, artist_name) = (1..=words.len().min(ARTIST_WORDS))
        .rev()
        .map(|n| (n, words[..n].join(" ")))
        .find(|(_, name)| is_artist(name))
        .or_else(|| {
            let various = words.first()?.eq_ignore_ascii_case("va") && is_artist("Various Artists");
            various.then(|| (1, "Various Artists".to_string()))
        })?;
    let rest = compared(&words[artist_words..]);
    // Where an album's name can start: after the artist, or after a year that follows it.
    let starts: Vec<usize> = std::iter::once(0)
        .chain(rest.iter().enumerate().filter(|(_, word)| year(word).is_some()).map(|(i, _)| i + 1))
        .collect();
    let (album, start, length) = albums
        .iter()
        .filter_map(|album| {
            let wanted = compared(&self::words(album));
            let start = *starts.iter().find(|s| {
                !wanted.is_empty()
                    && rest[**s..].starts_with(&wanted)
                    && !rest.get(**s + wanted.len()).is_some_and(|word| another_volume(word))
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
