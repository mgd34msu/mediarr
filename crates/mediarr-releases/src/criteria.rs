//! Reading a music release's name with the artist and albums a search is for, when the
//! patterns alone cannot read it or take part of the artist's name for the album, as with
//! `Jay-Z-The_Blueprint` (upstream Lidarr's `ParseAlbumTitleWithSearchCriteria`). A name is
//! read only when the artist stands at its start and an album right after it, or after a year.

use std::cmp::Reverse;
use std::sync::LazyLock;

use chrono::{Datelike, Utc};
use regex::Regex;

use crate::kind::ReleaseKind;
use crate::parser::clean_title_for;
use crate::parser::model::ParsedAlbum;

/// The most words of a name that are looked at as the artist's.
const ARTIST_WORDS: usize = 12;

/// Whether a character is part of a word. Apostrophes and combining accents are.
fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '\u{300}'..='\u{36f}')
}

/// The words of a text, each with the text after it.
fn words_with_rest(text: &str) -> Vec<(&str, &str)> {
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

fn compared_words(text: &str) -> impl Iterator<Item = String> {
    words(text).into_iter().filter_map(compared)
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

/// A release that is no whole album.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Short {
    Ep,
    Single,
}

/// Whether the name of a release says after the name of what it holds that it is an EP or a
/// single. That is another release than the album of that name: `Hybrid Theory EP` is not
/// `Hybrid Theory`.
pub(crate) fn said_short(title: &str, album: &str) -> Option<Short> {
    let (said, name): (Vec<String>, Vec<String>) =
        (compared_words(without_tags(title)).collect(), compared_words(album).collect());
    if name.is_empty() {
        return None;
    }
    // An album can be called what its artist is called, who stands first.
    let start = said.windows(name.len()).rposition(|words| *words == *name)?;
    let rest = &said[start + name.len()..];
    rest.iter().enumerate().find_map(|(place, word)| {
        let before = place.checked_sub(1).map_or("", |place| &rest[place]);
        let after = rest.get(place + 1).map_or("", String::as_str);
        // `2 CDS` are discs, and an album can come with an EP.
        if before.len() < 3 && before.parse::<u8>().is_ok()
            || matches!(before, "bonus" | "incl" | "including" | "with" | "plus")
        {
            return None;
        }
        match word.trim_end_matches(|c: char| c.is_ascii_digit()) {
            "ep" | "cdep" => Some(Short::Ep),
            "single" if matches!(after, "disc" | "disk" | "cd" | "lp" | "layer" | "sided") => None,
            "single" | "cds" | "cdm" => Some(Short::Single),
            _ => None,
        }
    })
}

/// What the words after an album's name are when the name is over: they say of what kind, edition,
/// source or format the release is. Each word has a space after it.
static ABOUT_THE_RELEASE: LazyLock<Regex> = LazyLock::new(|| {
    // Whatever follows them, with a number or without: `cd1`, `3xcd`, `24bit`, `10th`.
    let clear = concat!(
        "(?:(?:[0-9]+x?)?(?:album|ep|lp|single|ost|soundtrack|remaster|remastered|deluxe|expanded|special",
        "|limited|anniversary|collectors|bonus|edition|version|reissue|retail|promo|proper|repack|explicit",
        "|clean|mono|stereo|web|webrip|digital|cd|cdda|cds|cdm|cdep|cdr|cdrip|disc|vinyl|vinylrip|dvd|dvda",
        "|sacd|bluray|boxset|digipak|digipack|shm|mfsl|mofi|dcc|hdcd|xrcd|eac|hdtracks|qobuz|deezer",
        "|flac|alac|wav|ape|wavpack|lossless|hires|hi|mp3|aac|m4a|ogg|opus|mqa|dsd|dsf|dff|vbr|cbr|v0|v2",
        "|kbps|khz|bit)[0-9]*|[0-9]+(?:st|nd|rd|th)|16|24|192|256|320) ",
    );
    // Only together: `Gold` and `Tour` can be the end of another album's name.
    let together = concat!(
        "(?:(?:platinum|gold|tour|target|walmart|best buy|legacy|fan|collector|exclusive|ultimate",
        "|definitive|american|european|(?-i:US)) edition |(?-i:US) retail |blu ray ",
        "|(?:gold|audio|super audio|mini|picture|(?-i:US)) (?:cd|lp|disc|vinyl) ",
        "|(?:(?:the|with|super|ps3|xx[vx]?|original(?: recording| motion picture)?) )+",
        "(?:[0-9]+(?:st|nd|rd|th) )?(?:remaster|remastered|deluxe|expanded|reissue|anniversary|bonus|edition",
        "|soundtrack|cd|lp|sacd|vinyl|mono|stereo) |original score |box set |half speed master(?:ed)? ",
        "|(?:44|48|88|96|176) [0-9]*khz )",
    );
    // Only when nothing else follows.
    let alone = concat!(
        "(?:japan|japanese|(?-i:UK|EU|INT)|import|advance|extended|complete|score|rip|log|cue|dirty",
        "|uncensored|audiophile|itunes|tidal) ",
    );
    Regex::new(&format!("(?i)^(?:{alone})*(?:$|{clear}|{together})")).unwrap_or_else(|e| panic!("{e}"))
});

/// Whether an album's name is over where `rest` follows it. A name that goes on with other words
/// is that of another album: `Night Walk` is not `Night`.
fn is_over(rest: &str, scene: bool) -> bool {
    let (between, next) = rest.split_at(rest.find(in_word).unwrap_or(rest.len()));
    // Scene names write the spaces of a name as `_` and put `-` between its parts.
    let dash = if scene { "-" } else { " - " };
    // A name that has a part in brackets, as `Red (Taylor's Version)` has, ends with them.
    if between.contains(['(', '[', '{', ')', ']', '}']) || (scene && between.contains(dash)) {
        return true;
    }
    let part = next.split(['(', '[', '{']).next().and_then(|part| part.split(dash).next());
    let about: String = words(part.unwrap_or(next))
        .into_iter()
        .take_while(|word| year(word).is_none())
        .map(|word| word.replace(['\'', '\u{2019}'], "") + " ")
        .collect();
    ABOUT_THE_RELEASE.is_match(&about)
}

/// The artist and album a release's name holds: `is_artist` says whether a text is a name of
/// the artist searched for, and `albums` are the names of all the artist's albums. Of several
/// that fit, the one that stands first is meant, and of those that start there the longest, so
/// that a later album is not taken for the one its name starts with.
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
            let wanted: Vec<String> = compared_words(album).collect();
            let start = *starts.iter().find(|s| {
                !wanted.is_empty()
                    && rest[**s..].starts_with(&wanted)
                    && !rest.get(**s + wanted.len()).is_some_and(|word| another_volume(word))
                    && is_over(after[**s + wanted.len() - 1], scene)
            })?;
            Some((*album, start, wanted.len()))
        })
        .max_by_key(|(album, start, length)| (Reverse(*start), *length, album.len()))?;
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

/// Those of the albums whose name is this one with more after it, as `Lover (Live From Paris)` is
/// `Lover`.
pub(crate) fn that_go_on<'a>(albums: &[&'a str], name: &str) -> Vec<&'a str> {
    let short: Vec<String> = compared_words(name).collect();
    let goes_on = |album: &str| {
        let mut words = compared_words(album);
        !short.is_empty()
            && short.iter().all(|word| words.next().as_ref() == Some(word))
            && words.next().is_some()
    };
    albums.iter().copied().filter(|album| goes_on(album)).collect()
}
