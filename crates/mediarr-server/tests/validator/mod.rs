//! Checks a JSON value against a schema of an OpenAPI 3.1 document, for the keywords the
//! API's description uses.
//!
//! A keyword this checker does not know is an error rather than something to skip: nothing
//! in a schema goes unchecked without the test saying so.
//!
//! There are two readings of a schema. What the server writes is held to the strict one
//! ([`problems`]), which is used to find what the description leaves out: a property the
//! schema does not list is an error unless the schema says other properties may come
//! (`additionalProperties`). What the server reads is held to JSON Schema's own reading
//! ([`accepts`]), where a property the schema does not list is fine unless the schema rules
//! others out, because that is what the description promises a caller.

use std::collections::BTreeSet;

use serde_json::Value;

/// Keywords that describe a value without constraining it.
const ANNOTATIONS: [&str; 7] =
    ["description", "title", "default", "example", "examples", "deprecated", "readOnly"];

/// Every way `value` does not fit `schema`, read strictly; empty when it fits. `document` is
/// where `$ref`s are looked up.
pub fn problems(document: &Value, schema: &Value, value: &Value) -> Vec<String> {
    let mut found = Vec::new();
    Checker { document, strict: true }.check(schema, value, "$", None, &mut found);
    found
}

pub fn fits(document: &Value, schema: &Value, value: &Value) -> bool {
    problems(document, schema, value).is_empty()
}

/// Whether `schema`, read as JSON Schema reads it, allows `value`.
pub fn accepts(document: &Value, schema: &Value, value: &Value) -> bool {
    let mut found = Vec::new();
    Checker { document, strict: false }.check(schema, value, "$", None, &mut found);
    found.is_empty()
}

/// The schema a `$ref` such as `#/components/schemas/Tag` names.
pub fn resolve<'a>(document: &'a Value, reference: &str) -> Option<&'a Value> {
    document.pointer(reference.strip_prefix('#')?)
}

struct Checker<'a> {
    document: &'a Value,
    /// Whether a property the schema does not mention is an error.
    strict: bool,
}

