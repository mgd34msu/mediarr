//! The settings of an import list, described so that the interface can build its form
//! without knowing the list, and checked against that description when they are saved.
//!
//! A list's settings are one JSON object. Secrets (keys, tokens) are stored and used, never
//! given out again: they are sent as [`MASK`] when set, and [`MASK`] sent back means "keep
//! what is stored".

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::model::ListKind;

/// What a secret that is set is shown as, and what keeps it unchanged when sent back.
pub const MASK: &str = "********";

/// One choice of a field that takes one of a fixed set of values.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ListFieldOption)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
}

/// What kind of value a field takes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
#[schema(as = ListFieldKind)]
pub enum FieldKind {
    /// One line of text.
    Text,
    /// A secret: shown as [`MASK`] once set.
    Password,
    /// A whole number from `min` to `max`.
    Number {
        min: i64,
        max: i64,
    },
    Checkbox,
    /// One of the listed values.
    Select {
        options: Vec<FieldOption>,
    },
    /// Several of the values, kept as a list of texts. The choices are `options`, or, when
    /// `action` is set, what the list's action of that name gives back from the service the
    /// list reads (the interface asks for it once the connection settings are filled in).
    MultiSelect {
        options: Vec<FieldOption>,
        #[schema(required = true)]
        action: Option<String>,
    },
    /// A button that signs in to the service: the interface runs the list's `startAuth` and
    /// `finishAuth` actions. Holds no value.
    SignIn,
}

/// One setting of an import list, as the interface should offer it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ListField)]
pub struct Field {
    /// Name of the property in the settings object.
    pub key: String,
    pub label: String,
    /// A sentence or two for whoever fills it in.
    pub help: String,
    #[schema(inline)]
    pub kind: FieldKind,
    /// The value until it is changed.
    pub default: Value,
    /// Shown only to those who ask for every setting.
    pub advanced: bool,
    /// Kept by the list itself (a token the sign-in gives): never shown as a field.
    pub hidden: bool,
    /// Must not be left empty.
    pub required: bool,
    /// Shown in the empty control as an example.
    #[schema(required = true)]
    pub placeholder: Option<String>,
}

impl Field {
    fn of(key: &str, label: &str, help: &str, kind: FieldKind, default: Value) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            help: help.into(),
            kind,
            default,
            advanced: false,
            hidden: false,
            required: false,
            placeholder: None,
        }
    }

    pub fn text(key: &str, label: &str, help: &str, default: &str) -> Self {
        Self::of(key, label, help, FieldKind::Text, default.into())
    }

    pub fn password(key: &str, label: &str, help: &str) -> Self {
        Self::of(key, label, help, FieldKind::Password, "".into())
    }

    pub fn number(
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
            FieldKind::Number { min: *range.start(), max: *range.end() },
            default.into(),
        )
    }

    pub fn checkbox(key: &str, label: &str, help: &str, default: bool) -> Self {
        Self::of(key, label, help, FieldKind::Checkbox, default.into())
    }

    pub fn select(key: &str, label: &str, help: &str, options: &[(&str, &str)], default: &str) -> Self {
        let options = options
            .iter()
            .map(|(value, label)| FieldOption { value: (*value).into(), label: (*label).into() })
            .collect();
        Self::of(key, label, help, FieldKind::Select { options }, default.into())
    }

    /// Several of values the service names: the choices come from the list's action.
    pub fn multi_from_action(key: &str, label: &str, help: &str, action: &str) -> Self {
        Self::of(
            key,
            label,
            help,
            FieldKind::MultiSelect { options: Vec::new(), action: Some(action.into()) },
            Value::Array(Vec::new()),
        )
    }

    pub fn sign_in(label: &str, help: &str) -> Self {
        Self::of("signIn", label, help, FieldKind::SignIn, Value::Null)
    }

    /// A field the list keeps for itself: text, never shown as a field. A secret one when
    /// `secret`.
    pub fn kept(key: &str, label: &str, secret: bool) -> Self {
        let mut field = if secret { Self::password(key, label, "") } else { Self::text(key, label, "", "") };
        field.hidden = true;
        field
    }

    pub fn advanced(mut self) -> Self {
        self.advanced = true;
        self
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub fn placeholder(mut self, text: &str) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    fn is_secret(&self) -> bool {
        matches!(self.kind, FieldKind::Password)
    }

    /// Whether `value` is one this field takes.
    fn check(&self, value: &Value, strict: bool) -> std::result::Result<(), String> {
        let fits = match (&self.kind, value) {
            (FieldKind::Text | FieldKind::Password, Value::String(text)) => {
                !text.contains(['\n', '\r']) && text.chars().count() <= 2000
            }
            (FieldKind::Number { min, max }, Value::Number(n)) => {
                n.as_i64().is_some_and(|n| (*min..=*max).contains(&n))
            }
            (FieldKind::Checkbox, Value::Bool(_)) => true,
            (FieldKind::Select { options }, Value::String(text)) => options.iter().any(|o| o.value == *text),
            (FieldKind::MultiSelect { options, action }, Value::Array(items)) => {
                items.iter().all(|item| item.as_str().is_some_and(|s| !s.contains(['\n', '\r'])))
                    && (action.is_some()
                        || items
                            .iter()
                            .all(|item| options.iter().any(|o| Some(o.value.as_str()) == item.as_str())))
            }
            (FieldKind::SignIn, Value::Null) => true,
            _ => false,
        };
        if !fits {
            return Err(match &self.kind {
                FieldKind::Text | FieldKind::Password => "must be one line of text".into(),
                FieldKind::Number { min, max } => format!("must be a whole number from {min} to {max}"),
                FieldKind::Checkbox => "must be true or false".into(),
                FieldKind::Select { options } => format!(
                    "must be one of: {}",
                    options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>().join(", ")
                ),
                FieldKind::MultiSelect { .. } => "must be a list of known values".into(),
                FieldKind::SignIn => "holds no value".into(),
            });
        }
        if strict && self.required && value.as_str().is_some_and(|text| text.trim().is_empty()) {
            return Err("must not be empty".into());
        }
        Ok(())
    }
}

