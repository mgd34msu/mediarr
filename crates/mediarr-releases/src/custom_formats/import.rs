//! Reading custom formats as upstream exports them (its API resource, with `fields` as a list
//! of `{ name, value }`) and as TRaSH guides publish them (`fields` as an object), and writing
//! them back in upstream's export shape.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;

use super::model::{
    Condition, ConditionKind, CustomFormat, LanguageField, NumberField, PatternField, RangeField,
    Specification, YearField,
};
use crate::kind::ReleaseKind;
use crate::language::Language;

/// A custom format read from an export, not stored yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CustomFormatDraft)]
pub struct CustomFormatDraft {
    pub name: String,
    #[serde(default)]
    pub include_custom_format_when_renaming: bool,
    pub specifications: Vec<Specification>,
}

/// Reads one format (an object) or several (an array) whose language numbers are Mediarr's,
/// which are Radarr's and Lidarr's. Keys Mediarr does not use, such as `id` or `trash_id`,
/// are ignored. The message names the format and condition at fault.
pub fn import_json(value: &Value) -> Result<Vec<CustomFormatDraft>, String> {
    match value {
        Value::Array(items) => items.iter().map(import_one).collect(),
        Value::Object(_) => Ok(vec![import_one(value)?]),
        _ => Err("expected a custom format object or an array of them".into()),
    }
}

/// Reads formats as the upstream application of the kind writes them: [`import_json`] with
/// the application's language numbers turned into Mediarr's.
pub fn import_json_for(value: &Value, kind: ReleaseKind) -> Result<Vec<CustomFormatDraft>, String> {
    let mut drafts = import_json(value)?;
    for draft in &mut drafts {
        for spec in &mut draft.specifications {
            if let Condition::Language(field) = &mut spec.condition {
                let language = Language::from_upstream_id(kind, field.value).ok_or_else(|| {
                    format!(
                        "{}: condition {}: {} is not a known language",
                        draft.name, spec.name, field.value
                    )
                })?;
                field.value = language.id;
            }
        }
    }
    Ok(drafts)
}

