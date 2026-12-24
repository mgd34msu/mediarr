//! The settings of a notification target, described so that the interface can build its form
//! without knowing the target, and checked against that description when they are saved.
//!
//! A target's settings are one JSON object. Secrets (passwords, keys, tokens) are stored and
//! used, never given out again: they are sent as [`MASK`] when set, and [`MASK`] sent back
//! means "keep what is stored". Where only a part of a value is secret, only that part is
//! replaced: the values of headers, what follows the host of a webhook address, what follows
//! the scheme of a service address.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

/// What a secret that is set is shown as, and what keeps it unchanged when sent back.
pub const MASK: &str = "********";

/// One choice of a field that takes one of a fixed set of values.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NotificationFieldOption)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
}

/// What kind of value a field takes.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
#[schema(as = NotificationFieldKind)]
pub enum FieldKind {
    /// One line of text.
    Text,
    /// Text of several lines: a template.
    TextArea,
    /// One line that is an address of a web page.
    Url,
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
    /// Any number of the listed values.
    MultiSelect {
        options: Vec<FieldOption>,
    },
    /// A path on the machine Mediarr runs on.
    Path,
    /// A list of short texts, typed one after the other.
    TextList,
    /// A list of devices of an account, offered by the `options_action` of the field.
    Devices,
    /// Pairs of a name and a value, for example the headers of a request.
    KeyValueList,
    /// A button that starts signing in to an account at the service through the field's
    /// `action`; the answer of the action says where to go and what to poll for.
    OAuth,
}