impl Checker<'_> {
    /// `siblings` is set while checking one branch of an `allOf`: the properties all branches
    /// describe together, any of which may be present.
    fn check(
        &self,
        schema: &Value,
        value: &Value,
        at: &str,
        siblings: Option<&BTreeSet<String>>,
        found: &mut Vec<String>,
    ) {
        let Some(schema) = schema.as_object() else {
            found.push(format!("{at}: the schema is not an object: {schema}"));
            return;
        };
        for (keyword, rule) in schema {
            match keyword.as_str() {
                "$ref" => match rule.as_str().and_then(|r| resolve(self.document, r)) {
                    Some(target) => self.check(target, value, at, siblings, found),
                    None => found.push(format!("{at}: {rule} leads nowhere")),
                },
                "type" => {
                    let allowed: Vec<&str> = match rule {
                        Value::String(one) => vec![one.as_str()],
                        Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
                        _ => Vec::new(),
                    };
                    if !allowed.iter().any(|name| is_type(name, value)) {
                        found.push(format!("{at}: expected {rule}, found {value}"));
                    }
                }
                "enum" => {
                    if !rule.as_array().is_some_and(|options| options.contains(value)) {
                        found.push(format!("{at}: {value} is not one of {rule}"));
                    }
                }
                "format" => self.format(rule, value, at, found),
                "minimum" => {
                    if compare(value, rule).is_some_and(|order| order.is_lt()) {
                        found.push(format!("{at}: {value} is below {rule}"));
                    }
                }
                "maximum" => {
                    if compare(value, rule).is_some_and(|order| order.is_gt()) {
                        found.push(format!("{at}: {value} is above {rule}"));
                    }
                }
                "required" => {
                    if let Some(object) = value.as_object() {
                        for name in rule.as_array().into_iter().flatten().filter_map(Value::as_str) {
                            if !object.contains_key(name) {
                                found.push(format!("{at}: the required property {name} is missing"));
                            }
                        }
                    }
                }
                "properties" => {
                    if let (Some(described), Some(object)) = (rule.as_object(), value.as_object()) {
                        for (name, property) in described {
                            if let Some(inner) = object.get(name) {
                                self.check(property, inner, &format!("{at}.{name}"), None, found);
                            }
                        }
                    }
                }
                "additionalProperties" | "propertyNames" | "allOf" => {} // below, with their context
                "items" => {
                    for (index, item) in value.as_array().into_iter().flatten().enumerate() {
                        self.check(rule, item, &format!("{at}[{index}]"), None, found);
                    }
                }
                "oneOf" | "anyOf" => {
                    let branches = rule.as_array().map(Vec::as_slice).unwrap_or_default();
                    let attempts: Vec<Vec<String>> = branches
                        .iter()
                        .map(|branch| {
                            let mut inner = Vec::new();
                            self.check(branch, value, at, siblings, &mut inner);
                            inner
                        })
                        .collect();
                    let fitting = attempts.iter().filter(|a| a.is_empty()).count();
                    let enough = if keyword == "oneOf" { fitting == 1 } else { fitting >= 1 };
                    if !enough {
                        found.push(format!(
                            "{at}: fits {fitting} of the {} alternatives of {keyword}: {attempts:?}",
                            branches.len()
                        ));
                    }
                }
                annotation if ANNOTATIONS.contains(&annotation) => {}
                unknown => found.push(format!("{at}: this checker does not know the keyword {unknown}")),
            }
        }

        if let Some(branches) = schema.get("allOf").and_then(Value::as_array) {
            let mut together: BTreeSet<String> = siblings.cloned().unwrap_or_default();
            let mut open = false;
            self.described(&Value::Object(schema.clone()), &mut together, &mut open);
            for branch in branches {
                self.check(branch, value, at, Some(&together), found);
            }
            if self.strict && !open {
                self.undescribed(value, &together, at, found);
            }
            return;
        }

        let Some(object) = value.as_object() else { return };
        if let Some(names) = schema.get("propertyNames") {
            for name in object.keys() {
                self.check(names, &Value::String(name.clone()), &format!("{at}.{name} (name)"), None, found);
            }
        }
        let own: BTreeSet<String> = schema
            .get("properties")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(k, _)| k.clone())
            .collect();
        match schema.get("additionalProperties") {
            Some(Value::Bool(true)) => {}
            Some(Value::Bool(false)) => self.undescribed(value, &own, at, found),
            Some(others) => {
                for (name, inner) in object.iter().filter(|(name, _)| !own.contains(*name)) {
                    self.check(others, inner, &format!("{at}.{name}"), None, found);
                }
            }
            // A schema that says nothing about objects at all says nothing about properties.
            None if self.strict
                && siblings.is_none()
                && (schema.contains_key("properties") || schema.contains_key("type")) =>
            {
                self.undescribed(value, &own, at, found);
            }
            None => {}
        }
    }

    fn undescribed(&self, value: &Value, described: &BTreeSet<String>, at: &str, found: &mut Vec<String>) {
        for name in value.as_object().into_iter().flatten().map(|(name, _)| name) {
            if !described.contains(name) {
                found.push(format!("{at}: the property {name} is not described"));
            }
        }
    }

    /// The properties a schema and everything it is composed of describe; `open` when any
    /// part lets further properties through.
    fn described(&self, schema: &Value, names: &mut BTreeSet<String>, open: &mut bool) {
        if let Some(target) =
            schema.get("$ref").and_then(Value::as_str).and_then(|r| resolve(self.document, r))
        {
            self.described(target, names, open);
        }
        names.extend(
            schema.get("properties").and_then(Value::as_object).into_iter().flatten().map(|(k, _)| k.clone()),
        );
        if schema.get("additionalProperties").is_some_and(|more| more != &Value::Bool(false)) {
            *open = true;
        }
        for branch in schema.get("allOf").and_then(Value::as_array).into_iter().flatten() {
            self.described(branch, names, open);
        }
    }

    fn format(&self, rule: &Value, value: &Value, at: &str, found: &mut Vec<String>) {
        let fits = match (rule.as_str(), value) {
            // A format speaks about one kind of value and lets the others through.
            (Some("date-time"), Value::String(text)) => chrono::DateTime::parse_from_rfc3339(text).is_ok(),
            (Some("int32"), Value::Number(number)) => {
                number.as_i64().is_some_and(|n| i32::try_from(n).is_ok())
            }
            (Some("int64"), Value::Number(number)) => number.is_i64() || number.is_u64(),
            // Bytes sent as they are, not as JSON: there is no value here to hold against it.
            (Some("binary"), Value::String(_)) => {
                found.push(format!("{at}: bytes cannot be checked as a JSON value"));
                return;
            }
            (Some("date-time" | "int32" | "int64" | "binary"), _) => true,
            _ => {
                found.push(format!("{at}: this checker does not know the format {rule}"));
                return;
            }
        };
        if !fits {
            found.push(format!("{at}: {value} is not a {rule}"));
        }
    }
}

/// How a number compares with a limit: exactly for whole numbers, however large, and as
/// fractions otherwise. `None` when either is not a number.
fn compare(value: &Value, limit: &Value) -> Option<std::cmp::Ordering> {
    let whole = |v: &Value| v.as_i64().map(i128::from).or_else(|| v.as_u64().map(i128::from));
    match (whole(value), whole(limit)) {
        (Some(value), Some(limit)) => Some(value.cmp(&limit)),
        _ => value.as_f64()?.partial_cmp(&limit.as_f64()?),
    }
}

fn is_type(name: &str, value: &Value) -> bool {
    match name {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "number" => value.is_number(),
        "integer" => value.is_i64() || value.is_u64() || value.as_f64().is_some_and(|f| f.fract() == 0.0),
        _ => false,
    }
}
