//! Filling the settings of a Mediarr kind (a notification target, an import list) from the
//! settings an install keeps for it.
//!
//! The kinds describe their fields as data: a key, and what kind of value it takes, written
//! `{ "key": ..., "kind": { "type": "select", "options": [...] } }`. A source setting goes into
//! the field of the same name when its value is one the field takes, or can be made one:
//! upstream writes a choice as a number, a list as text with commas. What has no field, or no
//! value the field takes, is reported.
//!
//! Most choices are numbered in the order of Mediarr's options. [`numbered`] knows the others.

use serde_json::{Map, Value, json};

use crate::model::SourceApp;
use crate::value as v;

/// What the number of a choice stands for.
#[derive(Debug, Clone, Copy)]
pub enum Numbered {
    /// One of Mediarr's values itself, or a place among them.
    InOrder,
    /// This value of Mediarr's.
    Value(&'static str),
    /// Nothing Mediarr has.
    Unknown,
}

/// The meaning of `number` in the choice `key` of a kind (a download client, a notification,
/// an import list) at an install of `app`. The applications number the same choice each in
/// their own way, so this table has every choice whose numbers are not the order of Mediarr's
/// options.
pub fn numbered(app: SourceApp, kind: &str, key: &str, number: i64) -> Numbered {
    let from = |first: i64, names: &'static str| {
        let place = usize::try_from(number.checked_sub(first)?).ok()?;
        names.split(' ').nth(place)
    };
    let found = match (kind, key) {
        ("sabnzbd", "recentPriority" | "olderPriority") => match number {
            -100 => Some("default"),
            _ => from(-2, "paused low normal high force"),
        },
        ("nzbget", "recentPriority" | "olderPriority") => match number {
            -100 => Some("veryLow"),
            -50 => Some("low"),
            0 => Some("normal"),
            50 => Some("high"),
            100 => Some("veryHigh"),
            900 => Some("force"),
            _ => None,
        },
        ("nzbvortex", "recentPriority" | "olderPriority") => from(-1, "low normal high"),
        ("Webhook", "method") => from(1, "POST PUT"),
        ("Discord", "grabFields") => match app {
            SourceApp::Radarr => from(
                0,
                "overview rating genres quality group size links release poster fanart indexer \
                 customFormats customFormatScore tags",
            ),
            SourceApp::Prowlarr => from(0, "release indexer"),
            _ => from(
                0,
                "overview rating genres quality group size links release poster fanart indexer \
                 customFormats customFormatScore",
            ),
        },
        ("Discord", "importFields") => match app {
            SourceApp::Radarr => from(
                0,
                "overview rating genres quality codecs group size languages subtitles links release \
                 poster fanart tags customFormats customFormatScore",
            ),
            SourceApp::Sonarr => from(
                0,
                "overview rating genres quality codecs group size languages subtitles links release \
                 poster fanart customFormats customFormatScore",
            ),
            _ => from(0, "overview rating genres quality group size links release poster fanart"),
        },
        ("Discord", "manualInteractionFields") => {
            from(0, "overview rating genres quality group size links downloadTitle poster fanart tags")
        }
        (_, "metadataLinks" | "preferredMetadataLink") => match app {
            SourceApp::Sonarr => from(0, "imdb tvdb tvmaze trakt"),
            _ => from(0, "tmdb imdb trakt"),
        },
        ("TMDbPopularImport", "tmdbListType") => from(1, "theaters popular top upcoming"),
        ("TMDbUserImport", "listType") => from(1, "watchlist recommendations rated favorite"),
        ("TMDbPopularImport", "languageCode") => from(
            0,
            "da nl en fi fr de el hu it ja ko no pl pt ru es sv tr vi zh ta te hi bn ro mk sl ml kn sq \
             af mr tl ur rm mn ka ga nb nn mo",
        ),
        // The lists of a year, given up upstream, still have their numbers; Mediarr has none.
        ("TraktPopularImport", "traktListType") => match app {
            SourceApp::Sonarr => from(
                0,
                "trending popular anticipated watchedWeekly watchedMonthly watchedYearly watchedAll \
                 recommendedWeekly recommendedMonthly recommendedYearly recommendedAll",
            ),
            _ => from(
                0,
                "trending popular anticipated boxoffice watchedWeekly watchedMonthly watchedYearly \
                 watchedAll recommendedWeekly recommendedMonthly recommendedYearly recommendedAll",
            ),
        },
        _ => return Numbered::InOrder,
    };
    found.map_or(Numbered::Unknown, Numbered::Value)
}