/// One setting of a target, as the interface should offer it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NotificationField)]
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
    /// Never shown: the target keeps it itself (a token it was given).
    pub hidden: bool,
    /// Must not be left empty.
    pub required: bool,
    /// Shown in the empty control as an example.
    #[schema(required = true)]
    pub placeholder: Option<String>,
    /// Where to read about the setting.
    #[schema(required = true)]
    pub help_link: Option<String>,
    /// For a select that is filled by asking the target (the name of its action), or for
    /// the button of an [`FieldKind::OAuth`] field.
    #[schema(required = true)]
    pub action: Option<String>,
    /// Holds a secret although it is not a password field; see [`Field::secret`].
    #[serde(skip)]
    secret: bool,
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
            help_link: None,
            action: None,
            secret: false,
        }
    }

    pub fn text(key: &str, label: &str, help: &str) -> Self {
        Self::of(key, label, help, FieldKind::Text, "".into())
    }

    pub fn text_area(key: &str, label: &str, help: &str) -> Self {
        Self::of(key, label, help, FieldKind::TextArea, "".into())
    }

    pub fn url(key: &str, label: &str, help: &str) -> Self {
        Self::of(key, label, help, FieldKind::Url, "".into())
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
        Self::of(key, label, help, FieldKind::Select { options: options_of(options) }, default.into())
    }

    pub fn multi_select(
        key: &str,
        label: &str,
        help: &str,
        options: &[(&str, &str)],
        default: &[&str],
    ) -> Self {
        Self::of(
            key,
            label,
            help,
            FieldKind::MultiSelect { options: options_of(options) },
            default.iter().map(|s| Value::from(*s)).collect(),
        )
    }

    pub fn text_list(key: &str, label: &str, help: &str) -> Self {
        Self::of(key, label, help, FieldKind::TextList, json!([]))
    }

    pub fn devices(key: &str, label: &str, help: &str, action: &str) -> Self {
        let mut field = Self::of(key, label, help, FieldKind::Devices, json!([]));
        field.action = Some(action.into());
        field
    }

    pub fn key_values(key: &str, label: &str, help: &str) -> Self {
        Self::of(key, label, help, FieldKind::KeyValueList, json!([]))
    }

    pub fn oauth(key: &str, label: &str, action: &str) -> Self {
        let mut field = Self::of(key, label, "", FieldKind::OAuth, "".into());
        field.action = Some(action.into());
        field
    }

    pub fn default_value(mut self, value: impl Into<Value>) -> Self {
        self.default = value.into();
        self
    }

    pub fn advanced(mut self) -> Self {
        self.advanced = true;
        self
    }

    pub fn hidden(mut self) -> Self {
        self.hidden = true;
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

    pub fn link(mut self, url: &str) -> Self {
        self.help_link = Some(url.into());
        self
    }

    /// A select whose choices come from asking the target.
    pub fn options_from(mut self, action: &str) -> Self {
        self.action = Some(action.into());
        self
    }

    /// Keeps a field that is not a password from being given out. A text area is hidden
    /// whole. Of an address of a webhook, everything after the host; of a key-value list,
    /// the values; a text holds service addresses separated by commas or spaces, of which
    /// everything after the scheme is hidden.
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    pub(crate) fn is_secret(&self) -> bool {
        self.secret || matches!(self.kind, FieldKind::Password)
    }

    /// What a secret `value` is given out as.
    fn shown(&self, value: &Value) -> Value {
        match (&self.kind, value) {
            (FieldKind::Url, Value::String(address)) => shown_url(address).into(),
            (FieldKind::Text, Value::String(list)) => shown_addresses(list).into(),
            (FieldKind::KeyValueList, Value::Array(items)) => items
                .iter()
                .map(|item| {
                    let mut item = item.clone();
                    if item["value"].as_str().is_some_and(|v| !v.is_empty()) {
                        item["value"] = MASK.into();
                    }
                    item
                })
                .collect(),
            (_, Value::String(text)) if !text.is_empty() => MASK.into(),
            _ => value.clone(),
        }
    }

    /// `given` for a secret field, with each part that was sent back as it was given out
    /// taken from `stored`. The error says what has to be typed again.
    pub(crate) fn restored(
        &self,
        given: Value,
        stored: Option<&Value>,
    ) -> std::result::Result<Value, String> {
        match &self.kind {
            FieldKind::KeyValueList => restored_pairs(given, stored),
            FieldKind::Url | FieldKind::Text => {
                let Some(text) = given.as_str().filter(|t| t.contains(MASK)) else { return Ok(given) };
                let stored = stored.and_then(Value::as_str).unwrap_or_default();
                if self.kind == FieldKind::Text {
                    restored_addresses(text, stored).map(Value::from)
                } else if text == shown_url(stored) {
                    Ok(stored.into())
                } else {
                    Err(format!("must be typed in full: {MASK} stands only for the saved address"))
                }
            }
            _ if given.as_str() == Some(MASK) => Ok(stored.cloned().unwrap_or_else(|| "".into())),
            // Text typed around the mark in a box of several lines is not part of the secret.
            FieldKind::TextArea => {
                Ok(given.as_str().map(|text| Value::from(text.replace(MASK, ""))).unwrap_or(given))
            }
            _ => Ok(given),
        }
    }

    fn check(&self, value: &Value) -> std::result::Result<(), String> {
        let fits = match (&self.kind, value) {
            (
                FieldKind::Text | FieldKind::Password | FieldKind::Path | FieldKind::OAuth,
                Value::String(text),
            ) => !text.contains(['\n', '\r']) && text.chars().count() <= 2000,
            (FieldKind::TextArea, Value::String(text)) => text.chars().count() <= 20000,
            (FieldKind::Url, Value::String(text)) => text.trim().is_empty() || valid_url(text),
            (FieldKind::Number { min, max }, Value::Number(n)) => {
                n.as_i64().is_some_and(|n| (*min..=*max).contains(&n))
            }
            (FieldKind::Checkbox, Value::Bool(_)) => true,
            (FieldKind::Select { options }, Value::String(text)) => {
                self.action.is_some() || options.iter().any(|o| o.value == *text)
            }
            (FieldKind::MultiSelect { options }, Value::Array(items)) => {
                items.iter().all(|i| i.as_str().is_some_and(|s| options.iter().any(|o| o.value == s)))
            }
            (FieldKind::TextList | FieldKind::Devices, Value::Array(items)) => {
                items.iter().all(|item| item.as_str().is_some_and(|s| !s.contains(['\n', '\r'])))
            }
            (FieldKind::KeyValueList, Value::Array(items)) => items.iter().all(|item| {
                item.get("key").and_then(Value::as_str).is_some_and(|k| !k.contains(['\n', '\r', ':']))
                    && item.get("value").and_then(Value::as_str).is_some_and(|v| !v.contains(['\n', '\r']))
            }),
            _ => false,
        };
        if !fits {
            return Err(match &self.kind {
                FieldKind::Text | FieldKind::Password | FieldKind::Path | FieldKind::OAuth => {
                    "must be one line of text".into()
                }
                FieldKind::TextArea => "must be at most 20000 characters".into(),
                FieldKind::Url => "must be a web address starting with http:// or https://".into(),
                FieldKind::Number { min, max } => format!("must be a whole number from {min} to {max}"),
                FieldKind::Checkbox => "must be true or false".into(),
                FieldKind::Select { options } => format!(
                    "must be one of: {}",
                    options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>().join(", ")
                ),
                FieldKind::MultiSelect { .. } => "must be a list of the offered choices".into(),
                FieldKind::TextList | FieldKind::Devices => "must be a list of texts".into(),
                FieldKind::KeyValueList => "must be a list of names with values".into(),
            });
        }
        if self.required && value.as_str().is_some_and(|text| text.trim().is_empty()) {
            return Err("must not be empty".into());
        }
        if self.required && value.as_array().is_some_and(Vec::is_empty) {
            return Err("must not be empty".into());
        }
        Ok(())
    }
}

