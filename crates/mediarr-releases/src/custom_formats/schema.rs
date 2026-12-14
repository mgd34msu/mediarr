//! What the editor of custom formats offers: each implementation of a condition the kind
//! has, with its fields and their choices, as upstream's `FieldDefinition`s describe them.

use serde::Serialize;
use utoipa::ToSchema;

use super::model::{ConditionKind, RELEASE_TYPES, indexer_flags};
use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::quality::{self, Modifier, QualitySource};

/// One implementation of a condition, with its fields.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CustomFormatConditionSchema)]
pub struct ConditionSchema {
    /// Upstream's name, as conditions are stored and exported with.
    pub implementation: String,
    pub label: String,
    pub fields: Vec<ConditionFieldSchema>,
}

/// How a field is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CustomFormatFieldType)]
pub enum ConditionFieldType {
    Text,
    Regex,
    Number,
    Select,
    Checkbox,
}

/// One field of a condition.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CustomFormatConditionField)]
pub struct ConditionFieldSchema {
    /// The key of the field in the condition's `fields`.
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: ConditionFieldType,
    #[schema(required = true)]
    pub unit: Option<String>,
    #[schema(required = true)]
    pub help_text: Option<String>,
    /// The choices of a select field.
    pub options: Vec<ConditionOption>,
}

/// One choice of a select field.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CustomFormatConditionOption)]
pub struct ConditionOption {
    pub value: i32,
    pub name: String,
    /// A divider follows this choice in the list.
    pub divider_after: bool,
}

fn option(value: i32, name: &str) -> ConditionOption {
    ConditionOption { value, name: name.to_string(), divider_after: false }
}

fn field(name: &str, label: &str, field_type: ConditionFieldType) -> ConditionFieldSchema {
    ConditionFieldSchema {
        name: name.to_string(),
        label: label.to_string(),
        field_type,
        unit: None,
        help_text: None,
        options: Vec::new(),
    }
}

fn select(label: &str, options: Vec<ConditionOption>) -> ConditionFieldSchema {
    ConditionFieldSchema { options, ..field("value", label, ConditionFieldType::Select) }
}

/// The languages a condition can name, as upstream's `LanguageFieldConverter` lists them:
/// Any, Original and Unknown first, then the rest by name.
fn language_options() -> Vec<ConditionOption> {
    let mut all = Language::all();
    all.sort_by(|a, b| (a.id > 0).cmp(&(b.id > 0)).then_with(|| a.name().cmp(b.name())));
    all.into_iter()
        .map(|l| ConditionOption {
            value: l.id,
            name: l.name().to_string(),
            divider_after: l == Language::UNKNOWN,
        })
        .collect()
}

fn regex_field() -> ConditionFieldSchema {
    ConditionFieldSchema {
        help_text: Some("Custom format regular expressions are case insensitive".into()),
        ..field("value", "Regular Expression", ConditionFieldType::Regex)
    }
}

fn fields(condition: ConditionKind, kind: ReleaseKind) -> Vec<ConditionFieldSchema> {
    match condition {
        ConditionKind::ReleaseTitle | ConditionKind::Edition | ConditionKind::ReleaseGroup => {
            vec![regex_field()]
        }
        ConditionKind::Language => vec![
            select("Language", language_options()),
            ConditionFieldSchema {
                help_text: Some("Matches if any language other than the selected language is present".into()),
                ..field("exceptLanguage", "Except Language", ConditionFieldType::Checkbox)
            },
        ],
        ConditionKind::IndexerFlag => vec![select(
            "Flag",
            indexer_flags(kind).into_iter().map(|(bit, name)| option(bit, name)).collect(),
        )],
        ConditionKind::Source => vec![select(
            "Source",
            QualitySource::for_kind(kind)
                .into_iter()
                .map(|s| option(s.upstream_id(kind), s.label()))
                .collect(),
        )],
        ConditionKind::Resolution => {
            let mut options = vec![option(0, "Unknown")];
            options.extend(quality::resolutions().into_iter().map(|(r, name)| option(r, name)));
            vec![select("Resolution", options)]
        }
        ConditionKind::QualityModifier => {
            vec![select(
                "Quality Modifier",
                Modifier::ALL.iter().map(|m| option(m.upstream_id(), m.label())).collect(),
            )]
        }
        ConditionKind::Size => vec![
            ConditionFieldSchema {
                unit: Some("GB".into()),
                help_text: Some("Release must be greater than this size".into()),
                ..field("min", "Minimum Size", ConditionFieldType::Number)
            },
            ConditionFieldSchema {
                unit: Some("GB".into()),
                help_text: Some("Release must be less than or equal to this size".into()),
                ..field("max", "Maximum Size", ConditionFieldType::Number)
            },
        ],
        ConditionKind::Year => vec![
            field("min", "Minimum Year", ConditionFieldType::Number),
            field("max", "Maximum Year", ConditionFieldType::Number),
        ],
        ConditionKind::ReleaseType => {
            vec![select("Release Type", RELEASE_TYPES.iter().map(|(id, name)| option(*id, name)).collect())]
        }
    }
}

/// The implementations of conditions the kind offers, in upstream's order.
pub fn condition_schema(kind: ReleaseKind) -> Vec<ConditionSchema> {
    ConditionKind::for_kind(kind)
        .into_iter()
        .map(|c| ConditionSchema {
            implementation: c.implementation().to_string(),
            label: c.label().to_string(),
            fields: fields(c, kind),
        })
        .collect()
}
