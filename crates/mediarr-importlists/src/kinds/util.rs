//! Small readers the kinds of list share.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use url::Url;

use crate::error::{Error, Result};

static IMDB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\btt(\d{7,10})\b").expect("a fixed pattern"));
static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&([A-Za-z][A-Za-z0-9]*);").expect("a fixed pattern"));
static YEAR_TAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?)[\s._-]*[(\[]?((?:19|20)\d{2})[)\]]?\s*$").expect("a fixed pattern"));

/// The IMDb identifier (`tt1234567`) in a text, if there is one.
pub fn imdb_id(text: &str) -> Option<String> {
    IMDB.captures(text).map(|c| format!("tt{}", &c[1]))
}

/// A title and the year it ends with, `Title (1999)` or `Title 1999`.
pub fn split_year(title: &str) -> (String, Option<i32>) {
    let title = title.trim();
    match YEAR_TAIL.captures(title) {
        Some(c) if !c[1].trim().is_empty() => (c[1].trim().to_string(), c[2].parse().ok()),
        _ => (title.to_string(), None),
    }
}

/// A whole number out of JSON that holds it as a number or as text.
pub fn int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn string(value: &Value) -> String {
    value.as_str().unwrap_or("").trim().to_string()
}

/// The address a user typed, which must be an http or https address.
pub fn web_address(what: &str, text: &str) -> std::result::Result<Url, (String, String)> {
    let url = Url::parse(text.trim())
        .map_err(|_| (what.to_string(), "must be a full address (https://...)".to_string()))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err((what.to_string(), "must be an http or https address".to_string()));
    }
    Ok(url)
}

/// One item of an RSS feed.
#[derive(Debug, Clone, Default)]
pub struct FeedItem {
    pub title: String,
    pub link: String,
    pub guid: String,
    pub category: String,
}

/// The entries `answer` holds at `path`, one key inside the other. An answer without them is
/// not the list that was asked for, and must not pass for one that is empty.
pub fn entries<'a>(what: &str, answer: &'a Value, path: &[&str]) -> Result<&'a Vec<Value>> {
    path.iter()
        .fold(answer, |value, key| &value[*key])
        .as_array()
        .ok_or_else(|| Error::fetch(format!("{what} answered with something that is not a list of titles")))
}

/// The items of an RSS feed. Named HTML entities that XML does not know are replaced with a
/// space first, as feeds written for browsers use them.
pub fn feed_items(xml: &str) -> Result<Vec<FeedItem>> {
    let cleaned = ENTITY.replace_all(xml, |c: &regex::Captures<'_>| match &c[1] {
        "amp" | "lt" | "gt" | "quot" | "apos" => c[0].to_string(),
        _ => " ".to_string(),
    });
    // A feed may name its document type, but not define entities: a few long ones referred to
    // often grow a small answer into gigabytes of text.
    if cleaned.contains("<!DOCTYPE") && cleaned.contains("<!ENTITY") {
        return Err(Error::fetch("the feed defines entities of its own, which is not read"));
    }
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let document = roxmltree::Document::parse_with_options(&cleaned, options)
        .map_err(|e| Error::fetch(format!("the feed is not valid XML: {e}")))?;
    let root = document.root_element();
    let channel = root
        .children()
        .find(|n| n.has_tag_name("channel"))
        .ok_or_else(|| Error::fetch("the address did not answer with an RSS feed"))?;
    let text_of = |item: roxmltree::Node<'_, '_>, name: &str| {
        item.children()
            .find(|n| n.has_tag_name(name))
            .and_then(|n| n.text())
            .map(|t| t.trim().to_string())
            .unwrap_or_default()
    };
    // RSS 1.0 has the items beside the channel, later versions inside it.
    Ok(channel
        .children()
        .chain(root.children())
        .filter(|n| n.has_tag_name("item"))
        .map(|item| FeedItem {
            title: text_of(item, "title"),
            link: text_of(item, "link"),
            guid: text_of(item, "guid"),
            category: text_of(item, "category"),
        })
        .collect())
}

/// Rows of comma separated values, quotes and line breaks inside quotes handled.
pub fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                if row.iter().any(|c| !c.is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}
