//! The providers that ship with the application, and what they share for reading JSON.

use std::sync::Arc;

use chrono::NaiveDate;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::provider::Provider;

pub mod animelists;
pub mod coverart;
pub mod fanart;
pub mod musicbrainz;
pub mod thexem;
pub mod tmdb;
pub mod tvdb;
pub mod tvmaze;

/// Every provider that ships, in no particular order: the order they are asked in is a
/// setting of each media type.
pub fn all() -> Vec<Arc<dyn Provider>> {
    vec![
        Arc::new(tmdb::Tmdb),
        Arc::new(tvdb::Tvdb::default()),
        Arc::new(tvmaze::Tvmaze),
        Arc::new(musicbrainz::MusicBrainz),
        Arc::new(coverart::CoverArtArchive),
        Arc::new(fanart::FanartTv),
        Arc::new(thexem::TheXem),
        Arc::new(animelists::AnimeLists::default()),
    ]
}

/// A text field that is present and not empty.
pub(crate) fn text(value: &Value, name: &str) -> Option<String> {
    value.get(name).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

/// A whole number, written as a number or as text.
pub(crate) fn int(value: &Value, name: &str) -> Option<i64> {
    match value.get(name)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub(crate) fn small(value: &Value, name: &str) -> Option<i32> {
    int(value, name).and_then(|n| i32::try_from(n).ok())
}

pub(crate) fn float(value: &Value, name: &str) -> Option<f64> {
    match value.get(name)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A calendar day written as `2008-04-28`, also at the start of a longer text.
pub(crate) fn day(value: &Value, name: &str) -> Option<NaiveDate> {
    let written = value.get(name)?.as_str()?;
    NaiveDate::parse_from_str(written.get(..10)?, "%Y-%m-%d").ok()
}

/// The year a date as far as it is known starts with.
pub(crate) fn year_of(written: Option<&str>) -> Option<i32> {
    written?.get(..4)?.parse().ok().filter(|year| (1000..=9999).contains(year))
}

/// The elements of an array field; nothing when the field is missing or something else.
pub(crate) fn each<'a>(value: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    value.get(name).and_then(Value::as_array).into_iter().flatten()
}

/// The names in an array of objects that each have a `name`.
pub(crate) fn names(value: &Value, name: &str) -> Vec<String> {
    each(value, name).filter_map(|entry| text(entry, "name")).collect()
}

/// An identifier that must be a whole number, as the provider `name` issues them.
pub(crate) fn number_id(name: &str, id: &str) -> Result<String> {
    let id = id.trim();
    if id.is_empty() || id.len() > 12 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::invalid(format!(
            "{id:?} is not an identifier of {name}: those are whole numbers"
        )));
    }
    Ok(id.to_string())
}

/// An IMDb identifier: `tt` and digits.
pub(crate) fn imdb_id(id: &str) -> Result<String> {
    let id = id.trim();
    let digits = id.strip_prefix("tt").unwrap_or_default();
    if digits.len() < 5 || digits.len() > 10 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::invalid(format!("{id:?} is not an IMDb identifier: those are `tt` and a number")));
    }
    Ok(id.to_string())
}

/// A MusicBrainz identifier: 32 hexadecimal digits in five groups.
pub(crate) fn mbid(id: &str) -> Result<String> {
    let id = id.trim().to_ascii_lowercase();
    let groups: Vec<&str> = id.split('-').collect();
    let shaped = groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12])
        && groups.iter().all(|g| g.bytes().all(|b| b.is_ascii_hexdigit()));
    if !shaped {
        return Err(Error::invalid(format!("{id:?} is not a MusicBrainz identifier")));
    }
    Ok(id)
}

/// Text with its HTML tags taken out and its few common entities written as characters.
pub(crate) fn without_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn fields_are_read_leniently_and_never_invented() {
        let value = json!({ "a": " text ", "empty": "  ", "n": 7, "s": "42", "f": 7.5, "d": "2008-04-28T10:00:00Z",
            "list": [{ "name": "One" }, { "name": "" }, { "other": 1 }, { "name": "Two" }] });
        assert_eq!(text(&value, "a").as_deref(), Some("text"));
        assert_eq!(text(&value, "empty"), None);
        assert_eq!(text(&value, "n"), None);
        assert_eq!((int(&value, "n"), int(&value, "s"), int(&value, "a")), (Some(7), Some(42), None));
        assert_eq!(float(&value, "f"), Some(7.5));
        assert_eq!(day(&value, "d"), NaiveDate::from_ymd_opt(2008, 4, 28));
        assert_eq!(day(&value, "a"), None);
        assert_eq!(names(&value, "list"), ["One", "Two"]);
        assert_eq!(each(&value, "missing").count(), 0);
        assert_eq!((year_of(Some("2008-04")), year_of(Some("08")), year_of(None)), (Some(2008), None, None));
    }

    #[test]
    fn identifiers_of_the_wrong_form_are_refused_before_anything_is_asked() {
        assert_eq!(number_id("TMDB", " 603 ").unwrap(), "603");
        for bad in ["", "6o3", "-1", "../603", "603/credits", "9999999999999"] {
            assert!(matches!(number_id("TMDB", bad), Err(Error::Invalid(_))), "{bad}");
        }
        assert_eq!(imdb_id("tt0133093").unwrap(), "tt0133093");
        for bad in ["0133093", "tt12", "tt01330x3", "nm0000206"] {
            assert!(imdb_id(bad).is_err(), "{bad}");
        }
        assert_eq!(
            mbid("8F6BD1E4-FBE1-4F50-AA9B-94C450EC0F11").unwrap(),
            "8f6bd1e4-fbe1-4f50-aa9b-94c450ec0f11"
        );
        for bad in ["8f6bd1e4", "8f6bd1e4-fbe1-4f50-aa9b-94c450ec0f1", "zf6bd1e4-fbe1-4f50-aa9b-94c450ec0f11"]
        {
            assert!(mbid(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn markup_is_taken_out_of_overviews() {
        assert_eq!(without_tags("<p>Kill &amp; <b>be</b> devoured!</p>"), "Kill & be devoured!");
        assert_eq!(without_tags("plain"), "plain");
    }
}
