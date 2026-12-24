//! Dates as indexers write them: RFC 1123, Unix time, "3 hours ago", "Yesterday at 14:22",
//! Go layouts in definitions, .NET format strings, and free text ("Expires Apr 1st, 2008").
//!
//! The behaviour is Prowlarr's `DateTimeUtil` and `DateTimeRoutines`. Times without a zone are
//! taken as UTC, the zone Mediarr keeps every time in.

use std::sync::LazyLock;

use chrono::{
    DateTime, Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc,
};
use fancy_regex::Regex as FancyRegex;
use regex::Regex;

/// A date that could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidDate(pub String);

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const LONG_DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const LONG_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `ddd, dd MMM yyyy HH:mm:ss z` of a UTC time: `Mon, 08 Aug 2022 04:07:39 +0`. This is the
/// text the date filters of a definition hand on.
pub fn rfc1123z(t: DateTime<Utc>) -> String {
    let wd = DAYS[t.weekday().num_days_from_monday() as usize];
    let mo = MONTHS[t.month0() as usize];
    format!(
        "{wd}, {:02} {mo} {:04} {:02}:{:02}:{:02} +0",
        t.day(),
        t.year(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

/// Seconds since 1970 as a time.
pub fn from_unix(seconds: i64) -> Option<DateTime<Utc>> {
    Utc.timestamp_opt(seconds, 0).single()
}

fn utc(naive: NaiveDateTime) -> DateTime<Utc> {
    Utc.from_utc_datetime(&naive)
}

/// The year of a date written without one: the latest year that does not put it past `latest`,
/// so that `12-31` read just after New Year belongs to the year that ended.
fn nearest_year<T: Datelike + PartialOrd + Copy>(date: T, latest: T) -> T {
    [1, 0, -1]
        .into_iter()
        .filter_map(|step| date.with_year(date.year() + step))
        .find(|candidate| *candidate <= latest)
        .unwrap_or(date)
}

/// How far ahead a site's clock can be: its time zone is not known.
const AHEAD: Duration = Duration::days(1);

/// "2 hours 1 day ago", "now".
pub fn from_time_ago(text: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>, InvalidDate> {
    static PART: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\s*?([\d\.]+)\s*?([^\d\s\.]+)\s*?").unwrap_or_else(|e| panic!("{e}")));
    let s = text.to_lowercase();
    if s.contains("now") {
        return Ok(now);
    }
    let s = s.replace(',', "").replace("ago", "").replace("and", "");
    // The numbers are the site's: one that no date can hold is refused, not subtracted.
    let too_long = || InvalidDate(format!("TimeAgo parsing failed, too long ago: {text:?}"));
    let mut ago = Duration::zero();
    for caps in PART.captures_iter(&s) {
        let value = crate::parse_util::coerce_double(&caps[1]).unwrap_or(0.0);
        let unit = &caps[2];
        let seconds = if unit.contains("sec") || unit == "s" {
            value
        } else if unit.contains("min") || unit == "m" {
            value * 60.0
        } else if unit.contains("hour") || unit.contains("hr") || unit == "h" {
            value * 3600.0
        } else if unit.contains("day") || unit == "d" {
            value * 86400.0
        } else if unit.contains("week") || unit.contains("wk") || unit == "w" {
            value * 7.0 * 86400.0
        } else if unit.contains("month") || unit == "mo" {
            value * 30.0 * 86400.0
        } else if unit.contains("year") || unit == "y" {
            value * 365.0 * 86400.0
        } else {
            return Err(InvalidDate(format!("TimeAgo parsing failed, unknown unit: {unit}")));
        };
        ago = Duration::try_milliseconds((seconds * 1000.0) as i64)
            .and_then(|part| ago.checked_add(&part))
            .ok_or_else(too_long)?;
    }
    now.checked_sub_signed(ago).ok_or_else(too_long)
}

/// A time of day as `DateTime.Parse` reads one: `14:22`, `2:22 PM`, `14:22:05`.
fn time_of_day(text: &str) -> Result<NaiveTime, InvalidDate> {
    static TIME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*(\d{1,2})(?::(\d{1,2}))?(?::(\d{1,2}))?\s*(am|pm|a\.m\.|p\.m\.)?\s*$")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    if text.trim().is_empty() {
        return Ok(NaiveTime::MIN);
    }
    let caps = TIME.captures(text).ok_or_else(|| InvalidDate(format!("not a time of day: {text:?}")))?;
    let mut hour: u32 = caps[1].parse().unwrap_or(0);
    let minute: u32 = caps.get(2).map_or(Ok(0), |m| m.as_str().parse()).unwrap_or(0);
    let second: u32 = caps.get(3).map_or(Ok(0), |m| m.as_str().parse()).unwrap_or(0);
    if caps.get(2).is_none() && caps.get(4).is_none() {
        return Err(InvalidDate(format!("not a time of day: {text:?}")));
    }
    if let Some(ampm) = caps.get(4) {
        let pm = ampm.as_str().to_lowercase().starts_with('p');
        if pm && hour < 12 {
            hour += 12;
        } else if !pm && hour == 12 {
            hour = 0;
        }
    }
    NaiveTime::from_hms_opt(hour, minute, second)
        .ok_or_else(|| InvalidDate(format!("not a time of day: {text:?}")))
}

/// Any date an indexer may write, read the way Prowlarr's `DateTimeUtil.FromUnknown` reads it.
pub fn from_unknown(text: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>, InvalidDate> {
    static TIME_AGO: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bago").unwrap_or_else(|e| panic!("{e}")));
    static TODAY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\btoday(?:[\s,]+(?:at)?\s*|[\s,]*|$)").unwrap_or_else(|e| panic!("{e}"))
    });
    static TOMORROW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\btomorrow(?:[\s,]+(?:at)?\s*|[\s,]*|$)").unwrap_or_else(|e| panic!("{e}"))
    });
    static YESTERDAY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\byesterday(?:[\s,]+(?:at)?\s*|[\s,]*|$)").unwrap_or_else(|e| panic!("{e}"))
    });
    static DAY_OF_WEEK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(monday|tuesday|wednesday|thursday|friday|saturday|sunday)\s+at\s+")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    static MISSING_YEAR: LazyLock<FancyRegex> =
        LazyLock::new(|| FancyRegex::new(r"^(\d{1,2}-\d{1,2})(\s|$)").unwrap_or_else(|e| panic!("{e}")));
    static MISSING_YEAR2: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\d{1,2}\s+\w{3})\s+(\d{1,2}\:\d{1,2}.*)$").unwrap_or_else(|e| panic!("{e}"))
    });

    let failed = |why: String| InvalidDate(format!("DateTime parsing failed for {text:?}: {why}"));
    let mut s = text.trim().to_string();
    if let Some(t) = parse_rfc1123z(&s) {
        return Ok(t);
    }
    if !s.is_empty()
        && s.chars().all(|c| c.is_ascii_digit())
        && let Ok(n) = s.parse::<i64>()
    {
        return from_unix(n).ok_or_else(|| failed("timestamp out of range".into()));
    }
    if s.to_lowercase().contains("now") {
        return Ok(now);
    }
    if TIME_AGO.is_match(&s) {
        return from_time_ago(&s, now).map_err(|e| failed(e.0));
    }
    let midnight = now.date_naive().and_time(NaiveTime::MIN);
    for (re, days) in [(&*TODAY, 0i64), (&*YESTERDAY, -1), (&*TOMORROW, 1)] {
        if let Some(m) = re.find(&s) {
            let time = s.replacen(m.as_str(), "", 1);
            let tod = time_of_day(&time).map_err(|e| failed(e.0))?;
            let t = midnight
                + Duration::seconds(i64::from(tod.num_seconds_from_midnight()))
                + Duration::days(days);
            return Ok(utc(t));
        }
    }
    if let Some(caps) = DAY_OF_WEEK.captures(&s) {
        let time = s.replacen(&caps[0], "", 1);
        let tod = time_of_day(&time).map_err(|e| failed(e.0))?;
        let wanted = caps[1].to_lowercase();
        let index = LONG_DAYS.iter().position(|d| wanted.starts_with(&d.to_lowercase())).unwrap_or(6);
        let mut day = midnight + Duration::seconds(i64::from(tod.num_seconds_from_midnight()));
        while day.weekday().num_days_from_monday() as usize != index {
            day -= Duration::days(1);
        }
        return Ok(utc(day));
    }
    let mut year_added = false;
    if let Ok(Some(caps)) = MISSING_YEAR.captures(&s)
        && let Some(date) = caps.get(1)
    {
        let date = date.as_str().to_string();
        s = s.replacen(&date, &format!("{}-{date}", now.year()), 1);
        year_added = true;
    }
    if let Some(caps) = MISSING_YEAR2.captures(&s) {
        s = format!("{} {} {}", &caps[1], now.year(), &caps[2]);
        year_added = true;
    }
    let found = from_fuzzy_time(&s, false, now).map_err(|e| failed(e.0))?;
    Ok(if year_added { nearest_year(found, now + AHEAD) } else { found })
}

