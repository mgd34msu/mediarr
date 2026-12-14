//! The settings of a metadata writer, described so that the interface can build its form
//! without knowing the writer, and checked against that description when they are saved.

use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

/// One choice of a field that takes one of a fixed set of values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MetadataFieldOption)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
}

/// What kind of value a field takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
#[schema(as = MetadataFieldKind)]
pub enum FieldKind {
    Checkbox,
    /// One of the listed values.
    Select {
        options: Vec<FieldOption>,
    },
}

/// What a setting is about, as upstream groups them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MetadataFieldSection)]
pub enum Section {
    /// Files that describe the title.
    Metadata,
    /// Pictures.
    Image,
}

/// One setting of a metadata writer, as the interface should offer it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MetadataConsumerField)]
pub struct Field {
    /// Name of the property in the settings object.
    pub key: String,
    pub label: String,
    /// A sentence for whoever fills it in.
    pub help: String,
    #[schema(inline)]
    pub kind: FieldKind,
    pub default: Value,
    pub section: Section,
    /// Shown only to those who ask for every setting.
    pub advanced: bool,
}

impl Field {
    pub fn checkbox(key: &str, label: &str, help: &str, section: Section, default: bool) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            help: help.into(),
            kind: FieldKind::Checkbox,
            default: default.into(),
            section,
            advanced: false,
        }
    }

    pub fn select(key: &str, label: &str, help: &str, options: Vec<FieldOption>, default: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            help: help.into(),
            kind: FieldKind::Select { options },
            default: default.into(),
            section: Section::Metadata,
            advanced: false,
        }
    }

    pub fn advanced(mut self) -> Self {
        self.advanced = true;
        self
    }
}

/// The settings every field's default makes.
pub fn defaults(fields: &[Field]) -> Value {
    Value::Object(fields.iter().map(|f| (f.key.clone(), f.default.clone())).collect())
}

/// Settings made complete and checked: every field is there (its default where it was left
/// out), each value is one its field takes, and nothing else is in it. The error says what is
/// wrong, by field.
pub fn complete(fields: &[Field], given: &Value, stored: Option<&Value>) -> Result<Value, String> {
    let empty = Map::new();
    let given = match given {
        Value::Null => &empty,
        Value::Object(map) => map,
        _ => return Err("the settings must be an object".into()),
    };
    if let Some(unknown) = given.keys().find(|key| !fields.iter().any(|f| f.key == **key)) {
        return Err(format!("{unknown} is not a setting of this writer"));
    }
    let mut out = Map::new();
    for field in fields {
        let value = match given.get(&field.key) {
            None | Some(Value::Null) => {
                stored.and_then(|s| s.get(&field.key)).cloned().unwrap_or_else(|| field.default.clone())
            }
            Some(value) => value.clone(),
        };
        let fits = match (&field.kind, &value) {
            (FieldKind::Checkbox, Value::Bool(_)) => true,
            (FieldKind::Select { options }, Value::String(text)) => options.iter().any(|o| o.value == *text),
            _ => false,
        };
        if !fits {
            return Err(match &field.kind {
                FieldKind::Checkbox => format!("{} must be true or false", field.key),
                FieldKind::Select { options } => format!(
                    "{} must be one of: {}",
                    field.key,
                    options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>().join(", ")
                ),
            });
        }
        out.insert(field.key.clone(), value);
    }
    Ok(Value::Object(out))
}
