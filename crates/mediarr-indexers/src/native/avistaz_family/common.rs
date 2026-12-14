//! Helpers the API trackers of this group share: JSON read the way Prowlarr's lenient
//! deserialisers read it, query strings, dates, and a bearer token kept between searches.

use std::sync::Mutex;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use serde_json::Value as Json;

use crate::categories::{self, Category};
use crate::http::HttpResponse;
use crate::indexer::IndexerError;
use crate::model::Capabilities;
use crate::search::{SearchQuery, SearchType};

/// A standard category by id.
pub(super) fn cat(id: u32) -> Category {
    categories::standard(id).unwrap_or_else(|| Category::new(id, ""))
}

/// Whether the indexer offers the kind of search asked for at all.
pub(super) fn kind_supported(caps: &Capabilities, kind: SearchType) -> bool {
    match kind {
        SearchType::Search => true,
        SearchType::Tv => caps.tv_search_available(),
        SearchType::Movie => caps.movie_search_available(),
        SearchType::Music => caps.music_search_available(),
        SearchType::Book => caps.book_search_available(),
    }
}

/// A member of a JSON object, its name matched without regard to case; `null` counts as absent.
pub(super) fn field<'a>(value: &'a Json, name: &str) -> Option<&'a Json> {
    let object = value.as_object()?;
    object
        .get(name)
        .or_else(|| object.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v))
        .filter(|v| !v.is_null())
}

/// A member as text; numbers and booleans are written out.
pub(super) fn text(value: &Json, name: &str) -> Option<String> {
    match field(value, name)? {
        Json::String(s) => Some(s.clone()),
        Json::Number(n) => Some(n.to_string()),
        Json::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A member as a whole number, written as a number or as text.
pub(super) fn int(value: &Json, name: &str) -> Option<i64> {
    match field(value, name)? {
        Json::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Json::String(s) => s.trim().parse().ok(),
        Json::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

/// A member as a 32-bit whole number.
pub(super) fn int32(value: &Json, name: &str) -> Option<i32> {
    int(value, name).and_then(|n| i32::try_from(n).ok())
}

/// A member as a number, written as a number or as text.
pub(super) fn float(value: &Json, name: &str) -> Option<f64> {
    match field(value, name)? {
        Json::Number(n) => n.as_f64(),
        Json::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A member as a flag: `true`, a non-zero number, or the text `true` or `1`.
pub(super) fn flag(value: &Json, name: &str) -> bool {
    match field(value, name) {
        Some(Json::Bool(b)) => *b,
        Some(Json::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Json::String(s)) => s.eq_ignore_ascii_case("true") || s.trim() == "1",
        _ => false,
    }
}

/// `key=value` pairs joined by `&`, the values URL-encoded as UTF-8 and the keys as they are.
pub(super) fn query_string(pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", crate::cardigann::encoding::url_encode(v, encoding_rs::UTF_8)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Appends a pair to a query.
pub(super) fn push(pairs: &mut Vec<(String, String)>, key: &str, value: impl Into<String>) {
    pairs.push((key.to_string(), value.into()));
}

/// The page a limit and offset point at, when both are given.
pub(super) fn page_of(query: &SearchQuery) -> Option<u32> {
    match (query.limit, query.offset) {
        (Some(limit), Some(offset)) if limit > 0 && offset > 0 => Some(offset / limit + 1),
        _ => None,
    }
}

/// Results asked for, at most the indexer's page size.
pub(super) fn limit_of(query: &SearchQuery, page_size: u32) -> u32 {
    page_size.min(query.limit.unwrap_or(page_size))
}

/// The error of an answer whose status is not 200.
pub(super) fn unexpected_status(response: &HttpResponse) -> IndexerError {
    IndexerError::Status {
        status: response.status,
        message: format!("Unexpected response status {} code from indexer request", response.status),
    }
}

/// Fails unless the answer says it is JSON.
pub(super) fn require_json(response: &HttpResponse) -> Result<(), IndexerError> {
    let content_type = response.content_type().unwrap_or("");
    if content_type.contains("application/json") {
        Ok(())
    } else {
        Err(IndexerError::Parse(format!(
            "Unexpected response header {content_type} from indexer request, expected application/json"
        )))
    }
}

/// The body read as JSON.
pub(super) fn json_body(response: &HttpResponse) -> Result<Json, IndexerError> {
    serde_json::from_slice(&response.body)
        .map_err(|e| IndexerError::Parse(format!("the answer is not valid JSON: {e}")))
}

/// A date as `DateTime.Parse` with the invariant culture reads the ones APIs write: ISO 8601
/// with or without a zone, or with a space for the `T`. Times without a zone are UTC.
pub(super) fn parse_date(text: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(text) {
        return Some(d.with_timezone(&Utc));
    }
    for format in ["%Y-%m-%d %H:%M:%S%.f%:z", "%Y-%m-%d %H:%M:%S%.f%z", "%Y-%m-%dT%H:%M:%S%.f%z"] {
        if let Ok(d) = DateTime::parse_from_str(text, format) {
            return Some(d.with_timezone(&Utc));
        }
    }
    for format in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(text, format) {
            return Some(d.and_utc());
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return d.and_hms_opt(0, 0, 0).map(|d| d.and_utc());
    }
    crate::dates::from_unknown(text, now).ok()
}

/// Sorts releases newest first, as the parsers that order by date do.
pub(super) fn newest_first(releases: &mut [crate::model::Release]) {
    releases.sort_by_key(|r| std::cmp::Reverse(r.publish_date));
}

/// A bearer token got by logging in, kept while the indexer is.
#[derive(Debug, Default)]
pub(super) struct Token(Mutex<Option<String>>);

impl Token {
    pub(super) fn get(&self) -> Option<String> {
        self.0.lock().ok().and_then(|t| t.clone())
    }

    pub(super) fn set(&self, token: Option<String>) {
        if let Ok(mut t) = self.0.lock() {
            *t = token;
        }
    }
}
