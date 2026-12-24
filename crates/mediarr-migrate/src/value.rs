//! Reading the records of a source whatever form they came in: an API resource (camelCase,
//! nested objects, `fields` as a list of `{ name, value }`) or a database row brought to the
//! same names (see [`crate::source::sqlite`]), where nested values were JSON text and some
//! references are bare ids.

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, SubsecRound, Utc};
use serde_json::{Map, Value};

/// The value under `key`, looked up without regard to the case of its first letter.
pub fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    let obj = v.as_object()?;
    if let Some(found) = obj.get(key) {
        return Some(found);
    }
    obj.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
}

/// The value at a path of keys.
pub fn at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut current = v;
    for key in path {
        current = get(current, key)?;
    }
    Some(current)
}

/// Text that is not empty.
pub fn s(v: &Value, key: &str) -> Option<String> {
    match get(v, key)? {
        Value::String(text) => Some(text.trim().to_string()).filter(|t| !t.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Text, empty when there is none.
pub fn text(v: &Value, key: &str) -> String {
    s(v, key).unwrap_or_default()
}

/// A whole number, also when written as text.
pub fn i(v: &Value, key: &str) -> Option<i64> {
    as_i64(get(v, key)?)
}

pub fn as_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(text) => text.trim().parse().ok(),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

pub fn i32_of(v: &Value, key: &str) -> Option<i32> {
    i(v, key).and_then(|n| i32::try_from(n).ok())
}

/// A number with a fraction.
pub fn f(v: &Value, key: &str) -> Option<f64> {
    match get(v, key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// Yes or no, also when written as 0 and 1 or as text.
pub fn b(v: &Value, key: &str) -> Option<bool> {
    match get(v, key)? {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_i64().map(|n| n != 0),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" | "" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

pub fn flag(v: &Value, key: &str) -> bool {
    b(v, key).unwrap_or(false)
}

/// A list; nothing when there is none.
pub fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    match get(v, key) {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

/// Ids, from a list of numbers or a list of objects with an `id`.
pub fn ids(v: &Value, key: &str) -> Vec<i64> {
    arr(v, key).iter().filter_map(|item| as_i64(item).or_else(|| i(item, "id"))).collect()
}

/// Text items of a list.
pub fn strings(v: &Value, key: &str) -> Vec<String> {
    match get(v, key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(s) => Some(s.trim().to_string()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(text)) => {
            text.split([',', '\n']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
        }
        _ => Vec::new(),
    }
}

/// A moment, from RFC 3339 text, a date and time without zone (taken as UTC) or a date.
pub fn date(v: &Value, key: &str) -> Option<DateTime<Utc>> {
    parse_date(&s(v, key)?)
}

pub fn parse_date(raw: &str) -> Option<DateTime<Utc>> {
    let raw = raw.trim();
    if let Ok(moment) = DateTime::parse_from_rfc3339(raw) {
        return Some(moment.with_timezone(&Utc));
    }
    for format in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(moment) = NaiveDateTime::parse_from_str(raw, format) {
            return Some(moment.and_utc());
        }
    }
    NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(|d| d.and_utc())
}

/// When a record was added at its source. Nothing when it does not say: some rows have the year
/// 1 for that, and a day still to come is no time something was added either.
pub fn added(v: &Value, key: &str) -> Option<DateTime<Utc>> {
    date(v, key)
        .map(|moment| moment.trunc_subsecs(0))
        .filter(|moment| moment.year() >= 1990 && *moment <= Utc::now())
}

/// A day, written `YYYY-MM-DD`.
pub fn day(v: &Value, key: &str) -> Option<String> {
    date(v, key).map(|d| d.format("%Y-%m-%d").to_string())
}

/// The settings of a provider (indexer, download client, notification, import list): the
/// `fields` list of an API resource, or the `settings` object of a database row.
pub fn settings_of(v: &Value) -> Map<String, Value> {
    if let Some(Value::Array(fields)) = get(v, "fields") {
        let mut out = Map::new();
        for field in fields {
            if let Some(name) = s(field, "name") {
                out.insert(name, get(field, "value").cloned().unwrap_or(Value::Null));
            }
        }
        return out;
    }
    match get(v, "settings") {
        Some(Value::Object(obj)) => obj.clone(),
        _ => Map::new(),
    }
}

/// What the Servarr APIs show in place of a secret.
pub const MASK: &str = "********";

/// Whether a value is the mask an API shows in place of a secret.
pub fn is_masked(v: &Value) -> bool {
    matches!(v, Value::String(s) if s == MASK || (s.len() >= 4 && s.chars().all(|c| c == '*')))
}

/// A setting's value in one form, for telling whether two are the same: without regard to
/// spaces around it, a closing slash or the order of a list.
pub fn comparable(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.trim().trim_end_matches('/').to_string(),
        Value::Array(items) => {
            let mut items: Vec<String> = items.iter().map(comparable).collect();
            items.sort();
            items.join(",")
        }
        other => other.to_string(),
    }
}

/// Stands in for a secret the source would not give out while a record is checked.
pub const STAND_IN: &str = "x";

/// Of the secrets the source kept back, those `settings` has nothing for, under the names the
/// kind's `fields` have.
pub fn unfilled<'a>(
    fields: impl Iterator<Item = &'a str>,
    masked: &[String],
    settings: &Map<String, Value>,
) -> Vec<String> {
    fields
        .filter(|field| masked.iter().any(|m| m.eq_ignore_ascii_case(field)))
        .filter(|field| settings.get(*field).map(comparable).unwrap_or_default().is_empty())
        .map(str::to_string)
        .collect()
}

/// Sets each of `keys` to `value`.
pub fn put(settings: &mut Value, keys: &[String], value: &str) {
    if let Some(map) = settings.as_object_mut() {
        for key in keys {
            map.insert(key.clone(), Value::from(value));
        }
    }
}

/// Whether a settings key names a secret.
pub fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.ends_with("key")
        || ["password", "apikey", "api_key", "token", "secret", "passkey", "cookie", "webhook"]
            .iter()
            .any(|word| k.contains(word))
}

/// A value as it may appear in the report.
pub fn shown(key: &str, v: &Value) -> Option<String> {
    if is_secret_key(key) {
        return None;
    }
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// The name a record goes by in the report.
pub fn name_of(v: &Value) -> String {
    for key in ["title", "name", "label", "artistName", "sourceTitle", "path", "username", "displayName"] {
        if let Some(name) = s(v, key) {
            return name;
        }
    }
    match i(v, "id") {
        Some(id) => format!("#{id}"),
        None => "(unnamed)".into(),
    }
}

/// The id of a record at its source, as text.
pub fn source_id(v: &Value) -> Option<String> {
    i(v, "id").map(|id| id.to_string()).or_else(|| s(v, "id"))
}

/// Folds a name for comparing: letters and digits only, lower case.
pub fn fold(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}
