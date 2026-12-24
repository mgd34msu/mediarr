//! Text that is stored: what is accepted, and the forms it is compared in.
//!
//! Every piece of text a request can put into the database passes one of the checks here
//! before it is stored. The two database engines do not agree on what they take (PostgreSQL
//! refuses a NUL character and anything longer than its column; SQLite stores both), so the
//! decision is made here, once, and is the same on both: too long or holding a control
//! character is refused as invalid, never stored on one engine and an internal error on the
//! other.
//!
//! Text is also compared here, not by the database. The engines order and match text by
//! their own rules (PostgreSQL by the collation of the database, SQLite by bytes, each with
//! its own idea of upper and lower case), so what is searched and sorted is a key computed
//! here and compared byte by byte: [`search_key`], [`sort_name`] and [`sort_key`].

use unicode_normalization::UnicodeNormalization;

use crate::error::{Error, Result};

/// The most characters a block of free text (an overview, a note) can have.
pub const BLOCK_MAX: usize = 20_000;

fn too_long(what: &str, max: usize) -> Error {
    Error::invalid(format!("{what} can be at most {max} characters"))
}

/// One line of text as it is stored: without surrounding white space, in the composed
/// Unicode form (so the two ways of writing `é` are the same text), at most `max` characters,
/// and without control characters. `what` names the value in the refusal, for example
/// `the name of a title`.
pub fn line(what: &str, value: &str, max: usize) -> Result<String> {
    let text: String = value.trim().nfc().collect();
    if let Some(found) = text.chars().find(|c| c.is_control()) {
        return Err(Error::invalid(format!(
            "{what} must not contain control characters (found U+{:04X})",
            found as u32
        )));
    }
    if text.chars().count() > max {
        return Err(too_long(what, max));
    }
    Ok(text)
}

/// As [`line`], and there must be something left after trimming.
pub fn required(what: &str, value: &str, max: usize) -> Result<String> {
    let text = line(what, value, max)?;
    if text.is_empty() {
        return Err(Error::invalid(format!("{what} is required")));
    }
    Ok(text)
}

/// As [`line`] for a value that may be left out; one that is empty counts as left out.
pub fn optional(what: &str, value: Option<&str>, max: usize) -> Result<Option<String>> {
    match value {
        None => Ok(None),
        Some(value) => Ok(Some(line(what, value, max)?).filter(|text| !text.is_empty())),
    }
}

/// Free text of several lines: line breaks and tabs are allowed, other control characters
/// are not, and it can be at most [`BLOCK_MAX`] characters. Empty counts as left out.
pub fn block(what: &str, value: Option<&str>) -> Result<Option<String>> {
    let Some(value) = value else { return Ok(None) };
    let text: String = value.trim().nfc().collect();
    if let Some(found) = text.chars().find(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err(Error::invalid(format!(
            "{what} must not contain control characters (found U+{:04X})",
            found as u32
        )));
    }
    if text.chars().count() > BLOCK_MAX {
        return Err(too_long(what, BLOCK_MAX));
    }
    Ok(Some(text).filter(|text| !text.is_empty()))
}

/// A JSON document as it is stored: PostgreSQL cannot hold a NUL character inside JSON text,
/// so none may occur in any string or property name, however deep.
pub fn json(what: &str, value: &serde_json::Value) -> Result<()> {
    fn clean(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::String(text) => !text.contains('\0'),
            serde_json::Value::Array(items) => items.iter().all(clean),
            serde_json::Value::Object(fields) => {
                fields.iter().all(|(name, value)| !name.contains('\0') && clean(value))
            }
            _ => true,
        }
    }
    if clean(value) {
        Ok(())
    } else {
        Err(Error::invalid(format!("{what} must not contain the NUL character")))
    }
}

/// Letters that Unicode does not take apart into a plain letter and a mark, with what they
/// are typed as without their stroke or ligature.
fn plain(c: char, out: &mut String) {
    match c {
        'ß' => out.push_str("ss"),
        'æ' => out.push_str("ae"),
        'œ' => out.push_str("oe"),
        'ø' => out.push('o'),
        'đ' | 'ð' => out.push('d'),
        'ł' => out.push('l'),
        'ı' => out.push('i'),
        'þ' => out.push_str("th"),
        // The form a sigma takes at the end of a word, which is also what lower case makes of a
        // capital one there.
        'ς' => out.push('σ'),
        c => out.push(c),
    }
}

/// Lower case without accents: what two spellings of a name share when they differ only in
/// case, in accents or in the Unicode form they were typed in.
///
/// This is upstream's `ToLowerInvariant().RemoveAccent()`
/// (`reference/sonarr/src/NzbDrone.Common/Extensions/StringExtensions.cs`, `RemoveAccent`:
/// decompose, drop the marks, compose again), and beyond it the handful of letters in
/// [`plain`], of which upstream knows only `ß` (`ReplaceGermanUmlauts` in
/// `reference/radarr/src/NzbDrone.Core/Parser/Parser.cs`). The Turkish capital `İ` becomes
/// `i` like `I` does: its lower case is `i` with a mark, and the mark is dropped.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.to_lowercase().nfd().filter(|c| !is_combining_mark(*c)) {
        plain(c, &mut out);
    }
    out.nfc().collect()
}