/// Free text with a date and or a time in it, by [`DateTimeRoutines`]. `uk` reads `1/2/2010`
/// as the 1st of February instead of January the 2nd.
pub fn from_fuzzy_time(text: &str, uk: bool, now: DateTime<Utc>) -> Result<DateTime<Utc>, InvalidDate> {
    routines::parse_date_or_time(text, uk, now.naive_utc())
        .map(utc)
        .ok_or_else(|| InvalidDate(format!("FromFuzzyTime parsing failed for string {text}")))
}

fn parse_rfc1123z(s: &str) -> Option<DateTime<Utc>> {
    parse_dotnet_exact(s, "ddd, dd MMM yyyy HH':'mm':'ss z", Utc::now())
}

/// Reads `date` with a Go layout (`2006-01-02 15:04:05 -07:00`), as definitions give them in
/// their `dateparse` filters. A layout that is already a .NET format is used as it is.
pub fn parse_go_layout(date: &str, layout: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>, InvalidDate> {
    let date = date.trim();
    let lower = layout.to_lowercase();
    if ["y", "h", "d"].iter().any(|c| lower.contains(c))
        && let Some(t) = parse_dotnet_exact(date, layout, now)
    {
        return Ok(t);
    }
    let format = go_to_dotnet(layout);
    parse_dotnet_exact(date, &format, now).ok_or_else(|| {
        InvalidDate(format!("Error while parsing DateTime {date:?}, using layout {layout:?} ({format})"))
    })
}

/// Prowlarr's replacement chain from Go layout elements to .NET format specifiers, in its order.
pub fn go_to_dotnet(layout: &str) -> String {
    let pairs = [
        ("2006", "yyyy"),
        ("06", "yy"),
        ("January", "MMMM"),
        ("Jan", "MMM"),
        ("01", "MM"),
        ("Monday", "dddd"),
        ("Mon", "ddd"),
        ("02", "dd"),
        ("2", "d"),
        ("05", "ss"),
        ("15", "HH"),
        ("03", "hh"),
        ("3", "h"),
        ("04", "mm"),
        ("4", "m"),
        ("5", "s"),
        ("1", "M"),
        (".0000", "ffff"),
        (".000", "fff"),
        (".00", "ff"),
        (".0", "f"),
        (".9999", "FFFF"),
        (".999", "FFF"),
        (".99", "FF"),
        (".9", "F"),
        ("PM", "tt"),
        ("pm", "tt"),
        ("Z07:00", "'Z'zzz"),
        ("Z07", "'Z'zz"),
        ("-07:00", "zzz"),
        ("-07", "zz"),
    ];
    let mut out = layout.to_string();
    for (from, to) in pairs {
        out = out.replace(from, to);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Literal(String),
    Year(usize),
    Month(usize),
    Day(usize),
    Hour24(usize),
    Hour12(usize),
    Minute(usize),
    Second(usize),
    Fraction(usize, bool),
    AmPm(usize),
    Offset(usize),
}

fn tokenize_dotnet(format: &str) -> Vec<Token> {
    let chars: Vec<char> = format.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let lit = |out: &mut Vec<Token>, s: String| {
        if let Some(Token::Literal(prev)) = out.last_mut() {
            prev.push_str(&s);
        } else {
            out.push(Token::Literal(s));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        let run = chars[i..].iter().take_while(|x| **x == c).count();
        match c {
            'y' => out.push(Token::Year(run)),
            'M' => out.push(Token::Month(run)),
            'd' => out.push(Token::Day(run)),
            'H' => out.push(Token::Hour24(run)),
            'h' => out.push(Token::Hour12(run)),
            'm' => out.push(Token::Minute(run)),
            's' => out.push(Token::Second(run)),
            'f' => out.push(Token::Fraction(run, true)),
            'F' => out.push(Token::Fraction(run, false)),
            't' => out.push(Token::AmPm(run)),
            'z' => out.push(Token::Offset(run)),
            'K' => out.push(Token::Offset(3)),
            '\'' | '"' => {
                let end = chars[i + 1..].iter().position(|x| *x == c).map_or(chars.len(), |p| i + 1 + p);
                lit(&mut out, chars[i + 1..end.min(chars.len())].iter().collect());
                i = end + 1;
                continue;
            }
            '\\' => {
                if let Some(next) = chars.get(i + 1) {
                    lit(&mut out, next.to_string());
                }
                i += 2;
                continue;
            }
            _ => {
                lit(&mut out, c.to_string());
                i += 1;
                continue;
            }
        }
        i += run;
    }
    out
}

fn take_digits(s: &[char], pos: &mut usize, min: usize, max: usize) -> Option<i64> {
    let start = *pos;
    while *pos < s.len() && *pos - start < max && s[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if *pos - start < min {
        return None;
    }
    s[start..*pos].iter().collect::<String>().parse().ok()
}

fn take_name(s: &[char], pos: &mut usize, names: &[&str]) -> Option<usize> {
    let rest: String = s[*pos..].iter().collect::<String>().to_lowercase();
    // Longest first, so that `June` is not read as `Jun` followed by `e`.
    let mut order: Vec<(usize, &str)> = names.iter().copied().enumerate().collect();
    order.sort_by_key(|(_, n)| std::cmp::Reverse(n.len()));
    for (i, name) in order {
        if rest.starts_with(&name.to_lowercase()) {
            *pos += name.chars().count();
            return Some(i);
        }
    }
    None
}

/// `DateTime.ParseExact` with the invariant culture, for the format specifiers definitions use.
/// A time with an offset is converted to UTC; one without is taken as UTC. Parts the format
/// does not give default to today's date and midnight.
pub fn parse_dotnet_exact(input: &str, format: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let s: Vec<char> = input.chars().collect();
    let mut pos = 0usize;
    let (mut year, mut month, mut day) = (None::<i64>, None::<u32>, None::<u32>);
    let (mut hour, mut minute, mut second, mut nanos) = (0u32, 0u32, 0u32, 0u32);
    let mut pm: Option<bool> = None;
    let mut offset: Option<i32> = None;
    let mut date_given = false;
    for token in tokenize_dotnet(format) {
        match token {
            Token::Literal(text) => {
                for c in text.chars() {
                    match s.get(pos) {
                        Some(x) if *x == c || (c == ' ' && x.is_whitespace()) => pos += 1,
                        _ => return None,
                    }
                }
            }
            Token::Year(n) => {
                let v = if n <= 2 {
                    take_digits(&s, &mut pos, if n == 1 { 1 } else { 2 }, 2)?
                } else {
                    // Four digits and no more: sites write the hour straight after the year.
                    take_digits(&s, &mut pos, 4, if n >= 5 { 5 } else { 4 })?
                };
                year = Some(if n <= 2 { if v < 50 { 2000 + v } else { 1900 + v } } else { v });
                date_given = true;
            }
            Token::Month(n) => {
                month = Some(match n {
                    1 | 2 => take_digits(&s, &mut pos, if n == 1 { 1 } else { 2 }, 2)? as u32,
                    3 => take_name(&s, &mut pos, &MONTHS)? as u32 + 1,
                    _ => take_name(&s, &mut pos, &LONG_MONTHS)? as u32 + 1,
                });
                date_given = true;
            }
            Token::Day(n) => match n {
                1 | 2 => {
                    day = Some(take_digits(&s, &mut pos, if n == 1 { 1 } else { 2 }, 2)? as u32);
                    date_given = true;
                }
                3 => {
                    take_name(&s, &mut pos, &DAYS)?;
                }
                _ => {
                    take_name(&s, &mut pos, &LONG_DAYS)?;
                }
            },
            Token::Hour24(n) => hour = take_digits(&s, &mut pos, if n == 1 { 1 } else { 2 }, 2)? as u32,
            Token::Hour12(n) => hour = take_digits(&s, &mut pos, if n == 1 { 1 } else { 2 }, 2)? as u32,
            Token::Minute(n) => minute = take_digits(&s, &mut pos, if n == 1 { 1 } else { 2 }, 2)? as u32,
            Token::Second(n) => second = take_digits(&s, &mut pos, if n == 1 { 1 } else { 2 }, 2)? as u32,
            Token::Fraction(n, required) => {
                let start = pos;
                let v = take_digits(&s, &mut pos, if required { n } else { 0 }, n);
                let digits = pos - start;
                if let Some(v) = v.filter(|_| digits > 0) {
                    nanos = (v as u64 * 10u64.pow(9 - digits as u32)) as u32;
                }
            }
            Token::AmPm(n) => {
                let rest: String = s[pos..].iter().collect::<String>().to_uppercase();
                let want = if n == 1 { 1 } else { 2 };
                if rest.starts_with("PM") || (want == 1 && rest.starts_with('P')) {
                    pm = Some(true);
                } else if rest.starts_with("AM") || (want == 1 && rest.starts_with('A')) {
                    pm = Some(false);
                } else {
                    return None;
                }
                pos += want;
            }
            Token::Offset(n) => {
                let sign = match s.get(pos)? {
                    '+' => 1,
                    '-' => -1,
                    _ => return None,
                };
                pos += 1;
                let hh = take_digits(&s, &mut pos, if n == 1 { 1 } else { 2 }, 2)? as i32;
                let mut mm = 0;
                if n >= 3 {
                    // Both `+02:00` and the `+0200` of RSS feeds.
                    if s.get(pos) == Some(&':') {
                        pos += 1;
                    }
                    mm = take_digits(&s, &mut pos, 2, 2)? as i32;
                }
                offset = Some(sign * (hh * 3600 + mm * 60));
            }
        }
    }
    if pos != s.len() {
        return None;
    }
    if let Some(pm) = pm {
        if hour > 12 {
            return None;
        }
        if pm && hour < 12 {
            hour += 12;
        } else if !pm && hour == 12 {
            hour = 0;
        }
    }
    let today = now.date_naive();
    let date = if date_given {
        NaiveDate::from_ymd_opt(
            year.map_or(today.year(), |y| y as i32),
            month.unwrap_or(1),
            day.unwrap_or(1),
        )?
    } else {
        today
    };
    let naive = date.and_hms_nano_opt(hour, minute, second, nanos)?;
    let time = match offset {
        Some(seconds) => {
            let zone = FixedOffset::east_opt(seconds)?;
            zone.from_local_datetime(&naive).single()?.with_timezone(&Utc)
        }
        None => utc(naive),
    };
    Some(if year.is_none() && month.is_some() { nearest_year(time, now + AHEAD) } else { time })
}

/// Prowlarr's port of the free-text date and time finder (`DateTimeRoutines`), US order by
/// default.
pub mod routines {
    use super::*;

    fn rx(pattern: &str) -> FancyRegex {
        FancyRegex::new(pattern).unwrap_or_else(|e| panic!("{pattern}: {e}"))
    }

    struct Found {
        index: usize,
        length: usize,
        value: NaiveDateTime,
    }

    fn convert(year: i64, month: i64, day: i64) -> Option<NaiveDate> {
        let year = if year >= 100 {
            if year < 1000 {
                return None;
            }
            year
        } else if year > 30 {
            year + 1900
        } else {
            year + 2000
        };
        NaiveDate::from_ymd_opt(year as i32, u32::try_from(month).ok()?, u32::try_from(day).ok()?)
    }

    fn month_number(name: &str) -> Option<i64> {
        // As upstream: the three letters as written, in title or upper case (and July only in
        // title case).
        Some(match name {
            "Jan" | "JAN" => 1,
            "Feb" | "FEB" => 2,
            "Mar" | "MAR" => 3,
            "Apr" | "APR" => 4,
            "May" | "MAY" => 5,
            "Jun" | "JUN" => 6,
            "Jul" => 7,
            "Aug" | "AUG" => 8,
            "Sep" | "SEP" => 9,
            "Oct" | "OCT" => 10,
            "Nov" | "NOV" => 11,
            "Dec" | "DEC" => 12,
            _ => return None,
        })
    }

    fn find_date(text: &str, uk: bool, today: NaiveDate) -> Option<Found> {
        static NUMERIC: LazyLock<FancyRegex> = LazyLock::new(|| {
            rx(
                r"(?i)(?:^|[^\d])(?P<all>(?P<day>\d{1,2})\s*(?P<separator>[\\/\.])+\s*(?P<month>\d{1,2})\s*\k<separator>+\s*(?P<year>\d{2}|\d{4}))(?=$|[^\d])",
            )
        });
        static ISO: LazyLock<FancyRegex> = LazyLock::new(|| {
            rx(
                r"(?i)(?:^|[^\d])(?P<all>(?P<year>\d{2}|\d{4})\s*(?P<separator>[\-])\s*(?P<month>\d{1,2})\s*\k<separator>+\s*(?P<day>\d{1,2}))(?=$|[^\d])",
            )
        });
        const M: &str = "(?P<month>Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[uarychilestmbro]*";
        static NAMED: LazyLock<Vec<FancyRegex>> = LazyLock::new(|| {
            vec![
                rx(&format!(
                    r"(?i)(?:^|[^\d\w]){M}\s+(?P<day>\d{{1,2}})(?:-?st|-?th|-?rd|-?nd)?\s*,?\s*(?P<year>\d{{4}})(?=$|[^\d\w])"
                )),
                rx(&format!(
                    r"(?i)(?:^|[^\d\w:])(?P<day>\d{{1,2}})(?:-?st\s+|-?th\s+|-?rd\s+|-?nd\s+|-|\s+){M}(?:\s*,?\s*|-)'?(?P<year>\d{{2}}|\d{{4}})(?=$|[^\d\w])"
                )),
                rx(&format!(
                    r"(?i)(?:^|[^\d\w])(?P<year>\d{{4}})\s+{M}\s+(?P<day>\d{{1,2}})(?:-?st|-?th|-?rd|-?nd)?(?=$|[^\d\w])"
                )),
                rx(&format!(
                    r"(?i)(?:^|[^\d\w]){M}\s+(?P<day>\d{{1,2}})\s+\d{{2}}\:\d{{2}}\:\d{{2}}\s+(?:MDT|UTC)\s+(?P<year>\d{{4}})(?=$|[^\d\w])"
                )),
                rx(&format!(
                    r"(?i)(?:^|[^\d\w]){M}\s+(?P<day>\d{{1,2}})(?:-?st|-?th|-?rd|-?nd)?(?:\s*,?\s*(?P<year>\d{{4}}))?(?=$|[^\d\w])"
                )),
            ]
        });
        let num = |caps: &fancy_regex::Captures<'_, str>, name: &str| -> Option<i64> {
            caps.name(name)?.as_str().parse().ok()
        };
        if let Ok(Some(caps)) = NUMERIC.captures(text) {
            let all = caps.name("all")?;
            let (day, month, year) = (num(&caps, "day")?, num(&caps, "month")?, num(&caps, "year")?);
            // Upstream swaps the two numbers in US order: `12/31/2007` is the 31st of December.
            let date = if !uk { convert(year, day, month)? } else { convert(year, month, day)? };
            return Some(Found {
                index: all.start(),
                length: all.as_str().len(),
                value: date.and_time(NaiveTime::MIN),
            });
        }
        if let Ok(Some(caps)) = ISO.captures(text) {
            let all = caps.name("all")?;
            let date = convert(num(&caps, "year")?, num(&caps, "month")?, num(&caps, "day")?)?;
            return Some(Found {
                index: all.start(),
                length: all.as_str().len(),
                value: date.and_time(NaiveTime::MIN),
            });
        }
        for re in NAMED.iter() {
            let Ok(Some(caps)) = re.captures(text) else { continue };
            let whole = caps.get(0)?;
            let month = month_number(caps.name("month")?.as_str()).unwrap_or(-1);
            let written = caps.name("year").map(|y| y.as_str()).filter(|y| !y.is_empty());
            let year = match written {
                Some(y) => y.parse().ok()?,
                None => i64::from(today.year()),
            };
            let mut date = convert(year, month, num(&caps, "day")?)?;
            if written.is_none() {
                date = nearest_year(date, today + AHEAD);
            }
            return Some(Found {
                index: whole.start(),
                length: whole.as_str().len(),
                value: date.and_time(NaiveTime::MIN),
            });
        }
        None
    }

    struct Time {
        hour: u32,
        minute: u32,
        second: u32,
    }

    fn read_time(caps: &fancy_regex::Captures<'_, str>) -> Option<Time> {
        let mut hour: u32 = caps.name("hour")?.as_str().parse().ok()?;
        let minute: u32 = caps.name("minute")?.as_str().parse().ok()?;
        let second: u32 = match caps.name("second") {
            Some(s) if !s.as_str().is_empty() => s.as_str().parse().ok()?,
            _ => 0,
        };
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        let ampm = caps.name("ampm").map(|m| m.as_str().to_uppercase()).unwrap_or_default();
        if ampm == "PM" && hour < 12 {
            hour += 12;
        } else if ampm == "AM" && hour == 12 {
            hour -= 12;
        }
        Some(Time { hour, minute, second })
    }

    /// The patterns a time of day is looked for with. Building them costs far more than using
    /// them, so each of the two sets is built once.
    struct TimePatterns {
        after_offset: FancyRegex,
        after: FancyRegex,
        around: FancyRegex,
        alone_offset: FancyRegex,
        alone: FancyRegex,
    }

    impl TimePatterns {
        /// `zone`: the pattern of the zone names that may follow a time.
        fn new(zone: &str) -> Self {
            Self {
                after_offset: rx(
                    r"^(?:\s*,?\s+|\s*at\s*|\s*[T\-]\s*)(?P<hour>\d{2})\s*:\s*(?P<minute>\d{2})\s*:\s*(?P<second>\d{2})\s+(?P<offset_sign>[\+\-])(?P<offset_hh>\d{2}):?(?P<offset_mm>\d{2})(?=$|[^\d\w])",
                ),
                after: rx(&format!(
                    r"^(?:\s*,?\s+|\s*at\s*|\s*[T\-]\s*)(?P<hour>\d{{1,2}})\s*:\s*(?P<minute>\d{{2}})\s*(?::\s*(?P<second>\d{{2}}))?(?:\s*(?P<ampm>AM|am|PM|pm))?{zone}(?=$|[^\d\w])"
                )),
                around: rx(&format!(
                    r"(?:^|[^\d])(?P<hour>\d{{1,2}})\s*:\s*(?P<minute>\d{{2}})\s*(?::\s*(?P<second>\d{{2}}))?(?:\s*(?P<ampm>AM|am|PM|pm))?{zone}(?=$|[\s,]+)"
                )),
                alone_offset: rx(
                    r"(?:^|\s|T)(?P<hour>\d{2})\s*:\s*(?P<minute>\d{2})\s*:\s*(?P<second>\d{2})\s+(?P<offset_sign>[\+\-])(?P<offset_hh>\d{2}):?(?P<offset_mm>\d{2})?(?=$|[^\d\w])",
                ),
                alone: rx(&format!(
                    r"(?:^|\s|T)(?P<hour>\d{{1,2}})\s*:\s*(?P<minute>\d{{2}})\s*(?::\s*(?P<second>\d{{2}}))?(?:\s*(?P<ampm>AM|am|PM|pm))?{zone}(?=$|[^\d\w])"
                )),
            }
        }
    }

    fn find_time(text: &str, uk: bool, date: Option<&Found>) -> Option<Time> {
        static US: LazyLock<TimePatterns> =
            LazyLock::new(|| TimePatterns::new(r"(?:\s*(?P<time_zone>UTC|GMT|CST|EST))?"));
        static UK: LazyLock<TimePatterns> =
            LazyLock::new(|| TimePatterns::new(r"(?:\s*(?P<time_zone>UTC|GMT))?"));
        let TimePatterns { after_offset, after, around, alone_offset, alone } = if uk { &*UK } else { &*US };
        let first = |re: &FancyRegex, s: &str| -> Option<Time> {
            match re.captures(s) {
                Ok(Some(caps)) => read_time(&caps),
                _ => None,
            }
        };
        let matched = |re: &FancyRegex, s: &str| matches!(re.captures(s), Ok(Some(_)));
        match date {
            Some(found) => {
                let tail = text.get(found.index + found.length..).unwrap_or("");
                let head = text.get(..found.index).unwrap_or("");
                let inside = text.get(found.index..found.index + found.length).unwrap_or("");
                // Upstream takes the first pattern that matches and then validates it; a match
                // that fails validation is not retried with the next pattern.
                for (re, s) in [(after_offset, tail), (after, tail), (around, head), (around, inside)] {
                    if matched(re, s) {
                        return first(re, s);
                    }
                }
                None
            }
            None => {
                if matched(alone_offset, text) {
                    return first(alone_offset, text);
                }
                first(alone, text)
            }
        }
    }

    /// The date and time in `text`; a time alone is on the day of `today`, a date alone at
    /// midnight.
    pub fn parse_date_or_time(text: &str, uk: bool, today: NaiveDateTime) -> Option<NaiveDateTime> {
        if text.is_empty() {
            return None;
        }
        match find_date(text, uk, today.date()) {
            None => {
                let time = find_time(text, uk, None)?;
                today.date().and_hms_opt(time.hour, time.minute, time.second)
            }
            Some(date) => match find_time(text, uk, Some(&date)) {
                None => Some(date.value),
                Some(time) => date.value.date().and_hms_opt(time.hour, time.minute, time.second),
            },
        }
    }
}
