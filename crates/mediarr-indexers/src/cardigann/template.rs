//! The template language of Cardigann definitions: a small part of Go's `text/template`, with
//! exactly the behaviour of Prowlarr's `ApplyGoTemplateText`, including its quirks (the steps
//! run in a fixed order, each by pattern, and an `if` without an `else` is left as it is).

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

/// A template variable: text, nothing, or a list (categories).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Null,
    Text(String),
    List(Vec<String>),
}

impl Value {
    pub fn text(s: impl Into<String>) -> Self {
        Value::Text(s.into())
    }

    pub fn opt(s: Option<impl Into<String>>) -> Self {
        s.map_or(Value::Null, |s| Value::Text(s.into()))
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }

    /// Whether `if` takes its first branch for this value.
    fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Text(s) => !s.trim().is_empty(),
            Value::List(l) => !l.is_empty(),
        }
    }

    /// The value as `{{ .Name }}` writes it.
    fn render(&self) -> Option<String> {
        match self {
            Value::Null => None,
            Value::Text(s) => Some(s.clone()),
            // .NET writes the type name of a list; no definition prints a list this way.
            Value::List(l) => Some(l.join(",")),
        }
    }
}

/// The variables a template is filled from, by their full name (`.Config.sitelink`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Variables {
    values: HashMap<String, Value>,
}

impl Variables {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, name: &str, value: Value) {
        self.values.insert(name.to_string(), value);
    }

    pub fn set_text(&mut self, name: &str, value: impl Into<String>) {
        self.set(name, Value::Text(value.into()));
    }

    pub fn set_opt(&mut self, name: &str, value: Option<String>) {
        self.set(name, Value::opt(value));
    }

    pub fn get(&self, name: &str) -> &Value {
        static NULL: Value = Value::Null;
        self.values.get(name).unwrap_or(&NULL)
    }

    /// A variable that must exist, as the engine's dictionary lookups require upstream.
    pub fn lookup(&self, name: &str) -> Result<&Value, TemplateError> {
        self.values.get(name).ok_or_else(|| TemplateError(format!("unknown template variable {name}")))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.get(name).as_str()
    }

    pub fn list(&self, name: &str) -> Vec<String> {
        match self.get(name) {
            Value::List(l) => l.clone(),
            Value::Text(s) => vec![s.clone()],
            Value::Null => Vec::new(),
        }
    }
}

/// What is done to each value a template puts into its text (URL encoding, in paths).
pub type Modifier = fn(&str) -> String;

fn rx(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("{pattern}: {e}"))
}

static RE_REPLACE: LazyLock<Regex> =
    LazyLock::new(|| rx(r#"\{\{\s*re_replace\s+(\..+?)\s+"(.*?)"\s+"(.*?)"\s*\}\}"#));
static JOIN: LazyLock<Regex> = LazyLock::new(|| rx(r#"\{\{\s*join\s+(\..+?)\s+"(.*?)"\s*\}\}"#));
static IF_ELSE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"\{\{\s*if\s*(.+?)\s*\}\}(.*?)\{\{\s*else\s*\}\}(.*?)\{\{\s*end\s*\}\}"));
static RANGE: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r"\{\{\s*range\s*(?:(?:(?P<index>\$.+?),)(?:\s*(?P<element>.+?)\s*(?::=)\s*))?(?P<variable>.+?)\s*\}\}(?P<prefix>.*?)\{\{\.\}\}(?P<postfix>.*?)\{\{end\}\}",
    )
});
static VARIABLE: LazyLock<Regex> = LazyLock::new(|| rx(r"\{\{\s*(\..+?)\s*\}\}"));

/// An error in a template that the engine cannot go on from.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TemplateError(pub String);

/// Fills in a template. `modifier`, when given, is applied to every value put in.
pub fn apply(template: &str, vars: &Variables, modifier: Option<Modifier>) -> Result<String, TemplateError> {
    if template.trim().is_empty() || !template.contains("{{") {
        return Ok(template.to_string());
    }
    let modify = |s: String| -> String {
        match modifier {
            Some(m) => m(&s),
            None => s,
        }
    };
    let mut out = template.to_string();

    // re_replace, on every match of the template as it was.
    let found: Vec<(String, String, String, String)> = RE_REPLACE
        .captures_iter(template)
        .map(|c| (c[0].to_string(), c[1].to_string(), c[2].to_string(), c[3].to_string()))
        .collect();
    for (all, variable, pattern, replacement) in found {
        let re = super::regexes::compile(&pattern)
            .map_err(|e| TemplateError(format!("re_replace pattern {pattern:?}: {e}")))?;
        let input = vars.lookup(&variable)?.as_str().unwrap_or("").to_string();
        let expanded = super::regexes::replace_all(&re, &input, &replacement);
        out = out.replace(&all, &modify(expanded));
    }

    let snapshot = out.clone();
    let joins: Vec<(String, String, String)> = JOIN
        .captures_iter(&snapshot)
        .map(|c| (c[0].to_string(), c[1].to_string(), c[2].to_string()))
        .collect();
    for (all, variable, delimiter) in joins {
        vars.lookup(&variable)?;
        let expanded = vars.list(&variable).join(&delimiter);
        out = out.replace(&all, &modify(expanded));
    }

    out = apply_logic(&out, vars)?;

    let snapshot = out.clone();
    let ifs: Vec<(String, String, String, String)> = IF_ELSE
        .captures_iter(&snapshot)
        .map(|c| (c[0].to_string(), c[1].to_string(), c[2].to_string(), c[3].to_string()))
        .collect();
    for (all, condition, on_true, on_false) in ifs {
        if !condition.starts_with('.') {
            return Err(TemplateError(format!("condition operation {condition:?} is not supported")));
        }
        let chosen = if vars.lookup(&condition)?.truthy() { on_true } else { on_false };
        out = out.replace(&all, &chosen);
    }

    let snapshot = out.clone();
    let ranges: Vec<(String, String, String, String, String)> = RANGE
        .captures_iter(&snapshot)
        .map(|c| {
            let g = |n: &str| c.name(n).map_or(String::new(), |m| m.as_str().to_string());
            (c[0].to_string(), g("index"), g("variable"), g("prefix"), g("postfix"))
        })
        .collect();
    for (all, index, variable, prefix, postfix) in ranges {
        let marker = format!("{{{{{index}}}}}");
        vars.lookup(&variable)?;
        let mut expanded = String::new();
        for (i, value) in vars.list(&variable).into_iter().enumerate() {
            let value = modify(value);
            if index.trim().is_empty() {
                expanded.push_str(&format!("{prefix}{value}{postfix}"));
            } else {
                let n = i.to_string();
                expanded.push_str(&format!(
                    "{}{value}{}",
                    prefix.replace(&marker, &n),
                    postfix.replace(&marker, &n)
                ));
            }
        }
        out = out.replace(&all, &expanded);
    }

    let snapshot = out.clone();
    let simple: Vec<(String, String)> =
        VARIABLE.captures_iter(&snapshot).map(|c| (c[0].to_string(), c[1].to_string())).collect();
    for (all, variable) in simple {
        let value = vars.lookup(&variable)?.render().map(modify).unwrap_or_default();
        out = out.replace(&all, &value);
    }
    Ok(out)
}