/// What a name is searched by: [`fold`]ed, and only its letters and digits.
///
/// Upstream's clean title (`CleanSeriesTitle` in
/// `reference/sonarr/src/NzbDrone.Core/Parser/Parser.cs`, `CleanMovieTitle` in
/// `reference/radarr/src/NzbDrone.Core/Parser/Parser.cs`, `CleanArtistName` in
/// `reference/lidarr/src/NzbDrone.Core/Parser/Parser.cs`) does the same: `%` becomes
/// `percent`, everything that is not a letter or a digit goes, the rest is lower case without
/// accents. Upstream also drops the words a, an, the, and, or, of inside a title, because it
/// compares whole titles for equality; here the key is searched for a piece of text typed by
/// a person, and a piece such as "of the" must still be found, so the words stay.
pub fn search_key(name: &str) -> String {
    fold(&name.replace('%', "percent")).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The name a title is sorted by when none is given: without punctuation, without a leading
/// article, in lower case.
///
/// This is upstream's `NormalizeTitle` (`reference/sonarr/src/NzbDrone.Core/Parser/Parser.cs`
/// and the same function in Radarr's): `PunctuationRegex` (`[^\w\s]`) removes what is neither
/// a word character nor white space, `ArticleWordRegex` (`^(a|an|the)\s`) removes one leading
/// article, runs of white space become one space, and the result is trimmed and lower-cased.
/// A name of which nothing would be left keeps what it has.
pub fn sort_name(name: &str) -> String {
    let words: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || is_combining_mark(*c) || c.is_whitespace())
        .collect();
    let mut rest = words.as_str();
    for article in ["the", "an", "a"] {
        let Some(head) = rest.get(..article.len()) else { continue };
        if head.eq_ignore_ascii_case(article) && rest[article.len()..].starts_with(char::is_whitespace) {
            rest = &rest[article.len()..];
            break;
        }
    }
    let sorted = rest.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if !sorted.is_empty() {
        return sorted;
    }
    // Only an article, or only punctuation: sorted as written.
    let whole = words.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if whole.is_empty() { name.trim().to_lowercase() } else { whole }
}

/// What a sort name is ordered by: its [`fold`]ed form as bytes. Stored as bytes and compared
/// byte by byte, which both database engines do the same way; text they would each order by
/// rules of their own.
pub fn sort_key(sort_name: &str) -> Vec<u8> {
    fold(sort_name).split_whitespace().collect::<Vec<_>>().join(" ").into_bytes()
}

/// An id as it is compared: lower case, in one Unicode form. Two ids that differ only in
/// case (`tmdb:1` and `TMDB:1`) name the same thing.
pub fn id_key(id: &str) -> String {
    id.trim().nfc().collect::<String>().to_lowercase().nfc().collect()
}

/// The text in Unicode's composed form (NFC), in which a letter and its accent typed as two
/// characters become the one character most keyboards produce.
pub fn composed(text: &str) -> String {
    text.nfc().collect()
}

/// The key short lists (tags, root folders, tasks) are sorted by: the text composed and in lower case. Sorting on it in the
/// application, by code point, gives the same order on every database engine; the engines'
/// own orders differ with their collations.
pub fn order_key(text: &str) -> String {
    composed(&composed(text).to_lowercase())
}

/// Whether the character is a mark that combines with the letter before it.
pub fn is_combining_mark(c: char) -> bool {
    unicode_normalization::char::is_combining_mark(c)
}

/// Refuses text that is longer than `max_chars` characters or holds a control character.
/// `what` names the text in the message, for example `a root folder name`.
pub fn check(what: &str, text: &str, max_chars: usize) -> Result<()> {
    if text.chars().any(char::is_control) {
        return Err(Error::invalid(format!("{what} cannot contain control characters")));
    }
    if text.chars().count() > max_chars {
        return Err(Error::invalid(format!("{what} can be at most {max_chars} characters")));
    }
    Ok(())
}

/// Refuses a JSON document with a NUL character in any of its strings or keys: such a
/// document cannot be stored. `what` names the document in the message.
pub fn check_json(what: &str, value: &serde_json::Value) -> Result<()> {
    fn has_nul(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::String(text) => text.contains('\0'),
            serde_json::Value::Array(items) => items.iter().any(has_nul),
            serde_json::Value::Object(fields) => {
                fields.iter().any(|(key, v)| key.contains('\0') || has_nul(v))
            }
            _ => false,
        }
    }
    if has_nul(value) {
        return Err(Error::invalid(format!("{what} cannot contain the NUL character")));
    }
    Ok(())
}

/// Refuses a value to look something up by that holds the NUL character. PostgreSQL cannot be
/// asked about one, so the same question would be answered on one database and fail on the
/// other.
pub fn without_nul(what: &str, value: &str) -> Result<()> {
    if value.contains('\0') {
        return Err(Error::invalid(format!("{what} cannot contain the NUL character")));
    }
    Ok(())
}

/// Text from inside the application, made fit to store: NUL characters are replaced and
/// anything beyond `max_chars` characters is cut off.
pub fn fitted(text: &str, max_chars: usize) -> String {
    let mut out: String =
        text.chars().take(max_chars).map(|c| if c == '\0' { '\u{fffd}' } else { c }).collect();
    if max_chars > 0 && text.chars().nth(max_chars).is_some() {
        out.pop();
        out.push('\u{2026}');
    }
    out
}