fn import_one(value: &Value) -> Result<CustomFormatDraft, String> {
    let Value::Object(obj) = value else {
        return Err("expected a custom format object".into());
    };
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or("a custom format has no name")?
        .to_string();
    let include = obj.get("includeCustomFormatWhenRenaming").map(as_bool).transpose()?.unwrap_or(false);
    let specs = match obj.get("specifications") {
        Some(Value::Array(items)) => items,
        Some(Value::Null) | None => return Err(format!("{name}: no conditions")),
        Some(_) => return Err(format!("{name}: specifications must be an array")),
    };
    let specifications = specs
        .iter()
        .map(|s| import_specification(s).map_err(|e| format!("{name}: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(CustomFormatDraft { name, include_custom_format_when_renaming: include, specifications })
}

fn as_bool(value: &Value) -> Result<bool, String> {
    match value {
        Value::Bool(b) => Ok(*b),
        Value::Null => Ok(false),
        Value::Number(n) => Ok(n.as_f64().is_some_and(|f| f != 0.0)),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Ok(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") || s.is_empty() => Ok(false),
        other => Err(format!("{other} is not true or false")),
    }
}

fn as_f64(value: &Value) -> Result<f64, String> {
    match value {
        Value::Number(n) => n.as_f64().ok_or_else(|| format!("{n} is not a number")),
        Value::String(s) => s.trim().parse::<f64>().map_err(|_| format!("{s:?} is not a number")),
        Value::Null => Ok(0.0),
        other => Err(format!("{other} is not a number")),
    }
}

fn as_i32(value: &Value) -> Result<i32, String> {
    let f = as_f64(value)?;
    if f.fract() != 0.0 || f < f64::from(i32::MIN) || f > f64::from(i32::MAX) {
        return Err(format!("{value} is not a whole number"));
    }
    Ok(f as i32)
}

fn as_text(value: &Value) -> Result<String, String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Null => Ok(String::new()),
        Value::Number(n) => Ok(n.to_string()),
        other => Err(format!("{other} is not text")),
    }
}

/// The fields of a condition by lower-cased name, from either shape.
fn fields(spec: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    match spec.get("fields") {
        Some(Value::Array(list)) => {
            for field in list {
                let Some(name) = field.get("name").and_then(Value::as_str) else {
                    return Err("a field has no name".into());
                };
                out.insert(name.to_ascii_lowercase(), field.get("value").cloned().unwrap_or(Value::Null));
            }
        }
        Some(Value::Object(map)) => {
            for (name, value) in map {
                out.insert(name.to_ascii_lowercase(), value.clone());
            }
        }
        Some(Value::Null) | None => {}
        Some(_) => return Err("fields must be a list or an object".into()),
    }
    Ok(out)
}

fn import_specification(value: &Value) -> Result<Specification, String> {
    let Value::Object(spec) = value else {
        return Err("a condition must be an object".into());
    };
    let name = spec.get("name").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let label = if name.is_empty() { "a condition".to_string() } else { format!("condition {name}") };
    let implementation = spec
        .get("implementation")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label} has no implementation"))?;
    let kind = ConditionKind::ALL
        .iter()
        .copied()
        .find(|k| k.implementation().eq_ignore_ascii_case(implementation))
        .ok_or_else(|| format!("{label}: {implementation} is not a condition Mediarr knows"))?;
    let fields = fields(spec).map_err(|e| format!("{label}: {e}"))?;
    let field = |key: &str| fields.get(key).cloned().unwrap_or(Value::Null);
    let err = |e: String| format!("{label}: {e}");
    let number = || as_i32(&field("value")).map(|value| NumberField { value }).map_err(err);
    let pattern = || as_text(&field("value")).map(|value| PatternField { value }).map_err(err);
    let condition = match kind {
        ConditionKind::ReleaseTitle => Condition::ReleaseTitle(pattern()?),
        ConditionKind::Edition => Condition::Edition(pattern()?),
        ConditionKind::ReleaseGroup => Condition::ReleaseGroup(pattern()?),
        ConditionKind::Language => Condition::Language(LanguageField {
            value: as_i32(&field("value")).map_err(err)?,
            except_language: as_bool(&field("exceptlanguage")).map_err(err)?,
        }),
        ConditionKind::IndexerFlag => Condition::IndexerFlag(number()?),
        ConditionKind::Source => Condition::Source(number()?),
        ConditionKind::Resolution => Condition::Resolution(number()?),
        ConditionKind::QualityModifier => Condition::QualityModifier(number()?),
        ConditionKind::ReleaseType => Condition::ReleaseType(number()?),
        ConditionKind::Size => Condition::Size(RangeField {
            min: as_f64(&field("min")).map_err(err)?,
            max: as_f64(&field("max")).map_err(err)?,
        }),
        ConditionKind::Year => Condition::Year(YearField {
            min: as_i32(&field("min")).map_err(err)?,
            max: as_i32(&field("max")).map_err(err)?,
        }),
    };
    Ok(Specification {
        name,
        negate: spec.get("negate").map(as_bool).transpose().map_err(err)?.unwrap_or(false),
        required: spec.get("required").map(as_bool).transpose().map_err(err)?.unwrap_or(false),
        condition,
    })
}

/// The fields of a condition in upstream's export shape: a list of `{ name, value }`.
fn export_fields(condition: &Condition) -> Value {
    let pair = |name: &str, value: Value| json!({ "name": name, "value": value });
    let list = match condition {
        Condition::ReleaseTitle(f) | Condition::Edition(f) | Condition::ReleaseGroup(f) => {
            vec![pair("value", json!(f.value))]
        }
        Condition::Language(f) => {
            vec![pair("value", json!(f.value)), pair("exceptLanguage", json!(f.except_language))]
        }
        Condition::IndexerFlag(f)
        | Condition::Source(f)
        | Condition::Resolution(f)
        | Condition::QualityModifier(f)
        | Condition::ReleaseType(f) => vec![pair("value", json!(f.value))],
        Condition::Size(f) => vec![pair("min", json!(f.min)), pair("max", json!(f.max))],
        Condition::Year(f) => vec![pair("min", json!(f.min)), pair("max", json!(f.max))],
    };
    Value::Array(list)
}

/// A format in the export shape of the upstream application of the kind, with its language
/// numbers, which [`import_json_for`] and that application both read.
pub fn export_json_for(format: &CustomFormat, kind: ReleaseKind) -> Value {
    let mut format = format.clone();
    for spec in &mut format.specifications {
        if let Condition::Language(field) = &mut spec.condition
            && let Some(language) = Language::find(field.value)
        {
            field.value = language.upstream_id(kind);
        }
    }
    export_json(&format)
}

/// A format in upstream's export shape with Mediarr's language numbers, which [`import_json`]
/// reads, and Radarr and Lidarr too.
pub fn export_json(format: &CustomFormat) -> Value {
    let specifications: Vec<Value> = format
        .specifications
        .iter()
        .map(|s| {
            json!({
                "name": s.name,
                "implementation": s.condition.kind().implementation(),
                "negate": s.negate,
                "required": s.required,
                "fields": export_fields(&s.condition),
            })
        })
        .collect();
    json!({
        "name": format.name,
        "includeCustomFormatWhenRenaming": format.include_custom_format_when_renaming,
        "specifications": specifications,
    })
}
