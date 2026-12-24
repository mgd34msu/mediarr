//! The settings of a download client, described so that the interface can build its form
//! without knowing the client, and checked against that description when they are saved.
//!
//! A client's settings are one JSON object. Most fields hold one value. A field that is
//! [`Field::per_media`] holds one value for each media type and one for grabs that are not
//! for a title in the library (a release sent from an indexer search): an object with a key
//! per [`Scope`]. That is how one client serves every media type with its own category,
//! priority and folder for each, where upstream needed one application per media type.
//!
//! Secrets (passwords, keys, tokens) are stored and used, never given out again: they are
//! sent as [`MASK`] when set, and [`MASK`] sent back means "keep what is stored".

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// What a secret that is set is shown as, and what keeps it unchanged when sent back.
pub const MASK: &str = "********";

/// The scope of grabs that are not for a title in the library.
pub const OTHER: &str = "other";

/// One media type, or [`OTHER`], as a per-media-type field knows it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ClientScope)]
pub struct Scope {
    /// The media type's id, or `other`.
    pub id: String,
    /// What the interface calls it.
    pub label: String,
    /// The category a client files this media type's downloads under unless told otherwise.
    pub default_category: String,
}

impl Scope {
    pub fn other() -> Self {
        Self { id: OTHER.into(), label: "Other grabs".into(), default_category: "mediarr".into() }
    }
}

/// One choice of a field that takes one of a fixed set of values.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ClientFieldOption)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
}

/// What kind of value a field takes.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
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
    /// A number with a fraction, from `min` to `max`.
    Decimal {
        min: f64,
        max: f64,
    },
    Checkbox,
    /// One of the listed values.
    Select {
        options: Vec<FieldOption>,
    },
    /// A path on the machine Mediarr runs on, or on the client's machine where the help says so.
    Path,
    /// A list of short texts.
    TextList,
}

