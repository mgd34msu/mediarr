//! JSON responses as the definitions expect them: paths in the form Json.NET's `SelectToken`
//! reads, the `:has()`, `:not()` and `:contains()` filters of the engine, and values written
//! out the way Json.NET writes them (`True`, `1`, and dates as `MM/dd/yyyy HH:mm:ss`, which
//! definitions rely on when they parse dates).

use std::sync::LazyLock;

use chrono::{FixedOffset, NaiveDateTime, Utc};
use regex::Regex;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
enum Step {
    Root,
    Name(String),
    Index(i64),
    All,
    Deep(String),
}

fn parse_path(path: &str) -> Result<Vec<Step>, String> {
    let chars: Vec<char> = path.chars().collect();
    let mut steps = Vec::new();
    let mut i = 0;
    let name_end = |i: usize| -> usize {
        let mut j = i;
        while j < chars.len() && chars[j] != '.' && chars[j] != '[' {
            j += 1;
        }
        j
    };
    if chars.first() == Some(&'$') {
        steps.push(Step::Root);
        i = 1;
    }
    let mut first = true;
    while i < chars.len() {
        match chars[i] {
            '.' if chars.get(i + 1) == Some(&'.') => {
                let end = name_end(i + 2);
                steps.push(Step::Deep(chars[i + 2..end].iter().collect()));
                i = end;
            }
            '.' => {
                let end = name_end(i + 1);
                let name: String = chars[i + 1..end].iter().collect();
                if name == "*" {
                    steps.push(Step::All);
                } else if !name.is_empty() {
                    steps.push(Step::Name(name));
                }
                i = end;
            }
            '[' => {
                let close = chars[i..].iter().position(|c| *c == ']').map(|p| i + p).ok_or("unclosed [")?;
                let inner: String = chars[i + 1..close].iter().collect();
                let inner = inner.trim();
                if inner == "*" {
                    steps.push(Step::All);
                } else if let Some(quoted) = inner
                    .strip_prefix('\'')
                    .and_then(|s| s.strip_suffix('\''))
                    .or_else(|| inner.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
                {
                    steps.push(Step::Name(quoted.to_string()));
                } else {
                    steps.push(Step::Index(inner.parse().map_err(|_| format!("bad index [{inner}]"))?));
                }
                i = close + 1;
            }
            _ if first => {
                let end = name_end(i);
                steps.push(Step::Name(chars[i..end].iter().collect()));
                i = end;
            }
            c => return Err(format!("unexpected {c:?} in path {path:?}")),
        }
        first = false;
    }
    Ok(steps)
}

fn deep<'a>(v: &'a Value, name: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                if k == name {
                    out.push(child);
                }
                deep(child, name, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                deep(child, name, out);
            }
        }
        _ => {}
    }
}

/// `SelectToken`: the first token the path leads to. An empty path is the token itself.
pub fn select<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let steps = parse_path(path.trim()).ok()?;
    let mut current: Vec<&Value> = vec![root];
    for step in &steps {
        let mut next = Vec::new();
        for v in current {
            match step {
                Step::Root => next.push(root),
                Step::Name(n) => {
                    if let Some(c) = v.as_object().and_then(|m| m.get(n)) {
                        next.push(c);
                    }
                }
                Step::Index(i) => {
                    if let Some(items) = v.as_array() {
                        let at = if *i < 0 { items.len() as i64 + i } else { *i };
                        if let Some(c) = usize::try_from(at).ok().and_then(|at| items.get(at)) {
                            next.push(c);
                        }
                    }
                }
                Step::All => match v {
                    Value::Array(items) => next.extend(items.iter()),
                    Value::Object(map) => next.extend(map.values()),
                    _ => {}
                },
                Step::Deep(n) => deep(v, n, &mut next),
            }
        }
        current = next;
    }
    current.into_iter().next()
}

static FILTER: LazyLock<Regex> = LazyLock::new(|| {
    // `\:(?<filter>.+?)\((?<key>.+?)\)(?=:|\z)`, with the look-ahead checked by hand.
    Regex::new(r":([^(]+?)\(").unwrap_or_else(|e| panic!("{e}"))
});

/// The filters of a selector: `(name, key)` in order, as the engine's pattern finds them.
fn filters(selector: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(m) = FILTER.find_at(selector, from) {
        let name = selector[m.start() + 1..m.end() - 1].to_string();
        // The shortest key whose `)` is followed by `:` or the end.
        let rest = &selector[m.end()..];
        let mut found = None;
        for (i, c) in rest.char_indices() {
            if c == ')' && i > 0 {
                let after = &rest[i + 1..];
                if after.is_empty() || after.starts_with(':') {
                    found = Some(i);
                    break;
                }
            }
        }
        match found {
            Some(i) => {
                out.push((name, rest[..i].to_string()));
                from = m.end() + i + 1;
            }
            None => from = m.start() + 1,
        }
        if from >= selector.len() {
            break;
        }
    }
    out
}

