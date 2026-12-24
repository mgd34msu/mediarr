//! What a record of an install said when it was imported, in a few characters: its
//! fingerprint. A later run holds the record against it, to tell what was changed at the
//! install since from what was changed here.
//!
//! A step takes the fingerprint of the values it reads, as the install gives them: with the
//! folders mapped, tags by their names, and never with an id of Mediarr. A value added to one
//! later makes every record of its kind look changed once to those who imported before.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::source::SourceData;
use crate::value as v;

/// The fingerprint of some values.
pub fn of(values: &Value) -> String {
    let mut text = String::new();
    write(values, &mut text);
    hex::encode(&Sha256::digest(text.as_bytes())[..8])
}

/// Writes values in one form: the keys of an object in order, without those that say nothing.
fn write(value: &Value, out: &mut String) {
    match value {
        Value::Object(object) => {
            let mut keys: Vec<&String> =
                object.iter().filter(|(_, value)| !value.is_null()).map(|(key, _)| key).collect();
            keys.sort();
            out.push('{');
            for key in keys {
                out.push_str(&Value::from(key.as_str()).to_string());
                out.push(':');
                write(&object[key], out);
                out.push(',');
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for item in items {
                write(item, out);
                out.push(',');
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// The values of a record under these names.
pub fn picked(record: &Value, names: &[&str]) -> Value {
    Value::Object(
        names
            .iter()
            .filter_map(|name| Some(((*name).to_string(), v::get(record, name)?.clone())))
            .collect::<Map<String, Value>>(),
    )
}

/// The names of a record's tags at its install, in order.
pub fn tags(src: &SourceData, record: &Value) -> Vec<String> {
    let ids = v::ids(record, "tags");
    let used = src.list("tag").iter().filter(|t| v::i(t, "id").is_some_and(|id| ids.contains(&id)));
    let mut labels: Vec<String> = used.map(|t| v::text(t, "label").to_lowercase()).collect();
    labels.sort();
    labels
}

/// The fingerprint of an indexer, a download client or another record with settings of its
/// kind: these and the values under `names`. A sign-in that is renewed by itself is left out:
/// see [`sign_in`].
pub fn provider(src: &SourceData, record: &Value, names: &[&str]) -> String {
    let mut settings = v::settings_of(record);
    for key in sign_in(record).keys() {
        settings.remove(key);
    }
    of(&json!([picked(record, names), tags(src, record), settings]))
}

/// The settings of a sign-in that the application renews by itself, every hour or every day,
/// which is no change anybody made.
pub fn sign_in(record: &Value) -> Map<String, Value> {
    let is = |key: &str, names: &[&str]| names.iter().any(|name| key.eq_ignore_ascii_case(name));
    let mut settings = v::settings_of(record);
    let renewed = settings
        .iter()
        .any(|(key, value)| is(key, &["refreshToken", "expires"]) && !v::comparable(value).is_empty());
    settings.retain(|key, _| renewed && is(key, &["accessToken", "refreshToken", "expires"]));
    settings
}