#[derive(Debug, Default)]
pub struct Filled {
    pub settings: Map<String, Value>,
    /// Secrets the source would not give out.
    pub masked: Vec<String>,
    /// Settings that found no place: the name, the value and why.
    pub unmapped: Vec<(String, Value, String)>,
}

fn options(kind: &Value) -> Vec<(String, String)> {
    kind.get("options")
        .and_then(Value::as_array)
        .map(|o| o.iter().map(|o| (v::text(o, "value"), v::text(o, "label"))).collect())
        .unwrap_or_default()
}

/// The choice being filled in: the application it comes from, the kind and the field.
#[derive(Clone, Copy)]
struct Asked<'a> {
    app: SourceApp,
    kind: &'a str,
    key: &'a str,
}

fn choice(asked: Asked<'_>, options: &[(String, String)], value: &Value) -> Option<String> {
    if let Value::Number(n) = value {
        match numbered(asked.app, asked.kind, asked.key, n.as_i64()?) {
            Numbered::InOrder => {}
            Numbered::Value(name) => {
                return options.iter().find(|(v, _)| v == name).map(|(v, _)| v.clone());
            }
            Numbered::Unknown => return None,
        }
    }
    match value {
        Value::String(text) => options
            .iter()
            .find(|(v, l)| v.eq_ignore_ascii_case(text) || l.eq_ignore_ascii_case(text))
            .map(|(v, _)| v.clone()),
        Value::Number(n) => {
            let text = n.to_string();
            options.iter().find(|(v, _)| *v == text).map(|(v, _)| v.clone()).or_else(|| {
                let index = usize::try_from(n.as_i64()?).ok()?;
                options.get(index).map(|(v, _)| v.clone())
            })
        }
        _ => None,
    }
}

