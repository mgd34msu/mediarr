//! Checks on text before it is stored.
//!
//! The two database engines disagree about what they take: PostgreSQL refuses a NUL character
//! in any text and in any JSON string, and holds a column to its length; SQLite stores
//! whatever it is given. Text is therefore checked here, before it reaches either, so that the
//! same request gets the same answer on both.

use unicode_normalization::UnicodeNormalization;

use crate::error::{Error, Result};

/// The text in Unicode's composed form (NFC), in which a letter and its accent typed as two
/// characters become the one character most keyboards produce.
pub fn composed(text: &str) -> String {
    text.nfc().collect()
}

/// The key lists are sorted by: the text composed and in lower case. Sorting on it in the
/// application, by code point, gives the same order on every database engine; the engines'
/// own orders differ with their collations.
pub fn sort_key(text: &str) -> String {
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
        assert_eq!(sort_key("CAFE\u{301}"), "caf\u{e9}");
        assert_eq!(sort_key("Caf\u{c9}"), sort_key("cafe\u{301}"));
        // Lower-casing can take a composed letter apart; the key is composed again after it.
        assert_eq!(sort_key("\u{130}"), composed("i\u{307}"));
        let mut labels = vec!["ab", "a-c", "b", "10", "9", "a-b-c", "abc", "B2", "\u{e9}t\u{e9}", "zz"];
        labels.sort_by_key(|label| sort_key(label));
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