fn options_of(options: &[(&str, &str)]) -> Vec<FieldOption> {
    options
        .iter()
        .map(|(value, label)| FieldOption { value: (*value).into(), label: (*label).into() })
        .collect()
}

/// An address as it is given out: with nothing after the host where there is something
/// there, be it a name and password, a path or a query.
fn shown_url(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let Ok(url) = url::Url::parse(text.trim()) else { return MASK.into() };
    let Some(host) = url.host_str() else { return MASK.into() };
    let bare = url.username().is_empty()
        && url.password().is_none()
        && url.path().len() <= 1
        && url.query().is_none()
        && url.fragment().is_none();
    if bare {
        return text.to_string();
    }
    let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
    format!("{}://{host}{port}/{MASK}", url.scheme())
}

/// The service addresses of a list separated by commas, spaces or lines.
pub(crate) fn addresses(text: &str) -> impl Iterator<Item = &str> {
    text.split([',', ' ', '\n', '\r', '\t']).map(str::trim).filter(|a| !a.is_empty())
}

/// Each address of a list with what it is given out as: its scheme alone, since the host of
/// a service address is as often as not a token. Addresses that would look alike are
/// numbered.
fn hidden_addresses(text: &str) -> Vec<(String, &str)> {
    let mut out: Vec<(String, &str)> = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for address in addresses(text) {
        let shown = match address.split_once("://") {
            Some((_, "")) => address.to_string(),
            Some((scheme, _)) => format!("{scheme}://{MASK}"),
            None => MASK.to_string(),
        };
        let count = seen.entry(shown.clone()).or_default();
        *count += 1;
        let shown = if *count > 1 { format!("{shown}#{count}") } else { shown };
        out.push((shown, address));
    }
    out
}

fn shown_addresses(text: &str) -> String {
    let hidden = hidden_addresses(text);
    if hidden.iter().all(|(shown, address)| shown == address) {
        return text.to_string();
    }
    hidden.into_iter().map(|(shown, _)| shown).collect::<Vec<_>>().join(", ")
}

/// The list that was sent back, with the saved address wherever one is still as it was
/// given out.
fn restored_addresses(given: &str, stored: &str) -> std::result::Result<String, String> {
    if given == shown_addresses(stored) {
        return Ok(stored.to_string());
    }
    let saved = hidden_addresses(stored);
    let restored: std::result::Result<Vec<&str>, String> = addresses(given)
        .map(|address| {
            if !address.contains(MASK) {
                return Ok(address);
            }
            saved.iter().find(|(shown, _)| shown == address).map(|(_, saved)| *saved).ok_or_else(|| {
                format!("has an address that must be typed in full: {MASK} stands only for a saved one")
            })
        })
        .collect();
    Ok(restored?.join(", "))
}

