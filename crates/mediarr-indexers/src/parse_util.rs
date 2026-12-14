//! Reading numbers, sizes and ids out of the text indexers put on their pages, as Prowlarr's
//! `ParseUtil` does: thousands separators of any convention, units, stray words.

/// Collapses every run of white space into one space and trims the ends.
pub fn normalize_multi_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Keeps digits, `.` and `,` and brings the number into a form the invariant parser reads.
fn normalize_number(s: &str, is_int: bool) -> String {
    let mut val: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect();
    val = val.trim().replace('-', "0");
    if is_int {
        if val.contains(',') && val.contains('.') {
            return val;
        }
        return if val.is_empty() { "0".into() } else { val.replace('.', ",") };
    }
    val = if val.is_empty() { "0".into() } else { val.replace(',', ".") };
    if val.matches('.').count() > 1 {
        let last = val.rfind('.').unwrap_or(0);
        val = format!("{}{}", val[..last].replace('.', ""), &val[last..]);
    }
    val
}

/// .NET's `NumberStyles.Any` with the invariant culture: `,` separates thousands, `.` is the
/// decimal point.
fn parse_invariant_f64(s: &str) -> Option<f64> {
    let cleaned: String = s.chars().filter(|c| *c != ',').collect();
    if cleaned.is_empty() {
        return None;
    }
    cleaned.parse::<f64>().ok()
}

fn parse_invariant_i64(s: &str) -> Option<i64> {
    // Group separators are allowed; a decimal point is allowed only with zeros after it.
    let cleaned: String = s.chars().filter(|c| *c != ',').collect();
    if cleaned.is_empty() {
        return None;
    }
    match cleaned.split_once('.') {
        Some((whole, frac)) if frac.chars().all(|c| c == '0') => whole.parse().ok(),
        Some(_) => None,
        None => cleaned.parse().ok(),
    }
}

pub fn coerce_double(s: &str) -> Option<f64> {
    parse_invariant_f64(&normalize_number(s, false))
}

pub fn coerce_long(s: &str) -> Option<i64> {
    parse_invariant_i64(&normalize_number(s, true))
}

pub fn coerce_int(s: &str) -> Option<i32> {
    coerce_long(s).and_then(|n| i32::try_from(n).ok())
}

/// The first run of digits in the text.
pub fn long_from_string(s: Option<&str>) -> Option<i64> {
    let s = s?;
    if s.trim().is_empty() {
        return None;
    }
    let digits: String =
        s.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    coerce_long(&digits)
}

/// The number of an IMDb id written with or without `tt`.
pub fn imdb_id(value: Option<&str>) -> Option<u32> {
    let value = value?;
    let digits = value.strip_prefix("tt").unwrap_or(value);
    if digits.is_empty() || digits.len() > 8 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// An IMDb id in its full form, `tt` and at least seven digits.
pub fn full_imdb_id(value: Option<&str>) -> Option<String> {
    match imdb_id(value) {
        None | Some(0) => None,
        Some(n) => Some(format!("tt{n:07}")),
    }
}

/// A size such as `1,023.4 MB` in bytes; units are binary, as on trackers.
pub fn bytes(s: &str) -> Option<i64> {
    let unit: String =
        s.chars().filter(|c| c.is_alphabetic()).collect::<String>().replace('i', "").to_lowercase();
    let value = coerce_double(s)?;
    let factor: f64 = if unit.contains("kb") {
        1024.0
    } else if unit.contains("mb") {
        1024.0 * 1024.0
    } else if unit.contains("gb") {
        1024.0 * 1024.0 * 1024.0
    } else if unit.contains("tb") {
        1024.0 * 1024.0 * 1024.0 * 1024.0
    } else {
        1.0
    };
    Some((value * factor) as i64)
}

/// A query argument of a URL: the value of `argument` in its query string.
pub fn query_argument(url: &str, argument: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or("");
    url::form_urlencoded::parse(query.as_bytes()).find(|(k, _)| k == argument).map(|(_, v)| v.into_owned())
}
