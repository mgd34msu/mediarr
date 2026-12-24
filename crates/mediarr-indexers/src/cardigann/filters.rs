//! The filters definitions apply to values, as the engine's `ApplyFilters` does.

use std::sync::LazyLock;

use base64::Engine as _;
use chrono::{DateTime, Utc};
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use super::definition::Filter;
use super::encoding::{self, Encoding};
use super::template::{self, TemplateError, Variables};
use crate::dates;

/// A filter that failed on its value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("filter {filter}: {why}")]
pub struct FilterError {
    pub filter: String,
    pub why: String,
}

/// What filters need besides the value.
#[derive(Debug)]
pub struct FilterContext<'a> {
    pub variables: &'a Variables,
    pub encoding: &'static Encoding,
    pub now: DateTime<Utc>,
}

const DELIMITERS: &[char] = &[',', ' ', '/', ')', '(', '.', ';', '[', ']', '"', '|', ':'];

fn fail(filter: &Filter, why: impl Into<String>) -> FilterError {
    FilterError { filter: filter.name.clone(), why: why.into() }
}

fn templ(filter: &Filter, text: &str, ctx: &FilterContext<'_>) -> Result<String, FilterError> {
    template::apply(text, ctx.variables, None).map_err(|TemplateError(e)| fail(filter, e))
}

/// `WebUtility.HtmlDecode`: character references to characters, nothing else. A reference ends
/// with `;`: without one, the `&section=` of an address stays as it is.
pub fn html_decode(s: &str) -> String {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new("&(?:#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z][a-zA-Z0-9]*);").unwrap_or_else(|e| panic!("{e}"))
    });
    REFERENCE.replace_all(s, |c: &regex::Captures<'_>| reference(&c[0])).into_owned()
}

/// One `&…;` as its character, or as it is when it names none.
fn reference(written: &str) -> String {
    // The HTML parser knows every name.
    let fragment = scraper::Html::parse_fragment(written);
    let mut text = String::new();
    for node in fragment.tree.root().descendants() {
        if let scraper::Node::Text(t) = node.value() {
            text.push_str(t);
        }
    }
    // It also reads a name that only begins the word, `&notit;` as `&not` and `it;`.
    if text.chars().count() > 1 && text.ends_with(';') { written.to_string() } else { text }
}