/// What the lists of a media kind set for the titles they add, besides the settings of the
/// first version. It is kept in `versionData`, which the media type's module is handed when
/// a title is added.
pub fn add_fields(kind: ListKind) -> Vec<Field> {
    match kind {
        ListKind::Series => vec![Field::select(
            "seriesType",
            "Series type",
            "How the episodes of the series this list adds are numbered. Lists of anime need Anime.",
            &[("standard", "Standard"), ("daily", "Daily"), ("anime", "Anime")],
            "standard",
        )],
        ListKind::Movie | ListKind::Music => Vec::new(),
    }
}

/// What is wrong with one of [`add_fields`] in a list's `versionData`.
pub(crate) fn check_add_fields(kind: ListKind, version_data: &Value) -> std::result::Result<(), String> {
    for field in add_fields(kind) {
        if let Some(value) = version_data.get(&field.key).filter(|value| !value.is_null()) {
            field.check(value, true).map_err(|why| format!("{} {why}", field.key))?;
        }
    }
    Ok(())
}

/// Why settings were not accepted: by field key, what is wrong with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Problems(pub BTreeMap<String, String>);

impl std::fmt::Display for Problems {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let said: Vec<String> = self.0.iter().map(|(key, problem)| format!("{key} {problem}")).collect();
        f.write_str(&said.join("; "))
    }
}

/// Settings made complete and checked: every field is there (its default where it was left
/// out), each value is one its field takes, and nothing else is in it. A secret sent as
/// [`MASK`] keeps its value in `stored`.
pub fn complete(
    fields: &[Field],
    given: &Value,
    stored: Option<&Value>,
) -> std::result::Result<Value, Problems> {
    complete_with(fields, given, stored, true)
}

/// As [`complete`]; with `strict` off, a required field may be empty (settings of a list that
/// is still being filled in, used for its sign-in and for the choices it offers).
pub fn complete_with(
    fields: &[Field],
    given: &Value,
    stored: Option<&Value>,
    strict: bool,
) -> std::result::Result<Value, Problems> {
    let empty = Map::new();
    let given = match given {
        Value::Null => &empty,
        Value::Object(map) => map,
        _ => {
            let mut problems = Problems::default();
            problems.0.insert("settings".into(), "must be an object".into());
            return Err(problems);
        }
    };
    let mut problems = Problems::default();
    for key in given.keys() {
        if !fields.iter().any(|f| f.key == *key) {
            problems.0.insert(key.clone(), "is not a setting of this list".into());
        }
    }
    let mut out = Map::new();
    for field in fields {
        if matches!(field.kind, FieldKind::SignIn) {
            continue;
        }
        let before = stored.and_then(|s| s.get(&field.key));
        let mut value = match given.get(&field.key) {
            None | Some(Value::Null) => before.cloned().unwrap_or_else(|| field.default.clone()),
            Some(value) => value.clone(),
        };
        if field.is_secret() && value.as_str() == Some(MASK) {
            value = before.cloned().unwrap_or_else(|| "".into());
        }
        if let Err(problem) = field.check(&value, strict) {
            problems.0.insert(field.key.clone(), problem);
        }
        out.insert(field.key.clone(), value);
    }
    if problems.0.is_empty() { Ok(Value::Object(out)) } else { Err(problems) }
}

/// The settings as they are given out: every secret that is set shown as [`MASK`].
pub fn masked(fields: &[Field], settings: &Value) -> Value {
    let mut out = settings.clone();
    let Some(map) = out.as_object_mut() else { return out };
    for field in fields.iter().filter(|f| f.is_secret()) {
        if let Some(value) = map.get_mut(&field.key)
            && value.as_str().is_some_and(|s| !s.is_empty())
        {
            *value = MASK.into();
        }
    }
    out
}

/// Reads complete settings into a list's own settings type.
pub fn read<T: DeserializeOwned>(settings: &Value) -> crate::Result<T> {
    serde_json::from_value(settings.clone())
        .map_err(|error| crate::Error::Invalid(format!("the settings do not fit this list: {error}")))
}

/// A text setting, trimmed; empty when it is not set.
pub fn text<'a>(settings: &'a Value, key: &str) -> &'a str {
    settings.get(key).and_then(Value::as_str).map(str::trim).unwrap_or("")
}

/// A whole-number setting.
pub fn number(settings: &Value, key: &str) -> i64 {
    settings.get(key).and_then(Value::as_i64).unwrap_or(0)
}

pub fn flag(settings: &Value, key: &str) -> bool {
    settings.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// A list-of-texts setting.
pub fn texts(settings: &Value, key: &str) -> Vec<String> {
    settings
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|i| i.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}
