//! Filling the settings of a Mediarr kind (a notification target, an import list) from the
//! settings an install keeps for it.
//!
//! The kinds describe their fields as data: a key, and what kind of value it takes, written
//! `{ "key": ..., "kind": { "type": "select", "options": [...] } }`. A source setting goes into
//! the field of the same name when its value is one the field takes, or can be made one:
//! upstream writes a choice as a number in the order of its options, a list as text with
//! commas. What has no field, or no value the field takes, is reported.

use serde_json::{Map, Value, json};

use crate::value as v;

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
        .map(|o| {
            o.iter()
                .map(|o| (v::text(o, "value"), v::text(o, "label")))
                .collect()
        })
        .unwrap_or_default()
}

fn choice(options: &[(String, String)], value: &Value) -> Option<String> {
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

/// The value made into one a field of this kind takes, if it can be.
fn convert(kind: &Value, value: &Value) -> Option<Value> {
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
            choice(&options, value).map(Value::String)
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
                } else {
                    out.push(json!(choice(&options, item)?));
                }
            }
            Some(Value::Array(out))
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
            Value::String(s) => Some(json!(s.split(',').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>())),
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

/// Fills the fields (each as its JSON form) from the source's settings.
pub fn fill(fields: &[Value], source: &Map<String, Value>) -> Filled {
    let mut out = Filled::default();
    let mut used: Vec<&str> = Vec::new();
    for field in fields {
        let key = v::text(field, "key");
        let Some((source_key, value)) = source.iter().find(|(k, _)| k.eq_ignore_ascii_case(&key)) else { continue };
        used.push(source_key);
        if value.is_null() {
            continue;
        }
        if v::is_masked(value) {
            out.masked.push(source_key.clone());
            continue;
        }
        let kind = field.get("kind").cloned().unwrap_or(Value::Null);
        match convert(&kind, value) {
            Some(value) => {
                out.settings.insert(key, value);
            }
            None => {
                let ty = kind.get("type").and_then(Value::as_str).unwrap_or("text");
                let why = if ty == "signIn" || ty == "oAuth" {
                    "the account has to be signed in to again in Mediarr".to_string()
                } else {
                    format!("not a value Mediarr's {} setting takes", v::text(field, "label"))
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
