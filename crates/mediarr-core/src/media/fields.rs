//! What a media type says about its own data, so that the interface can show and edit it
//! without knowing the type: the fields of the data a title or an item carries, the settings
//! of a version and of the module, the keys a list can be sorted by, and the icon.
//!
//! Everything here is declared by the module and checked by the core: a declaration that does
//! not hold together is refused when the module is registered, and values are checked against
//! the declaration when they are stored.

use chrono::{DateTime, NaiveDate};
use serde_json::Value;

/// What kind of value a field of `title.data` or `item.data` holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum DataKind {
    Text,
    Integer,
    Boolean,
    /// A day (`2024-05-17`) or a moment (RFC 3339), as text.
    Date,
}

/// One field of the data a title or an item carries, as the interface should show it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DataField {
    /// Name of the property inside `data`.
    pub key: String,
    pub label: String,
    #[schema(inline)]
    pub kind: DataKind,
    /// Whether the field is a column where titles, or the items of a title, are listed.
    pub in_list: bool,
    /// Whether the field is shown on the page of the title, or with the item when it is
    /// looked at on its own.
    pub in_detail: bool,
    /// Whether lists can be ordered by this field. For a field of a title this makes
    /// `data.<key>` one of the list's sort keys.
    pub sortable: bool,
    /// The values the field takes, when they are a fixed set: lists of titles can be
    /// filtered by them (sortable fields only).
    #[serde(default)]
    #[schema(required = true)]
    pub choices: Vec<Choice>,
}

impl DataField {
    pub fn new(key: &str, label: &str, kind: DataKind) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            kind,
            in_list: false,
            in_detail: true,
            sortable: false,
            choices: Vec::new(),
        }
    }

    /// The fixed set of values the field takes, as (value, label).
    pub fn choices(mut self, choices: &[(&str, &str)]) -> Self {
        self.choices = choices.iter().map(|(value, label)| Choice::new(value, label)).collect();
        self
    }

    pub fn in_list(mut self) -> Self {
        self.in_list = true;
        self
    }

    pub fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }

    /// Whether `value` is of this field's kind. A field may always be left out or null.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        let fits = match (self.kind, value) {
            (_, Value::Null) => true,
            (DataKind::Text, Value::String(_)) => true,
            (DataKind::Integer, Value::Number(n)) => n.is_i64(),
            (DataKind::Boolean, Value::Bool(_)) => true,
            (DataKind::Date, Value::String(text)) => is_date(text),
            _ => false,
        };
        if fits {
            return Ok(());
        }
        Err(format!(
            "{} must be {}",
            self.key,
            match self.kind {
                DataKind::Text => "text",
                DataKind::Integer => "a whole number",
                DataKind::Boolean => "true or false",
                DataKind::Date => "a date such as 2024-05-17 or a time in RFC 3339 form",
            }
        ))
    }

    /// The value in a form whose bytes order the way the values do, for sorting in the
    /// database. `None` when there is no value.
    pub fn sort_value(&self, value: &Value) -> Option<Vec<u8>> {
        match (self.kind, value) {
            (DataKind::Text, Value::String(text)) => Some(crate::text::sort_key(text)),
            // Flipping the sign bit makes the bytes of negative numbers come first.
            (DataKind::Integer, Value::Number(n)) => {
                n.as_i64().map(|n| ((n as u64) ^ (1 << 63)).to_be_bytes().to_vec())
            }
            (DataKind::Boolean, Value::Bool(b)) => Some(vec![u8::from(*b)]),
            (DataKind::Date, Value::String(text)) => date_key(text).map(String::into_bytes),
            _ => None,
        }
    }
}

fn is_date(text: &str) -> bool {
    date_key(text).is_some()
}

/// A day or a moment as text that orders by time: the day, then the time of day in UTC.
fn date_key(text: &str) -> Option<String> {
    if let Ok(day) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return Some(day.format("%Y-%m-%d").to_string());
    }
    DateTime::parse_from_rfc3339(text).ok().map(|t| t.to_utc().format("%Y-%m-%dT%H:%M:%S%.6f").to_string())
}

/// One choice of a setting that takes one of a fixed set of values.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    /// What is stored.
    pub value: String,
    /// What is shown.
    pub label: String,
}

impl Choice {
    pub fn new(value: &str, label: &str) -> Self {
        Self { value: value.into(), label: label.into() }
    }
}

/// What kind of value a setting takes, with its limits.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SettingKind {
    Boolean,
    /// A whole number from `min` to `max`.
    Integer {
        min: i64,
        max: i64,
    },
    /// One line of text of at most `maxLength` characters.
    #[serde(rename_all = "camelCase")]
    Text {
        max_length: u32,
    },
    /// One of the listed values.
    OneOf {
        options: Vec<Choice>,
    },
}

/// One setting, as the interface should offer it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingField {
    /// Name of the property in the settings document.
    pub key: String,
    pub label: String,
    /// A sentence or two for whoever is about to change the setting.
    pub help: String,
    #[schema(inline)]
    pub kind: SettingKind,
    /// The value the setting has until it is changed.
    pub default: Value,
}

impl SettingField {
    pub fn boolean(key: &str, label: &str, help: &str, default: bool) -> Self {
        Self::of(key, label, help, SettingKind::Boolean, Value::Bool(default))
    }

    pub fn integer(
        key: &str,
        label: &str,
        help: &str,
        range: std::ops::RangeInclusive<i64>,
        default: i64,
    ) -> Self {
        Self::of(
            key,
            label,
            help,
            SettingKind::Integer { min: *range.start(), max: *range.end() },
            default.into(),
        )
    }