/// The pairs that were sent back, each hidden value taken from the saved pair of its name.
fn restored_pairs(given: Value, stored: Option<&Value>) -> std::result::Result<Value, String> {
    let Value::Array(mut items) = given else { return Ok(given) };
    let name = |item: &Value| item["key"].as_str().unwrap_or_default().to_ascii_lowercase();
    let saved: &[Value] = stored.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let names: Vec<String> = items.iter().map(name).collect();
    for (at, item) in items.iter_mut().enumerate() {
        if !item["value"].as_str().is_some_and(|v| v.contains(MASK)) {
            continue;
        }
        let key = &names[at];
        let same: Vec<&Value> = saved.iter().filter(|s| name(s) == *key).collect();
        // Of several pairs of one name, which is which is only clear while all are there.
        let clear = same.len() == 1 || same.len() == names.iter().filter(|n| *n == key).count();
        let before = same.get(names[..at].iter().filter(|n| *n == key).count()).filter(|_| clear);
        match before {
            Some(before) if item["value"].as_str() == Some(MASK) => item["value"] = before["value"].clone(),
            _ => {
                return Err(format!(
                    "needs the value of {} typed again",
                    item["key"].as_str().unwrap_or_default()
                ));
            }
        }
    }
    Ok(Value::Array(items))
}

/// Whether `text` is an `http` or `https` address with a host.
pub fn valid_url(text: &str) -> bool {
    url::Url::parse(text.trim())
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

/// Why settings were not accepted: by field key, what is wrong with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Problems(pub BTreeMap<String, String>);

impl Problems {
    pub fn add(&mut self, key: &str, message: &str) {
        self.0.entry(key.to_string()).or_insert_with(|| message.to_string());
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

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
            problems.add("settings", "must be an object");
            return Err(problems);
        }
    };
    let mut problems = Problems::default();
    for key in given.keys() {
        if !fields.iter().any(|f| f.key == *key) {
            problems.add(key, "is not a setting of this target");
        }
    }
    let mut out = Map::new();
    for field in fields {
        let before = stored.and_then(|s| s.get(&field.key));
        let value = match given.get(&field.key) {
            None | Some(Value::Null) => before.cloned().unwrap_or_else(|| field.default.clone()),
            Some(value) if field.is_secret() => {
                field.restored(value.clone(), before).unwrap_or_else(|problem| {
                    problems.add(&field.key, &problem);
                    value.clone()
                })
            }
            Some(value) => value.clone(),
        };
        if let Err(problem) = field.check(&value) {
            problems.add(&field.key, &problem);
        }
        out.insert(field.key.clone(), value);
    }
    if problems.is_empty() { Ok(Value::Object(out)) } else { Err(problems) }
}

/// The settings as they are given out: every secret that is set hidden behind [`MASK`].
pub fn masked(fields: &[Field], settings: &Value) -> Value {
    let mut out = settings.clone();
    let Some(map) = out.as_object_mut() else { return out };
    for field in fields.iter().filter(|f| f.is_secret()) {
        if let Some(value) = map.get_mut(&field.key) {
            *value = field.shown(value);
        }
    }
    out
}

/// Reads complete settings into a target's own settings type.
pub fn read<T: DeserializeOwned>(settings: &Value) -> crate::Result<T> {
    serde_json::from_value(settings.clone())
        .map_err(|error| crate::Error::Invalid(format!("the settings do not fit this target: {error}")))
}

/// One pair of a key-value list.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pair {
    pub key: String,
    pub value: String,
}

/// Settings that were made complete by [`complete`], read by key.
#[derive(Debug, Clone)]
pub struct Cfg(pub Value);

impl Cfg {
    pub fn str(&self, key: &str) -> &str {
        self.0.get(key).and_then(Value::as_str).unwrap_or("")
    }

    pub fn text(&self, key: &str) -> String {
        self.str(key).trim().to_string()
    }

    pub fn int(&self, key: &str) -> i64 {
        self.0.get(key).and_then(Value::as_i64).unwrap_or(0)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        self.0
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default()
    }

    pub fn pairs(&self, key: &str) -> Vec<Pair> {
        self.0
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        Some(Pair {
                            key: item.get("key")?.as_str()?.to_string(),
                            value: item.get("value")?.as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Whether `text` is a plain email address.
pub fn valid_email(text: &str) -> bool {
    let text = text.trim();
    match text.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !text.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | ','))
                && !domain.contains('@')
        }
        None => false,
    }
}

/// Whether `text` can be put in front of a path as a host: no scheme, no path.
pub fn valid_host(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && !text.contains(['/', '\\', ' ', '@', '?', '#']) && !text.contains("://")
}

/// Whether `text` is empty or a path that starts with `/` and does not end with one.
pub fn valid_url_base(text: &str) -> bool {
    let text = text.trim();
    text.is_empty() || (text.starts_with('/') && !text.ends_with('/') && !text.contains(['?', '#', ' ']))
}
