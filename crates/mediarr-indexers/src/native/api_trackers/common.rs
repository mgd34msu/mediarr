//! Pieces the API trackers share: query strings as Prowlarr builds them, lenient JSON reading,
//! dates, the description of an indexer, and the check a downloaded torrent file passes.

use std::fmt;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

use crate::cardigann::template::url_encode;
use crate::categories::{self, Category, CategoryMap};
use crate::http::HttpResponse;
use crate::indexer::{IndexerError, IndexerInfo};
use crate::model::{Capabilities, Privacy, Protocol, SearchParam};
use crate::search::SearchQuery;
use crate::service::{FieldOption, SchemaField};

pub(super) const ACCEPT_JSON: &str = "application/json";

/// Query parameters in the order they were set, as a `NameValueCollection`: `set` replaces a
/// value, `add` appends one to it with a comma.
#[derive(Debug, Clone, Default)]
pub(super) struct Params(Vec<(String, String)>);

impl Params {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => self.0.push((key.to_string(), value)),
        }
    }

    pub(super) fn add(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => {
                v.push(',');
                v.push_str(&value);
            }
            None => self.0.push((key.to_string(), value)),
        }
    }

    pub(super) fn has(&self, key: &str) -> bool {
        self.0.iter().any(|(k, _)| k == key)
    }

    /// `key=value&...`, the values URL-encoded and the keys as they are.
    pub(super) fn query(&self) -> String {
        self.0.iter().map(|(k, v)| format!("{k}={}", url_encode(v))).collect::<Vec<_>>().join("&")
    }
}

/// A standard category by id.
pub(super) fn cat(id: u32) -> Category {
    categories::standard(id).unwrap_or_else(|| Category::new(id, ""))
}

/// A category map from `(tracker id, standard id, description)` entries.
pub(super) fn category_map(entries: &[(&str, u32, Option<&str>)]) -> CategoryMap {
    let mut map = CategoryMap::new();
    for (tracker, id, desc) in entries {
        map.add(tracker, cat(*id), *desc);
    }
    map
}

/// The search parameters of each kind of search.
#[derive(Debug, Default)]
pub(super) struct Modes<'a> {
    pub(super) tv: &'a [SearchParam],
    pub(super) movie: &'a [SearchParam],
    pub(super) music: &'a [SearchParam],
    pub(super) book: &'a [SearchParam],
}

/// The description of a torrent indexer, with Prowlarr's defaults: RSS and search, no paging
/// and no redirects, 100 results per page.
pub(super) fn torrent_info(
    name: &str,
    description: &str,
    privacy: Privacy,
    links: &[&str],
    legacy_links: &[&str],
    modes: Modes<'_>,
    categories: CategoryMap,
) -> IndexerInfo {
    let capabilities = Capabilities {
        limits_max: Some(100),
        limits_default: Some(100),
        search: vec![SearchParam::Q],
        tv_search: modes.tv.to_vec(),
        movie_search: modes.movie.to_vec(),
        music_search: modes.music.to_vec(),
        book_search: modes.book.to_vec(),
        supports_raw_search: false,
        categories: categories.tree(false),
    };
    IndexerInfo {
        name: name.to_string(),
        description: description.to_string(),
        language: "en-US".to_string(),
        protocol: Protocol::Torrent,
        privacy,
        links: links.iter().map(|l| (*l).to_string()).collect(),
        legacy_links: legacy_links.iter().map(|l| (*l).to_string()).collect(),
        capabilities,
        categories,
        supports_rss: true,
        supports_search: true,
        supports_pagination: false,
        supports_redirect: false,
    }
}

fn with_help(field: SchemaField, help: &str) -> SchemaField {
    if help.is_empty() { field } else { field.help(help) }
}

pub(super) fn textbox(name: &str, label: &str, help: &str) -> SchemaField {
    with_help(SchemaField::new(name, label, "textbox", Value::String(String::new())), help)
}

/// A credential typed into a plain text box but kept secret, as Prowlarr's API keys.
pub(super) fn secret_textbox(name: &str, label: &str, help: &str) -> SchemaField {
    textbox(name, label, help).secret()
}

pub(super) fn password(name: &str, label: &str, help: &str) -> SchemaField {
    with_help(SchemaField::new(name, label, "password", Value::String(String::new())), help).secret()
}