/// The value made into one a field of this kind takes, if it can be. Of a list of choices,
/// those Mediarr does not have are put into `lost`.
fn convert(asked: Asked<'_>, kind: &Value, value: &Value, lost: &mut Vec<Value>) -> Option<Value> {
    let ty = kind.get("type").and_then(Value::as_str).unwrap_or("text");
    match ty {
        "text" | "password" | "path" | "url" => match value {
            Value::String(s) if !s.contains(['\n', '\r']) => Some(json!(s)),
            Value::Number(n) => Some(json!(n.to_string())),
            _ => None,
        },
        "number" => {
            let n = match value {
                Value::Number(n) => n.as_i64(),
                Value::String(s) => s.trim().parse().ok(),
                _ => None,
            }?;
            let min = kind.get("min").and_then(Value::as_i64).unwrap_or(i64::MIN);
            let max = kind.get("max").and_then(Value::as_i64).unwrap_or(i64::MAX);
            (min..=max).contains(&n).then(|| json!(n))
        }
        "decimal" => value.as_f64().map(|n| json!(n)),
        "checkbox" => match value {
            Value::Bool(b) => Some(json!(b)),
            Value::Number(n) => n.as_i64().map(|n| json!(n != 0)),
            _ => None,
        },
        "select" => {
            let options = options(kind);
            if options.is_empty() {
                // Choices fetched from the service when the form is open: any text is taken.
                return match value {
                    Value::String(s) => Some(json!(s)),
                    Value::Number(n) => Some(json!(n.to_string())),
                    _ => None,
                };
            }
            choice(asked, &options, value).map(Value::String)
        }
        "multiSelect" => {
            let options = options(kind);
            let items: Vec<Value> = match value {
                Value::Array(items) => items.clone(),
                Value::String(s) => s.split(',').map(|p| json!(p.trim())).collect(),
                other => vec![other.clone()],
            };
            let mut out = Vec::new();
            for item in &items {
                if options.is_empty() {
                    out.push(json!(match item {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    }));
                } else if let Some(chosen) = choice(asked, &options, item) {
                    out.push(json!(chosen));
                } else {
                    lost.push(item.clone());
                }
            }
            (!out.is_empty() || lost.is_empty()).then_some(Value::Array(out))
        }
        "textList" | "devices" => match value {
            Value::Array(items) => Some(json!(
                items
                    .iter()
                    .map(|i| match i {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .collect::<Vec<_>>()
            )),
            Value::String(s) => {
                Some(json!(s.split(',').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>()))
            }
            _ => None,
        },
        "keyValueList" => match value {
            Value::Array(items) => Some(json!(
                items
                    .iter()
                    .filter_map(|i| {
                        let key = v::s(i, "key").or_else(|| v::s(i, "name"))?;
                        Some(json!({ "key": key, "value": v::text(i, "value") }))
                    })
                    .collect::<Vec<_>>()
            )),
            _ => None,
        },
        // Signing in again is the only way to fill these.
        _ => None,
    }
}

/// The settings with those of Radarr's filters among the others, as Mediarr has them: they are
/// an object of their own in the database, and have its name before theirs in the API.
fn with_filters(source: &Map<String, Value>) -> Map<String, Value> {
    const FILTERS: &str = "filterCriteria";
    let mut out = Map::new();
    for (key, value) in source {
        let own = key.get(..FILTERS.len()).is_some_and(|start| start.eq_ignore_ascii_case(FILTERS));
        match value {
            Value::Object(filters) if own && key.len() == FILTERS.len() => out.extend(filters.clone()),
            _ => {
                let name = key.get(FILTERS.len()..).filter(|_| own).and_then(|rest| rest.strip_prefix('.'));
                out.insert(name.unwrap_or(key).to_string(), value.clone());
            }
        }
    }
    out
}

/// Fills the fields (each as its JSON form) of the kind `id` from the settings an install of
/// `app` has.
pub fn fill(app: SourceApp, id: &str, fields: &[Value], source: &Map<String, Value>) -> Filled {
    let source = &with_filters(source);
    let mut out = Filled::default();
    let mut used: Vec<&str> = Vec::new();
    for field in fields {
        let key = v::text(field, "key");
        let Some((source_key, value)) = source.iter().find(|(k, _)| k.eq_ignore_ascii_case(&key)) else {
            continue;
        };
        used.push(source_key);
        if value.is_null() {
            continue;
        }
        if v::is_masked(value) {
            out.masked.push(source_key.clone());
            continue;
        }
        let kind = field.get("kind").cloned().unwrap_or(Value::Null);
        let label = v::text(field, "label");
        let mut lost = Vec::new();
        match convert(Asked { app, kind: id, key: &key }, &kind, value, &mut lost) {
            Some(value) => {
                if !lost.is_empty() {
                    let why = format!("not among the choices of Mediarr's {label} setting");
                    out.unmapped.push((source_key.clone(), Value::Array(lost), why));
                }
                out.settings.insert(key, value);
            }
            None => {
                let ty = kind.get("type").and_then(Value::as_str).unwrap_or("text");
                let why = if ty == "signIn" || ty == "oAuth" {
                    "the account has to be signed in to again in Mediarr".to_string()
                } else {
                    format!("not a value Mediarr's {label} setting takes")
                };
                out.unmapped.push((source_key.clone(), value.clone(), why));
            }
        }
    }
    for (key, value) in source {
        let empty = value.is_null() || value == &json!("") || value == &json!([]);
        if !used.contains(&key.as_str()) && !empty {
            out.unmapped.push((key.clone(), value.clone(), "Mediarr's kind has no such setting".to_string()));
        }
    }
    out
}

/// The fields of a kind as their JSON form.
pub fn described<T: serde::Serialize>(fields: &[T]) -> Vec<Value> {
    fields.iter().filter_map(|f| serde_json::to_value(f).ok()).collect()
}