/// One setting of a download client, as the interface should offer it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ClientField)]
pub struct Field {
    /// Name of the property in the settings object.
    pub key: String,
    pub label: String,
    /// A sentence or two for whoever fills it in.
    pub help: String,
    #[schema(inline)]
    pub kind: FieldKind,
    /// The value until it is changed. For a per-media-type field, an object with a value
    /// for each scope.
    pub default: Value,
    /// Shown only to those who ask for every setting.
    pub advanced: bool,
    /// Holds one value per scope (see the module documentation).
    pub per_media: bool,
    /// Must not be left empty.
    pub required: bool,
    /// Shown in the empty control as an example.
    #[schema(required = true)]
    pub placeholder: Option<String>,
    /// What the number counts, for example `minutes`.
    #[schema(required = true)]
    pub unit: Option<String>,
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
            per_media: false,
            required: false,
            placeholder: None,
            unit: None,
        }
    }

    pub fn text(key: &str, label: &str, help: &str, default: &str) -> Self {
        Self::of(key, label, help, FieldKind::Text, default.into())
    }

    pub fn password(key: &str, label: &str, help: &str) -> Self {
        Self::of(key, label, help, FieldKind::Password, "".into())
    }

    pub fn path(key: &str, label: &str, help: &str) -> Self {
        Self::of(key, label, help, FieldKind::Path, "".into())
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

    pub fn text_list(key: &str, label: &str, help: &str, default: &[&str]) -> Self {
        Self::of(key, label, help, FieldKind::TextList, default.iter().map(|s| Value::from(*s)).collect())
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

    pub fn unit(mut self, unit: &str) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// Makes the field hold one value per scope, each starting as `default(scope)`.
    pub fn per_media(mut self, scopes: &[Scope], default: impl Fn(&Scope) -> Value) -> Self {
        self.per_media = true;
        self.default = Value::Object(scopes.iter().map(|scope| (scope.id.clone(), default(scope))).collect());
        self
    }

    /// The same value for every scope.
    pub fn per_media_same(self, scopes: &[Scope]) -> Self {
        let default = self.default.clone();
        self.per_media(scopes, move |_| default.clone())
    }

    fn is_secret(&self) -> bool {
        matches!(self.kind, FieldKind::Password)
    }

    /// Whether `value` is one this field takes as one value (not per scope).
    fn check_one(&self, value: &Value) -> std::result::Result<(), String> {
        let fits = match (&self.kind, value) {
            (FieldKind::Text | FieldKind::Password | FieldKind::Path, Value::String(text)) => {
                !text.contains(['\n', '\r']) && text.chars().count() <= 2000
            }
            (FieldKind::Number { min, max }, Value::Number(n)) => {
                n.as_i64().is_some_and(|n| (*min..=*max).contains(&n))
            }
            (FieldKind::Decimal { min, max }, Value::Number(n)) => {
                n.as_f64().is_some_and(|n| n >= *min && n <= *max)
            }
            (FieldKind::Checkbox, Value::Bool(_)) => true,
            (FieldKind::Select { options }, Value::String(text)) => options.iter().any(|o| o.value == *text),
            (FieldKind::TextList, Value::Array(items)) => {
                items.iter().all(|item| item.as_str().is_some_and(|s| !s.contains(['\n', '\r'])))
            }
            _ => false,
        };
        if !fits {
            return Err(match &self.kind {
                FieldKind::Text | FieldKind::Password | FieldKind::Path => "must be one line of text".into(),
                FieldKind::Number { min, max } => format!("must be a whole number from {min} to {max}"),
                FieldKind::Decimal { min, max } => format!("must be a number from {min} to {max}"),
                FieldKind::Checkbox => "must be true or false".into(),
                FieldKind::Select { options } => format!(
                    "must be one of: {}",
                    options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>().join(", ")
                ),
                FieldKind::TextList => "must be a list of texts".into(),
            });
        }
        if self.required && value.as_str().is_some_and(|text| text.trim().is_empty()) {
            return Err("must not be empty".into());
        }
        Ok(())
    }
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
            problems.0.insert(key.clone(), "is not a setting of this client".into());
        }
    }
    let mut out = Map::new();
    for field in fields {
        let before = stored.and_then(|s| s.get(&field.key));
        let value = match given.get(&field.key) {
            None | Some(Value::Null) => before.cloned().unwrap_or_else(|| field.default.clone()),
            Some(value) => value.clone(),
        };
        let value = if field.per_media {
            let Value::Object(mut per) = value else {
                problems.0.insert(field.key.clone(), "must have a value for each media type".into());
                continue;
            };
            let defaults = field.default.as_object().cloned().unwrap_or_default();
            // Scopes are those the field was built for; a media type that is gone is dropped
            // and a new one gets its default.
            per.retain(|scope, _| defaults.contains_key(scope));
            for (scope, default) in defaults {
                per.entry(scope).or_insert(default);
            }
            for (scope, value) in per.iter_mut() {
                if field.is_secret() && value.as_str() == Some(MASK) {
                    *value = before.and_then(|b| b.get(scope)).cloned().unwrap_or_else(|| "".into());
                }
                if let Err(problem) = field.check_one(value) {
                    problems.0.insert(format!("{}.{scope}", field.key), problem);
                }
            }
            Value::Object(per)
        } else {
            let value = if field.is_secret() && value.as_str() == Some(MASK) {
                before.cloned().unwrap_or_else(|| "".into())
            } else {
                value
            };
            if let Err(problem) = field.check_one(&value) {
                problems.0.insert(field.key.clone(), problem);
            }
            value
        };
        out.insert(field.key.clone(), value);
    }
    if problems.0.is_empty() { Ok(Value::Object(out)) } else { Err(problems) }
}

/// The settings as they are given out: every secret that is set shown as [`MASK`].
pub fn masked(fields: &[Field], settings: &Value) -> Value {
    let mut out = settings.clone();
    let Some(map) = out.as_object_mut() else { return out };
    for field in fields.iter().filter(|f| f.is_secret()) {
        let Some(value) = map.get_mut(&field.key) else { continue };
        let hide = |value: &mut Value| {
            if value.as_str().is_some_and(|s| !s.is_empty()) {
                *value = MASK.into();
            }
        };
        match value {
            Value::Object(per) => per.values_mut().for_each(hide),
            value => hide(value),
        }
    }
    out
}

/// Reads complete settings into a client's own settings type.
pub fn read<T: DeserializeOwned>(settings: &Value) -> crate::Result<T> {
    serde_json::from_value(settings.clone())
        .map_err(|error| crate::Error::Invalid(format!("the settings do not fit this client: {error}")))
}

