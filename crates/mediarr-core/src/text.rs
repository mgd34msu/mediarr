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

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(result: Result<impl std::fmt::Debug>) -> String {
        match result {
            Err(Error::Invalid(message)) => message,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_line_is_trimmed_composed_and_bounded() {
        assert_eq!(line("a name", "  Amélie \t", 10).unwrap(), "Amélie");
        // The decomposed form is stored as the composed one, and counted as such.
        assert_eq!(line("a name", "Ame\u{301}lie", 6).unwrap(), "Amélie");
        assert_eq!(line("a name", &"x".repeat(500), 500).unwrap().len(), 500);
        assert_eq!(refusal(line("a name", &"x".repeat(501), 500)), "a name can be at most 500 characters");
        // Characters, not bytes.
        assert_eq!(line("a name", &"é".repeat(500), 500).unwrap().chars().count(), 500);
        assert_eq!(line("a name", "", 5).unwrap(), "");
    }

    #[test]
    fn control_characters_are_refused_in_a_line() {
        for bad in ["nul\0name", "two\nlines", "tab\there", "bell\u{7}", "escape\u{1b}[0m", "c1\u{85}control"]
        {
            let message = refusal(line("a name", bad, 100));
            assert!(message.starts_with("a name must not contain control characters (found U+"), "{message}");
        }
        assert_eq!(
            refusal(line("a name", "a\0b", 100)),
            "a name must not contain control characters (found U+0000)"
        );
    }

    #[test]
    fn required_and_optional_text() {
        assert_eq!(refusal(required("a name", "  ", 10)), "a name is required");
        assert_eq!(required("a name", " x ", 10).unwrap(), "x");
        assert_eq!(optional("an id", None, 10).unwrap(), None);
        assert_eq!(optional("an id", Some("  "), 10).unwrap(), None);
        assert_eq!(optional("an id", Some(" a "), 10).unwrap(), Some("a".to_string()));
        refusal(optional("an id", Some("a\0"), 10));
        refusal(optional("an id", Some("abc"), 2));
    }

    #[test]
    fn a_block_may_have_lines_but_no_other_control_characters() {
        assert_eq!(block("an overview", Some(" one\n\ttwo\r\n ")).unwrap(), Some("one\n\ttwo".to_string()));
        assert_eq!(block("an overview", Some(" \n ")).unwrap(), None);
        assert_eq!(block("an overview", None).unwrap(), None);
        refusal(block("an overview", Some("a\0b")));
        refusal(block("an overview", Some("a\u{8}b")));
        assert_eq!(
            refusal(block("an overview", Some(&"x".repeat(BLOCK_MAX + 1)))),
            "an overview can be at most 20000 characters"
        );
        assert!(block("an overview", Some(&"x".repeat(BLOCK_MAX))).unwrap().is_some());
    }

    #[test]
    fn json_may_not_hold_a_nul_anywhere() {
        json("the data", &serde_json::json!({ "a": ["b", { "c": "d\n" }], "n": 1 })).unwrap();
        for bad in [
            serde_json::json!("a\0"),
            serde_json::json!({ "a": ["b", { "c": "d\0" }] }),
            serde_json::json!({ "a\0": 1 }),
            serde_json::json!([[["\0"]]]),
        ] {
            assert_eq!(refusal(json("the data", &bad)), "the data must not contain the NUL character");
        }
    }

    #[test]
    fn folding_ignores_case_accents_and_unicode_form() {
        assert_eq!(fold("Amélie"), "amelie");
        assert_eq!(fold("Ame\u{301}lie"), "amelie");
        assert_eq!(fold("ÉLITE"), "elite");
        assert_eq!(fold("Über"), "uber");
        assert_eq!(fold("Ça"), "ca");
        // Both Turkish letters end as the plain one.
        assert_eq!(fold("İstanbul"), "istanbul");
        assert_eq!(fold("ISTANBUL"), "istanbul");
        assert_eq!(fold("Kırmızı"), "kirmizi");
        assert_eq!(fold("Straße Æon Œuvre Søren Łódź Đorđe"), "strasse aeon oeuvre soren lodz dorde");
        // Other alphabets keep their letters, in lower case.
        assert_eq!(fold("Москва"), "москва");
        assert_eq!(fold("東京 Story"), "東京 story");
    }

    #[test]
    fn search_keys_keep_only_letters_and_digits() {
        assert_eq!(search_key("The Élite Squad"), "theelitesquad");
        assert_eq!(search_key("WALL·E 2"), "walle2");
        assert_eq!(search_key("Wall-E"), "walle");
        assert_eq!(search_key("3%"), "3percent");
        assert_eq!(search_key("E.T."), "et");
        assert_eq!(search_key("1917"), "1917");
        assert_eq!(search_key("The Lord of the Rings"), "thelordoftherings");
        assert_eq!(search_key("!!!"), "");
    }

    #[test]
    fn sort_names_drop_punctuation_and_one_leading_article() {
        assert_eq!(sort_name("The Matrix"), "matrix");
        assert_eq!(sort_name("A Quiet Place"), "quiet place");
        assert_eq!(sort_name("An Education"), "education");
        assert_eq!(sort_name("the  THE  Band"), "the band");
        assert_eq!(sort_name("Them!"), "them");
        assert_eq!(sort_name("Mission: Impossible"), "mission impossible");
        assert_eq!(sort_name("E.T. the Extra-Terrestrial"), "et the extraterrestrial");
        assert_eq!(sort_name("  Andor "), "andor");
        assert_eq!(sort_name("Under_score"), "under_score");
        // Accents stay in the name; the key folds them.
        assert_eq!(sort_name("The Élite Squad"), "élite squad");
        // Nothing would be left: sorted as written.
        assert_eq!(sort_name("The "), "the");
        assert_eq!(sort_name("A"), "a");
        assert_eq!(sort_name("!!!"), "!!!");
        // An article is a word of its own.
        assert_eq!(sort_name("Another Day"), "another day");
        assert_eq!(sort_name("Theatre"), "theatre");
    }

    #[test]
    fn sort_keys_order_as_a_reader_would() {
        let mut names = vec![
            "Zodiac",
            "Élite",
            "eagle",
            "Amélie",
            "The Élite Squad",
            "Über",
            "alien",
            "E.T.",
            "Wall-E",
            "WALL·E 2",
            "Ça",
            "İstanbul",
            "ıslak",
            "Istanbul 2",
        ];
        names.sort_by_key(|name| sort_key(&sort_name(name)));
        assert_eq!(
            names,
            [
                "alien",
                "Amélie",
                "Ça",
                "eagle",
                "Élite",
                "The Élite Squad",
                "E.T.",
                "ıslak",
                "İstanbul",
                "Istanbul 2",
                "Über",
                "Wall-E",
                "WALL·E 2",
                "Zodiac"
            ]
        );
        assert_eq!(sort_key("  élite   squad "), b"elite squad");
    }

    #[test]
    fn id_keys_ignore_case_and_unicode_form() {
        assert_eq!(id_key(" TMDB:603 "), "tmdb:603");
        assert_eq!(id_key("Caf\u{c9}"), id_key("cafE\u{301}"));
        assert_ne!(id_key("tmdb:1"), id_key("tmdb:10"));
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_is_refused_for_control_characters_and_for_length_counted_in_characters() {
        assert!(check("a name", "Füme 4K", 7).is_ok());
        assert!(check("a name", "", 0).is_ok());
        for bad in ["a\0b", "a\nb", "a\tb", "a\u{7f}b", "a\u{85}b"] {
            let refused = check("a name", bad, 100).unwrap_err().to_string();
            assert_eq!(refused, "a name cannot contain control characters", "{bad:?}");
        }
        // Counted in characters, as PostgreSQL counts a column's length, not in bytes.
        assert!(check("a name", &"ü".repeat(190), 190).is_ok());
        let refused = check("a name", &"ü".repeat(191), 190).unwrap_err().to_string();
        assert_eq!(refused, "a name can be at most 190 characters");
    }

    #[test]
    fn a_nul_character_anywhere_in_a_document_is_found() {
        for fine in [json!(null), json!({"a": [1, "b", {"c": "d\n"}]}), json!("\u{1}")] {
            assert!(check_json("a body", &fine).is_ok(), "{fine}");
        }
        for bad in [json!("a\0"), json!(["x", ["\0"]]), json!({"a": {"b": "\0"}}), json!({"k\0": 1})] {
            let refused = check_json("a body", &bad).unwrap_err().to_string();
            assert_eq!(refused, "a body cannot contain the NUL character", "{bad}");
        }
    }

    #[test]
    fn composing_joins_a_letter_and_its_mark_and_leaves_composed_text_alone() {
        assert_eq!(composed("cafe\u{301}"), "caf\u{e9}");
        assert_eq!(composed("caf\u{e9}"), "caf\u{e9}");
        assert_eq!(composed("\u{1112}\u{1161}\u{11ab}"), "\u{d55c}");
        assert!(is_combining_mark('\u{301}') && !is_combining_mark('e'));
    }

    #[test]
    fn the_sort_key_is_the_same_for_every_spelling_of_a_text() {
        assert_eq!(order_key("CAFE\u{301}"), "caf\u{e9}");
        assert_eq!(order_key("Caf\u{c9}"), order_key("cafe\u{301}"));
        // Lower-casing can take a composed letter apart; the key is composed again after it.
        assert_eq!(order_key("\u{130}"), composed("i\u{307}"));
        let mut labels = vec!["ab", "a-c", "b", "10", "9", "a-b-c", "abc", "B2", "\u{e9}t\u{e9}", "zz"];
        labels.sort_by_key(|label| order_key(label));
        assert_eq!(labels, ["10", "9", "a-b-c", "a-c", "ab", "abc", "b", "B2", "zz", "\u{e9}t\u{e9}"]);
    }

    #[test]
    fn text_from_inside_is_cut_to_length_and_freed_of_nul() {
        assert_eq!(fitted("done", 10), "done");
        assert_eq!(fitted("a\0b", 10), "a\u{fffd}b");
        assert_eq!(fitted("abcdef", 4), "abc\u{2026}");
        assert_eq!(fitted("abcd", 4), "abcd");
        assert_eq!(fitted("", 0), "");
    }
}