/// One parameter of a logic function: a variable, in brackets or not, or a quoted text.
fn take_param(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.first() == Some(&b'"') {
        let end = s[1..].find('"')?;
        if end == 0 {
            return None;
        }
        return Some(end + 2);
    }
    let mut i = 0;
    if bytes.first() == Some(&b'(') {
        i = 1;
    }
    if bytes.get(i) != Some(&b'.') {
        return None;
    }
    i += 1;
    let start = i;
    while i < bytes.len() && bytes[i] != b')' && !bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i == start {
        return None;
    }
    // The rest of the value up to a closing bracket or a space; a closing bracket is taken.
    if bytes.get(i) == Some(&b')') {
        i += 1;
    }
    Some(i)
}

struct LogicMatch {
    start: usize,
    /// Where each parameter starts and ends, after the white space before it.
    params: Vec<(usize, usize)>,
    function: &'static str,
}

/// Finds the first `and|or|eq|ne` followed by at least two parameters, as the pattern
/// `\b(and|or|eq|ne)(?:\s+(\(?\.[^\)\s]+\)?|"[^"]+")){2,}` does.
fn find_logic(s: &str) -> Option<LogicMatch> {
    let mut previous = None;
    for (start, c) in s.char_indices() {
        let boundary = !previous.replace(c).is_some_and(is_word);
        if !boundary {
            continue;
        }
        for function in ["and", "or", "eq", "ne"] {
            if !s[start..].starts_with(function) {
                continue;
            }
            let mut pos = start + function.len();
            // `\b` after the name: the next character is not a word character; a space must
            // follow anyway.
            let mut params = Vec::new();
            loop {
                let ws = s[pos..].bytes().take_while(u8::is_ascii_whitespace).count();
                if ws == 0 {
                    break;
                }
                match take_param(&s[pos + ws..]) {
                    Some(len) => {
                        params.push((pos + ws, pos + ws + len));
                        pos += ws + len;
                    }
                    None => break,
                }
            }
            if params.len() >= 2 {
                return Some(LogicMatch { start, params, function });
            }
        }
    }
    None
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn apply_logic(template: &str, vars: &Variables) -> Result<String, TemplateError> {
    let mut out = template.to_string();
    // Each replacement may make a new match possible (nested functions), so the search starts
    // over after every one, as upstream does.
    let mut guard = 0;
    while let Some(m) = find_logic(&out) {
        guard += 1;
        if guard > 10_000 {
            break;
        }
        let mut params: Vec<String> = m
            .params
            .iter()
            .map(|(a, b)| out[*a..*b].trim_matches(|c| c == '(' || c == ')').to_string())
            .collect();
        let mut end = m.params.last().map_or(m.start, |p| p.1);
        let result = match m.function {
            "and" | "or" => {
                let is_and = m.function == "and";
                params.retain(|p| !p.starts_with('"'));
                let mut result = String::new();
                for p in &params {
                    result = p.clone();
                    let empty = vars.lookup(p)?.as_str().is_none_or(|v| v.trim().is_empty());
                    if empty == is_and {
                        break;
                    }
                }
                result
            }
            _ => {
                let want_equal = m.function == "eq";
                if m.params.len() > 2 {
                    end = m.params[2].0;
                }
                let value = |p: &String| -> Result<Option<String>, TemplateError> {
                    if p.starts_with('"') {
                        Ok(Some(p.trim_matches('"').to_string()))
                    } else {
                        Ok(vars.lookup(p)?.as_str().map(str::to_string))
                    }
                };
                let equal = value(&params[0])? == value(&params[1])?;
                if equal == want_equal { ".True".to_string() } else { ".False".to_string() }
            }
        };
        out.replace_range(m.start..end, &result);
    }
    Ok(out)
}

/// `WebUtility.UrlEncode`: UTF-8, space as `+`, letters, digits and `-_.!*()` as they are.
pub fn url_encode(s: &str) -> String {
    url_encode_bytes(s.as_bytes())
}

/// As [`url_encode`] for bytes already in the site's encoding.
pub fn url_encode_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for &b in bytes {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'*' | b'(' | b')' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