/// A value for each scope, as a per-media-type field holds it.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(transparent)]
pub struct PerMedia<T>(pub BTreeMap<String, T>);

impl<T> PerMedia<T> {
    /// The value for a grab of `media_type`, or for other grabs when there is none.
    pub fn get(&self, media_type: Option<&str>) -> Option<&T> {
        self.0.get(media_type.unwrap_or(OTHER))
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.0.values()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &T)> {
        self.0.iter()
    }
}

impl PerMedia<String> {
    /// The value for a grab of `media_type`, empty when there is none.
    pub fn text(&self, media_type: Option<&str>) -> &str {
        self.get(media_type).map(String::as_str).unwrap_or("")
    }

    /// The scope whose value this is, when `value` is not empty.
    pub fn scope_of(&self, value: &str) -> Option<&str> {
        if value.is_empty() {
            return None;
        }
        self.0.iter().find(|(_, v)| v.eq_ignore_ascii_case(value)).map(|(scope, _)| scope.as_str())
    }

    /// Every value that is set, each once.
    pub fn set_values(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.0.values().map(String::as_str).filter(|v| !v.is_empty()).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether a scope has no value: what is grabbed for it carries no category, and is found
    /// among the downloads that have none.
    pub fn any_blank(&self) -> bool {
        self.0.values().any(String::is_empty)
    }

    /// Whether a download its client files under `category`, empty for none, is in one of the
    /// scopes. With no value set anywhere every download is.
    pub fn takes(&self, category: &str) -> bool {
        self.0.values().any(|v| v == category) || self.0.values().all(String::is_empty)
    }
}

// ----- the fields most clients share --------------------------------------------------------

pub fn host() -> Field {
    Field::text("host", "Host", "The name or address of the machine the client runs on.", "localhost")
        .required()
}

pub fn port(default: i64) -> Field {
    Field::number(
        "port",
        "Port",
        "The port the client's web interface or API listens on.",
        1..=65535,
        default,
    )
}

pub fn use_ssl() -> Field {
    Field::checkbox("useSsl", "Use SSL", "Connect to the client over HTTPS.", false)
}

pub fn url_base(help: &str, default: &str) -> Field {
    Field::text("urlBase", "URL base", help, default).advanced()
}

pub fn username() -> Field {
    Field::text("username", "Username", "The user name to sign in to the client with.", "")
}

pub fn password() -> Field {
    Field::password("password", "Password", "The password to sign in to the client with.")
}

pub fn api_key(help: &str) -> Field {
    Field::password("apiKey", "API key", help).required()
}

/// The category, or label, each media type's downloads are filed under.
pub fn category(scopes: &[Scope], help: &str) -> Field {
    Field::text("category", "Category", help, "")
        .per_media(scopes, |scope| Value::from(scope.default_category.clone()))
}

/// The category a download is moved to once it is imported.
pub fn imported_category(scopes: &[Scope]) -> Field {
    Field::text(
        "importedCategory",
        "Post-import category",
        "The category a download is moved to after Mediarr imported it. Left empty, it stays where it is. Mediarr never imports from this category, so the download can be kept seeding and is out of its way.",
        "",
    )
    .advanced()
    .per_media_same(scopes)
}

/// Priority for releases that came out in the last 14 days.
pub fn recent_priority(scopes: &[Scope], options: &[(&str, &str)], default: &str) -> Field {
    Field::select(
        "recentPriority",
        "Recent priority",
        "The priority for releases that came out within the last 14 days.",
        options,
        default,
    )
    .per_media_same(scopes)
}

/// Priority for releases that came out more than 14 days ago.
pub fn older_priority(scopes: &[Scope], options: &[(&str, &str)], default: &str) -> Field {
    Field::select(
        "olderPriority",
        "Older priority",
        "The priority for releases that came out more than 14 days ago.",
        options,
        default,
    )
    .per_media_same(scopes)
}

/// The folder in the client's machine a media type's downloads go to.
pub fn directory(scopes: &[Scope], help: &str) -> Field {
    Field::path("directory", "Directory", help).advanced().per_media_same(scopes)
}