    pub fn text(key: &str, label: &str, help: &str, max_length: u32, default: &str) -> Self {
        Self::of(key, label, help, SettingKind::Text { max_length }, default.into())
    }

    pub fn one_of(key: &str, label: &str, help: &str, options: &[(&str, &str)], default: &str) -> Self {
        let options = options.iter().map(|(value, label)| Choice::new(value, label)).collect();
        Self::of(key, label, help, SettingKind::OneOf { options }, default.into())
    }

    fn of(key: &str, label: &str, help: &str, kind: SettingKind, default: Value) -> Self {
        Self { key: key.into(), label: label.into(), help: help.into(), kind, default }
    }

    /// Whether `value` is one this setting takes.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        match (&self.kind, value) {
            (SettingKind::Boolean, Value::Bool(_)) => Ok(()),
            (SettingKind::Boolean, _) => Err(format!("{} must be true or false", self.key)),
            (SettingKind::Integer { min, max }, Value::Number(n))
                if n.as_i64().is_some_and(|n| (*min..=*max).contains(&n)) =>
            {
                Ok(())
            }
            (SettingKind::Integer { min, max }, _) => {
                Err(format!("{} must be a whole number from {min} to {max}", self.key))
            }
            (SettingKind::Text { max_length }, Value::String(text))
                if crate::text::line(&self.key, text, *max_length as usize)
                    .is_ok_and(|line| line == *text) =>
            {
                Ok(())
            }
            (SettingKind::Text { max_length }, _) => Err(format!(
                "{} must be one line of text of at most {max_length} characters, without space around it",
                self.key
            )),
            (SettingKind::OneOf { options }, Value::String(text))
                if options.iter().any(|o| o.value == *text) =>
            {
                Ok(())
            }
            (SettingKind::OneOf { options }, _) => Err(format!(
                "{} must be one of: {}",
                self.key,
                options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>().join(", ")
            )),
        }
    }
}

/// A section of settings a module owns, with the fields the interface offers for it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSection {
    /// Name of the section in the settings API.
    pub key: String,
    pub label: String,
    pub fields: Vec<SettingField>,
}

/// Something the list of a media type's titles can be ordered by.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SortKey {
    /// What is given as `sortBy`: `name`, `added`, `year`, or `data.<key>` for a sortable
    /// field of the title's data.
    pub id: String,
    pub label: String,
}

impl SortKey {
    pub fn new(id: &str, label: &str) -> Self {
        Self { id: id.into(), label: label.into() }
    }
}

/// The sort keys every media type can offer without declaring a field for them.
pub const BUILT_IN_SORT_KEYS: [&str; 3] = ["name", "added", "year"];

/// A settings document made complete and checked: every declared field is there (the default
/// where it was left out), each value is one its field takes, and nothing else is in it.
pub fn complete_settings(fields: &[SettingField], given: &Value) -> Result<Value, String> {
    let empty = serde_json::Map::new();
    let given = match given {
        Value::Null => &empty,
        Value::Object(given) => given,
        _ => return Err("settings are given as an object".into()),
    };
    if let Some(unknown) = given.keys().find(|key| !fields.iter().any(|f| f.key == **key)) {
        return Err(match fields.is_empty() {
            true => format!("there is no setting {unknown}: this media type has no settings here"),
            false => format!(
                "there is no setting {unknown}; the settings are: {}",
                fields.iter().map(|f| f.key.as_str()).collect::<Vec<_>>().join(", ")
            ),
        });
    }
    let mut full = serde_json::Map::new();
    for field in fields {
        let value = given.get(&field.key).unwrap_or(&field.default);
        field.check(value)?;
        full.insert(field.key.clone(), value.clone());
    }
    Ok(Value::Object(full))
}

/// A stored settings document as it is read: every declared field, with the stored value
/// where there is one the field still takes, and the default where there is not. Settings
/// stored before a field was declared, or before its limits changed, read as the default.
pub fn stored_settings(fields: &[SettingField], stored: &Value) -> Value {
    let full = fields.iter().map(|field| {
        let value =
            stored.get(&field.key).filter(|value| field.check(value).is_ok()).unwrap_or(&field.default);
        (field.key.clone(), value.clone())
    });
    Value::Object(full.collect())
}

/// Whether the declared fields of `data` hold values of their kinds. Properties that are not
/// declared are the module's own business and pass.
pub fn check_data(fields: &[DataField], data: &Value) -> Result<(), String> {
    let Value::Object(data) = data else {
        return Err("data is given as an object".into());
    };
    for field in fields {
        if let Some(value) = data.get(&field.key) {
            field.check(value)?;
        }
    }
    Ok(())
}

/// The longest path data an icon can have.
pub const ICON_PATH_MAX: usize = 4000;

/// Whether `path` is SVG path data and nothing else: the commands and numbers of a path, so
/// that it can be put into the page as the `d` of a `path` element whatever module it came
/// from.
pub fn check_icon_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > ICON_PATH_MAX {
        return Err(format!("an icon is path data of 1 to {ICON_PATH_MAX} characters"));
    }
    if !path.starts_with(['M', 'm']) {
        return Err("an icon's path data starts with a move (M or m)".into());
    }
    match path.chars().find(|c| !(c.is_ascii_digit() || "MmLlHhVvCcSsQqTtAaZz .,-+eE".contains(*c))) {
        Some(other) => {
            Err(format!("an icon's path data may hold path commands and numbers only, not {other:?}"))
        }
        None => Ok(()),
    }
}

/// Whether `key` can be the name of a property: letters and digits, starting with a lower-case
/// letter, as the API writes its own.
pub fn is_property_name(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && key.len() <= 60
        && chars.all(|c| c.is_ascii_alphanumeric())
}