pub(super) fn checkbox(name: &str, label: &str, value: bool, help: &str) -> SchemaField {
    with_help(SchemaField::new(name, label, "checkbox", Value::Bool(value)), help)
}

pub(super) fn options(list: &[(i64, &str)]) -> Vec<FieldOption> {
    list.iter().map(|(v, n)| FieldOption { value: v.to_string(), name: (*n).to_string() }).collect()
}

/// The numbers chosen in a `multiselect` setting.
pub(super) fn int_list(values: &[String]) -> Vec<i64> {
    values.iter().filter_map(|v| v.trim().parse().ok()).collect()
}

/// The search term and the episode, as Prowlarr's `SanitizedTvSearchString`.
pub(super) fn tv_search_string(query: &SearchQuery) -> String {
    format!("{} {}", query.sanitized_term(), query.episode_search_string()).trim().to_string()
}

fn present(s: Option<&str>) -> bool {
    s.is_some_and(|s| !s.trim().is_empty())
}

/// Whether the search has an IMDb id.
pub(super) fn has_imdb(query: &SearchQuery) -> bool {
    present(query.imdb_id.as_deref())
}

/// Whether the search has words to look for.
pub(super) fn has_term(query: &SearchQuery) -> bool {
    present(query.term.as_deref())
}

/// The air date of a daily show's episode: season `yyyy` with episode `MM/dd`.
pub(super) fn daily_episode(query: &SearchQuery) -> Option<NaiveDate> {
    let season = query.season?;
    let episode = query.episode.as_deref()?;
    if !(1000..=9999).contains(&season) {
        return None;
    }
    let (month, day) = episode.split_once('/')?;
    if month.len() != 2 || day.len() != 2 || !month.chars().chain(day.chars()).all(|c| c.is_ascii_digit()) {
        return None;
    }
    NaiveDate::from_ymd_opt(season, month.parse().ok()?, day.parse().ok()?)
}

/// Fails unless the answer has status 200.
pub(super) fn expect_ok(response: &HttpResponse) -> Result<(), IndexerError> {
    if response.status == 200 {
        return Ok(());
    }
    Err(IndexerError::Status {
        status: response.status,
        message: format!("Unexpected response status {} code from indexer request", response.status),
    })
}

/// Fails unless the answer says it is JSON.
pub(super) fn expect_json(response: &HttpResponse) -> Result<(), IndexerError> {
    let content_type = response.content_type().unwrap_or("");
    if content_type.contains(ACCEPT_JSON) {
        return Ok(());
    }
    Err(IndexerError::Parse(format!(
        "Unexpected response header {content_type} from indexer request, expected {ACCEPT_JSON}"
    )))
}

/// The body as JSON.
pub(super) fn json_body(response: &HttpResponse) -> Result<Value, IndexerError> {
    serde_json::from_slice(&response.body)
        .map_err(|e| IndexerError::Parse(format!("the answer is not JSON: {e}")))
}

/// A member of a JSON object by name, case ignored as Json.NET reads them.
pub(super) fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    let object = value.as_object()?;
    object
        .get(name)
        .or_else(|| object.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v))
        .filter(|v| !v.is_null())
}