/// The path of a field selector when the value passes its filters, as the engine's
/// `JsonParseFieldSelector` decides.
pub fn field_path(obj: &Value, selector: &str) -> Option<String> {
    let path = selector.split(':').next().unwrap_or("");
    let target = if path.trim().is_empty() { obj } else { select(obj, path)? };
    for (filter, key) in filters(selector) {
        let nested = !filters(&key).is_empty();
        match filter.as_str() {
            "has" => {
                let ok =
                    if nested { field_path(target, &key).is_some() } else { select(target, &key).is_some() };
                if !ok {
                    return None;
                }
            }
            "not" => {
                let present =
                    if nested { field_path(target, &key).is_some() } else { select(target, &key).is_some() };
                if present {
                    return None;
                }
            }
            "contains" => {
                if !to_display(target).contains(&key) {
                    return None;
                }
            }
            _ => continue,
        }
    }
    Some(path.to_string())
}

/// The rows a rows selector picks: the array at its path, without the rows its filters reject.
pub fn rows<'a>(root: &'a Value, selector: &str) -> Option<Vec<&'a Value>> {
    let path = selector.split(':').next().unwrap_or("");
    let filters = &selector[path.len()..];
    let found = if path.trim().is_empty() { Some(root) } else { select(root, path) };
    let items = found?.as_array()?;
    let mut out = Vec::new();
    for item in items {
        if !item.is_object() {
            return None;
        }
        if field_path(item, filters).is_some() {
            out.push(item);
        }
    }
    Some(out)
}

/// An ISO 8601 date and time, as Json.NET turns such strings into dates when it reads them.
fn as_date(s: &str) -> Option<NaiveDateTime> {
    static ISO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.(\d+))?(Z|[+-]\d{2}(?::?\d{2})?)?$")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    let caps = ISO.captures(s)?;
    let naive = NaiveDateTime::parse_from_str(
        &format!("{}-{}-{}T{}:{}:{}", &caps[1], &caps[2], &caps[3], &caps[4], &caps[5], &caps[6]),
        "%Y-%m-%dT%H:%M:%S",
    )
    .ok()?;
    match caps.get(8).map(|m| m.as_str()) {
        None | Some("Z") => Some(naive),
        Some(zone) => {
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let digits: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
            let hours: i32 = digits.get(..2)?.parse().ok()?;
            let minutes: i32 = digits.get(2..4).map_or(Ok(0), str::parse).ok()?;
            let offset = FixedOffset::east_opt(sign * (hours * 3600 + minutes * 60))?;
            let local = naive.and_local_timezone(offset).single()?;
            // Json.NET turns times with an offset into the server's time, which is UTC here.
            Some(local.with_timezone(&Utc).naive_utc())
        }
    }
}

fn number(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let f = n.as_f64().unwrap_or(0.0);
    if f.fract() == 0.0 && f.abs() < 1e15 { format!("{}", f as i64) } else { format!("{f}") }
}

fn string_value(s: &str) -> String {
    match as_date(s) {
        Some(d) => d.format("%m/%d/%Y %H:%M:%S").to_string(),
        None => s.to_string(),
    }
}

/// `Value<string>()`: a scalar as text; a null as nothing. Objects and arrays have no value.
pub fn scalar(v: &Value) -> Result<Option<String>, String> {
    Ok(match v {
        Value::Null => None,
        Value::Bool(b) => Some(if *b { "True" } else { "False" }.to_string()),
        Value::Number(n) => Some(number(n)),
        Value::String(s) => Some(string_value(s)),
        Value::Array(_) | Value::Object(_) => return Err("the selected value is not a single value".into()),
    })
}

/// `ToString()` of a token: scalars as text, objects and arrays as indented JSON.
pub fn to_display(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Array(_) | Value::Object(_) => serde_json::to_string_pretty(v).unwrap_or_default(),
        other => scalar(other).ok().flatten().unwrap_or_default(),
    }
}

/// A selected value as the engine reads it: arrays joined with `,`.
pub fn value_text(v: &Value) -> Result<Option<String>, String> {
    match v {
        Value::Array(items) => Ok(Some(items.iter().map(to_display).collect::<Vec<_>>().join(","))),
        other => scalar(other),
    }
}