/// `WebUtility.HtmlEncode`.
pub fn html_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '&' => out.push_str("&amp;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) >= 160 && (c as u32) < 256 => out.push_str(&format!("&#{};", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Characters a file name may not hold replaced with `_`.
pub fn valid_file_name(s: &str) -> String {
    let out: String = s.chars().map(|c| if c == '/' || c == '\0' { '_' } else { c }).collect();
    if out.is_empty() { "_".into() } else { out }
}

fn split_delimited(s: &str) -> Vec<String> {
    s.split(DELIMITERS).map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect()
}

/// Runs the filters over a value, in order.
pub fn apply(data: &str, filters: &[Filter], ctx: &FilterContext<'_>) -> Result<String, FilterError> {
    let mut data = data.to_string();
    for filter in filters {
        let text_arg = || filter.args.text().ok_or_else(|| fail(filter, "needs an argument"));
        let list_arg =
            |i: usize| filter.args.at(i).ok_or_else(|| fail(filter, format!("needs argument {}", i + 1)));
        data = match filter.name.as_str() {
            "querystring" => {
                let param = text_arg()?;
                if !data.contains('?') {
                    return Err(fail(filter, format!("{data:?} has no query string")));
                }
                crate::parse_util::query_argument(&data, param).unwrap_or_default()
            }
            "timeparse" | "dateparse" => {
                let layout = text_arg()?;
                match dates::parse_go_layout(&data, layout, ctx.now) {
                    Ok(t) => dates::rfc1123z(t),
                    // Upstream leaves the value as it was and only logs.
                    Err(e) => {
                        tracing::debug!(error = %e, "dateparse kept the value as it was");
                        data
                    }
                }
            }
            "regexp" => {
                let re = super::regexes::compile(text_arg()?).map_err(|e| fail(filter, e))?;
                super::regexes::first_group(&re, &data)
            }
            "re_replace" => {
                let re = super::regexes::compile(list_arg(0)?).map_err(|e| fail(filter, e))?;
                let replacement = templ(filter, list_arg(1)?, ctx)?;
                super::regexes::replace_all(&re, &data, &replacement)
            }
            "split" => {
                let sep = list_arg(0)?.chars().next().ok_or_else(|| fail(filter, "empty separator"))?;
                let pos: i64 =
                    list_arg(1)?.trim().parse().map_err(|_| fail(filter, "position is not a number"))?;
                let parts: Vec<&str> = data.split(sep).collect();
                let at = if pos < 0 { pos + parts.len() as i64 } else { pos };
                let at = usize::try_from(at).map_err(|_| fail(filter, "position out of range"))?;
                parts.get(at).ok_or_else(|| fail(filter, "position out of range"))?.to_string()
            }
            "replace" => {
                let from = list_arg(0)?;
                let to = templ(filter, list_arg(1)?, ctx)?;
                if from.is_empty() {
                    return Err(fail(filter, "nothing to replace"));
                }
                data.replace(from, &to)
            }
            "trim" => match filter.args.text().and_then(|c| c.chars().next()) {
                Some(c) => data.trim_matches(c).to_string(),
                None => data.trim().to_string(),
            },
            "prepend" => format!("{}{data}", templ(filter, text_arg()?, ctx)?),
            "append" => format!("{data}{}", templ(filter, text_arg()?, ctx)?),
            "tolower" => data.to_lowercase(),
            "toupper" => data.to_uppercase(),
            "base64decode" => {
                let cleaned: String =
                    data.trim().replace('-', "+").replace('_', "/").trim_end_matches('=').to_string();
                let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
                    .decode(cleaned.as_bytes())
                    .map_err(|e| fail(filter, e.to_string()))?;
                String::from_utf8_lossy(&bytes).into_owned()
            }
            "base64encode" => base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data.as_bytes()),
            "urldecode" => encoding::url_decode(&data, ctx.encoding),
            "urlencode" => encoding::url_encode(&data, ctx.encoding),
            "htmldecode" => html_decode(&data),
            "htmlencode" => html_encode(&data),
            "timeago" | "reltime" => {
                dates::rfc1123z(dates::from_time_ago(&data, ctx.now).map_err(|e| fail(filter, e.0))?)
            }
            "fuzzytime" => {
                dates::rfc1123z(dates::from_unknown(&data, ctx.now).map_err(|e| fail(filter, e.0))?)
            }
            "validfilename" => valid_file_name(&data),
            "diacritics" => {
                if filter.args.text() != Some("replace") {
                    return Err(fail(filter, "unsupported diacritics filter argument"));
                }
                data.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).nfc().collect()
            }
            "jsonjoinarray" => {
                let path = list_arg(0)?;
                let separator = list_arg(1)?;
                let value: serde_json::Value =
                    serde_json::from_str(&data).map_err(|e| fail(filter, e.to_string()))?;
                if !value.is_object() {
                    return Err(fail(filter, "the value is not a JSON object"));
                }
                let selected = super::json::select(&value, path)
                    .ok_or_else(|| fail(filter, format!("{path} selects nothing")))?;
                let items: Vec<String> = match selected {
                    serde_json::Value::Array(items) => items.iter().map(super::json::to_display).collect(),
                    serde_json::Value::Object(map) => map.values().map(super::json::to_display).collect(),
                    _ => return Err(fail(filter, format!("{path} is not a list"))),
                };
                items.join(separator)
            }
            "hexdump" => {
                let hex: String = data.chars().map(|c| format!("{c}({:02X})", c as u32)).collect();
                tracing::debug!(%hex, "hexdump");
                data
            }
            "strdump" => {
                tracing::debug!(tag = ?filter.args.text(), value = %data.replace('\r', "\\r").replace('\n', "\\n"), "strdump");
                data
            }
            "validate" => {
                let allowed = split_delimited(&text_arg()?.to_lowercase());
                let present = split_delimited(&data.to_lowercase());
                let mut out: Vec<String> = Vec::new();
                for a in allowed {
                    if present.contains(&a) && !out.contains(&a) {
                        out.push(a);
                    }
                }
                out.join(", ")
            }
            other => {
                tracing::warn!(filter = other, "unsupported field filter");
                data
            }
        };
    }
    Ok(data)
}