/// A member as text; numbers and booleans are written out.
pub(super) fn text(value: &Value, name: &str) -> Option<String> {
    match field(value, name)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A member as a whole number, written as a number or as text.
pub(super) fn int(value: &Value, name: &str) -> Option<i64> {
    match field(value, name)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => {
            let s = s.trim();
            s.parse::<i64>().ok().or_else(|| s.parse::<f64>().ok().map(|f| f as i64))
        }
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

/// A member as a number, written as a number or as text.
pub(super) fn float(value: &Value, name: &str) -> Option<f64> {
    match field(value, name)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A member as a flag: `true`, a non-zero number, or `"1"`/`"true"`.
pub(super) fn flag(value: &Value, name: &str) -> bool {
    match field(value, name) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => {
            s.eq_ignore_ascii_case("true") || s.trim().parse::<f64>().is_ok_and(|f| f != 0.0)
        }
        _ => false,
    }
}

pub(super) fn int32(value: &Value, name: &str) -> Option<i32> {
    int(value, name).and_then(|n| i32::try_from(n).ok())
}

/// A JSON object read with its members in the order they were written; an array counts as an
/// object keyed by position, and `null` as an empty one.
#[derive(Debug, Clone, Default)]
pub(super) struct OrderedMap(pub(super) Vec<(String, Value)>);

impl<'de> Deserialize<'de> for OrderedMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OrderedVisitor;

        impl<'de> Visitor<'de> for OrderedVisitor {
            type Value = OrderedMap;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object or array")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<OrderedMap, A::Error> {
                let mut out = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, Value>()? {
                    out.push((k, v));
                }
                Ok(OrderedMap(out))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<OrderedMap, A::Error> {
                let mut out = Vec::new();
                while let Some(v) = seq.next_element::<Value>()? {
                    out.push((out.len().to_string(), v));
                }
                Ok(OrderedMap(out))
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<OrderedMap, E> {
                Ok(OrderedMap::default())
            }

            fn visit_none<E: serde::de::Error>(self) -> Result<OrderedMap, E> {
                Ok(OrderedMap::default())
            }
        }

        deserializer.deserialize_any(OrderedVisitor)
    }
}

/// A date and time written `yyyy-MM-dd HH:mm:ss`, taken as UTC.
pub(super) fn utc_datetime(text: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M:%S").ok().map(|d| d.and_utc())
}

/// A date as Json.NET reads one: ISO 8601 with or without an offset, or a common variant of it.
pub(super) fn json_datetime(text: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let text = text.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(text) {
        return Some(d.with_timezone(&Utc));
    }
    for format in
        ["%Y-%m-%dT%H:%M:%S%z", "%Y-%m-%dT%H:%M:%S%.f%z", "%Y-%m-%d %H:%M:%S %z", "%Y-%m-%d %H:%M:%S%z"]
    {
        if let Ok(d) = DateTime::parse_from_str(text, format) {
            return Some(d.with_timezone(&Utc));
        }
    }
    for format in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M:%S%.f"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(text, format) {
            return Some(d.and_utc());
        }
    }
    crate::dates::from_unknown(text, now).ok()
}

/// Checks that a downloaded file is a torrent: a bencoded dictionary with an `info` dictionary.
pub(super) fn validate_torrent(data: &[u8]) -> Result<(), IndexerError> {
    let invalid = |why: &str| IndexerError::Download(format!("Invalid torrent file contents. Reason: {why}"));
    if data.first() != Some(&b'd') {
        return Err(invalid("the file is not a bencoded dictionary"));
    }
    let mut pos = 1usize;
    let mut has_info = false;
    loop {
        match data.get(pos) {
            Some(b'e') => break,
            Some(_) => {
                let key = bencode_string(data, &mut pos)
                    .ok_or_else(|| invalid("a key of the dictionary is not a string"))?;
                let is_info = key == b"info";
                let starts_dict = data.get(pos) == Some(&b'd');
                bencode_skip(data, &mut pos, 0)
                    .ok_or_else(|| invalid("the file is cut short or malformed"))?;
                if is_info && starts_dict {
                    has_info = true;
                }
            }
            None => return Err(invalid("the file is cut short")),
        }
    }
    if !has_info {
        return Err(invalid("the torrent has no info dictionary"));
    }
    Ok(())
}

fn bencode_string<'a>(data: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let colon = data.get(*pos..)?.iter().position(|b| *b == b':')? + *pos;
    let digits = std::str::from_utf8(data.get(*pos..colon)?).ok()?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let len: usize = digits.parse().ok()?;
    let start = colon + 1;
    let end = start.checked_add(len)?;
    let out = data.get(start..end)?;
    *pos = end;
    Some(out)
}

fn bencode_skip(data: &[u8], pos: &mut usize, depth: usize) -> Option<()> {
    if depth > 64 {
        return None;
    }
    match *data.get(*pos)? {
        b'i' => {
            let end = data.get(*pos..)?.iter().position(|b| *b == b'e')? + *pos;
            let number = std::str::from_utf8(data.get(*pos + 1..end)?).ok()?;
            number.parse::<i128>().ok()?;
            *pos = end + 1;
        }
        b'l' => {
            *pos += 1;
            while *data.get(*pos)? != b'e' {
                bencode_skip(data, pos, depth + 1)?;
            }
            *pos += 1;
        }
        b'd' => {
            *pos += 1;
            while *data.get(*pos)? != b'e' {
                bencode_string(data, pos)?;
                bencode_skip(data, pos, depth + 1)?;
            }
            *pos += 1;
        }
        b'0'..=b'9' => {
            bencode_string(data, pos)?;
        }
        _ => return None,
    }
    Some(())
}
