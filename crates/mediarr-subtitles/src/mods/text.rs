//! The modifications that work line by line, with Sub-Zero's expressions.

use std::sync::LazyLock;

use fancy_regex::{Captures, Regex};

use super::ModId;
use super::ocr::OcrTable;
use crate::format::{Event, SubDoc};
use crate::language::Language;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("invalid modification pattern {pattern:?}: {e}"))
}

/// Override tags around words: `{\i1}`.
const TAG: &str = r"(?:\s*\{\\[iusb][0-1]\}\s*)*";

type Replace = fn(&Captures<'_, str>) -> String;

/// A pattern and what replaces it: fixed text or a function of the match.
struct Rule {
    pattern: Regex,
    replace: Result<&'static str, Replace>,
    /// Only for these languages (ISO 639-2/T), or all when empty.
    only: &'static [&'static str],
    /// Not for these languages.
    except: &'static [&'static str],
    /// Not when the subtitle is mostly upper case.
    not_uppercase: bool,
}

impl Rule {
    fn fixed(pattern: &str, with: &'static str) -> Rule {
        Rule { pattern: re(pattern), replace: Ok(with), only: &[], except: &[], not_uppercase: false }
    }

    fn func(pattern: &str, f: Replace) -> Rule {
        Rule { pattern: re(pattern), replace: Err(f), only: &[], except: &[], not_uppercase: false }
    }

    fn only(mut self, languages: &'static [&'static str]) -> Rule {
        self.only = languages;
        self
    }

    fn except(mut self, languages: &'static [&'static str]) -> Rule {
        self.except = languages;
        self
    }

    fn not_uppercase(mut self) -> Rule {
        self.not_uppercase = true;
        self
    }

    fn applies(&self, language: &str, uppercase: bool) -> bool {
        (self.only.is_empty() || self.only.contains(&language))
            && !self.except.contains(&language)
            && !(self.not_uppercase && uppercase)
    }

    fn run(&self, text: &str) -> String {
        match self.replace {
            Ok(with) => self.pattern.replace_all(text, with).into_owned(),
            Err(f) => self.pattern.replace_all(text, |c: &Captures<'_, str>| f(c)).into_owned(),
        }
    }
}

fn group<'a>(c: &'a Captures<'_, str>, i: usize) -> &'a str {
    c.get(i).map(|m| m.as_str()).unwrap_or_default()
}

/// Whether text looks like an address, which punctuation fixes leave alone.
fn looks_like_url(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("://") || lower.starts_with("www.") {
        return true;
    }
    const TLDS: &[&str] = &[
        "com", "net", "org", "info", "io", "tv", "co", "uk", "de", "fr", "es", "it", "nl", "ru", "br", "pt",
        "pl", "eu", "gov", "edu", "me", "us", "ca", "au", "cz", "sk", "ro", "hu", "gr", "se", "no", "dk",
        "fi", "be", "ch", "at",
    ];
    lower
        .rsplit_once('.')
        .is_some_and(|(head, tld)| !head.is_empty() && TLDS.contains(&tld.trim_end_matches(['/', ')'])))
}

static COMMON: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        Rule::fixed(r"([‑‐﹘﹣])", "-"),
        Rule::fixed(r"(\w|\b|\s|^)(-\s?-{1,2})", "${1}—"),
        Rule::fixed(r#"(^\W*[\-_.:<>~"']+\W*$)"#, ""),
        Rule::fixed(r"^\s?>>\s*", ""),
        Rule::fixed(r"(^\W*:\s*(?=\w+))", ""),
        Rule::func(r"(^[\-\s>~]*[*#¶]+\s+)|(\s*[*#¶]+\s*$)", |c| {
            if c.get(1).is_some() { "♪ ".into() } else { " ♪".into() }
        }),
        Rule::fixed(r"(['’ʼ❜‘‛]['’ʼ❜‘‛]+)", "\""),
        Rule::fixed(r#"([A-zÀ-ž])"([A-zÀ-ž])"#, "${1}'${2}"),
        Rule::func(r#"(\s*["”“‟„])\s*(["”“‟„]["”“‟„\s]*)"#, |c| {
            if group(c, 2).ends_with(' ') { "\" ".into() } else { "\"".into() }
        }),
        Rule::fixed(r"(['’ʼ❜‘‛])", "'"),
        Rule::fixed(r"^\.\.\.[\s]*", ""),
        Rule::fixed(r"(?i).+downloaded\s+from.+", ""),
        Rule::fixed(r#"\.\.\.(?![\s.,!?'"])(?!$)"#, "... "),
        Rule::fixed(r"(?<=[^\s])(?<!\s)\. \. \.", " . . ."),
        Rule::fixed(r"[\s]{2,}", " "),
        Rule::fixed(r"\.{3,}", "..."),
        Rule::fixed(r"^-(?![\s\-])", "- "),
        Rule::fixed(r"^(?!\s?(\.\s\.\s\.)|(\s?\.{3}))(?=\.+\s+)[\s.]*", ""),
        Rule::func(r"([a-zà-ž]+)(I+)", |c| format!("{}{}", group(c, 1), "l".repeat(group(c, 2).len()))),
        Rule::func(r"(\b[0-9]+[0-9:']*(?<!\.\.)\s+(?!\.\.)[0-9,.:'\s]*(?=[0-9]+)[0-9,.:'])", |c| {
            let m = group(c, 1);
            if m.matches(' ').count() == 1 { m.replace(' ', "") } else { m.to_string() }
        }),
        Rule::func(r"((?!\s*[A-ZÀ-Ž\-_0-9.]\s*)(?:[^.\s])+\.\s+)([a-zà-ž])", |c| {
            let (head, letter) = (group(c, 1), group(c, 2));
            if head.chars().count() > 4 {
                format!("{head}{}", letter.to_uppercase())
            } else {
                format!("{head}{letter}")
            }
        }),
        Rule::func(r"(\s*[,!?])\s*([,.!?][,.!?\s]*)", |c| {
            format!("{}{}", group(c, 1).trim(), if group(c, 2).ends_with(' ') { " " } else { "" })
        })
        .except(&["spa"]),
        Rule::fixed(r"(?:^|(?<=\w)) +([!?.,](?![!?.,]| \.))", "${1}"),
        Rule::func(r"(([^\s]*)([!?.,:])([A-zÀ-ž]{2,}))", |c| {
            if looks_like_url(group(c, 1)) {
                group(c, 1).to_string()
            } else {
                format!("{}{} {}", group(c, 2), group(c, 3), group(c, 4))
            }
        }),
        Rule::fixed(r"(\b)i(\b)", "${1}I${2}").only(&["eng"]),
    ]
});

static HI_FULL_ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    let brackets = r"(?:\[[^\[\]]{4,}\]|\([^()]{4,}\))";
    re(&format!(r"(?s)^-?{TAG}{brackets}(?:(?:[\s\-]|\\N|\{{\\[iusb][0-1]\}})*{brackets})*{TAG}$"))
});

static HI: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        Rule::fixed(
            r#"(?:^|(?<=[.\-!?"'])\s)([\s\->~]*(?=[A-ZÀ-Ž&+]\s*[A-ZÀ-Ž&+]\s*[A-ZÀ-Ž&+])[A-zÀ-ž\-_0-9\s"'&+()\[\],:]+:(?!["'’ʼ❜‘‛”“‟„])(?:\s+|$))(?![0-9])"#,
            "",
        ),
        Rule::func(
            r#"(?:^|(?<=[.\-!?"]))([\s\->~]*((?=[A-zÀ-ž&+]\s*[A-zÀ-ž&+]\s*[A-zÀ-ž&+])[A-zÀ-ž\-_0-9\s"'&+()\[\]]+:)(?!["’ʼ❜‘‛”“‟„])\s*)(?![0-9]|//)"#,
            |c| {
                let (all, label) = (group(c, 1), group(c, 2));
                if label.contains(' ') || all.contains('-') {
                    all.to_string()
                } else if all.starts_with(' ') {
                    " ".into()
                } else {
                    String::new()
                }
            },
        ),
        Rule::fixed(
            &format!(r#"(?s)-?{TAG}["']*\[(?=[^\[\]]{{3,}})[A-Za-zÀ-ž0-9\s'".:\-_&+]+[)\]]["']*[\s:]*{TAG}"#),
            "",
        ),
        Rule::func(r"(^(?=.*[A-ZÀ-Ž&+]{4,})[A-ZÀ-Ž\-_\s&+]+$)", |c| {
            const CUES: &[&str] = &[
                "LAUGH",
                "APPLAU",
                "CHEER",
                "MUSIC",
                "GASP",
                "SIGHS",
                "GROAN",
                "COUGH",
                "SCREAM",
                "SHOUT",
                "WHISPER",
                "PHONE",
                "DOOR",
                "KNOCK",
                "FOOTSTEP",
                "THUNDER",
                "EXPLOSION",
                "GUNSHOT",
                "SIREN",
            ];
            let text = group(c, 1);
            if CUES.iter().any(|cue| text.contains(cue)) { String::new() } else { text.to_string() }
        })
        .not_uppercase(),
        Rule::fixed(r"(?si)(\b(?:WO)MAN:\s*)", ""),
        Rule::fixed(r"^(?=[A-ZÀ-Ž]{4,})[A-ZÀ-Ž\-_\s]+\s([A-ZÀ-Ž][a-zà-ž].+)", "${1}").not_uppercase(),
        Rule::fixed(r"（.+）|\(.+\)", "").only(&["jpn"]),
    ]
});

static HI_MUSIC_ONLY: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"(^{TAG}[*#¶♫♪\s]*{TAG}[*#¶♫♪\s]+{TAG}[*#¶♫♪\s]*{TAG}$)")));
static HI_MUSIC_ENTRY: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?ms)(^[\-\s>~]*[*#¶♫♪]+\s*.+|.+\s*[*#¶♫♪]+\s*$|.+\s*[*#¶♫♪]+[)\]])"));
static MUSIC_SYMBOL: LazyLock<Regex> = LazyLock::new(|| re(r"[*#¶♫♪]"));

static EMPTY_TAG: LazyLock<Regex> = LazyLock::new(|| re(r"(\{\\\w1\})[\s.,-_!?]*(\{\\\w0\})"));
static EMPTY_LINE: LazyLock<Regex> = LazyLock::new(|| re(r"^[\s\-]+$"));
static RTL: LazyLock<Regex> = LazyLock::new(|| re(r"(^([\s.!?:,'\-]*)(.+?)(\s*)(-?\s*)$)"));
static F_APOSTROPHE: LazyLock<Regex> = LazyLock::new(|| re(r"(\bF)(')([A-zÀ-ž]*\b)"));
static SPLIT_UPPER: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(\s*[.!?♪\-]\s*)").unwrap_or_else(|e| panic!("{e}")));

fn post_process(line: &str) -> String {
    let line = EMPTY_TAG.replace_all(line, "");
    EMPTY_LINE.replace_all(&line, "").into_owned()
}

/// Whether the subtitle is written in capitals (Sub-Zero's `detect_uppercase`).
pub fn mostly_uppercase(doc: &SubDoc) -> bool {
    let (mut entries, mut upper, mut lower) = (0, 0usize, 0usize);
    for event in &doc.events {
        let mut text = event.text.trim().to_string();
        if HI_FULL_ENTRY.replace_all(&text, "").trim().is_empty() {
            continue;
        }
        for rule in HI.iter().take(3) {
            text = rule.run(&text);
        }
        if text.trim().is_empty() {
            continue;
        }
        upper += text.chars().filter(|c| c.is_uppercase()).count();
        lower += text.chars().filter(|c| c.is_lowercase()).count();
        entries += 1;
        if entries >= 50 {
            break;
        }
    }
    let total = upper + lower;
    total > 0 && upper > 100 && upper * 100 / total >= 90
}

/// Each sentence capitalised: what is left of an all-capitals subtitle.
pub fn capitalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in SPLIT_UPPER.find_iter(text) {
        out.push_str(&capitalize_part(&text[last..m.start()]));
        out.push_str(m.as_str());
        last = m.end();
    }
    out.push_str(&capitalize_part(&text[last..]));
    out
}

fn capitalize_part(part: &str) -> String {
    let mut chars = part.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect(),
        None => String::new(),
    }
}

/// The text without emoji and pictographs.
pub fn remove_emoji(text: &str) -> String {
    text.chars()
        .filter(|c| {
            let u = *c as u32;
            !(matches!(u, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0xFE0F | 0x200D | 0x2B00..=0x2BFF | 0xE0020..=0xE007F)
                && !matches!(u, 0x266A | 0x266B))
        })
        .collect()
}

/// What happened to an entry.
enum Outcome {
    Keep(String),
    Drop,
}

fn ocr_line(line: &str, table: &OcrTable) -> String {
    let mut line = F_APOSTROPHE.replace_all(line, "${1}${3}").into_owned();
    if let Some(fixed) = table.whole_lines.get(line.trim()) {
        line = fixed.clone();
    }
    for replacer in
        [&table.whole_words, &table.begin_lines, &table.end_lines, &table.partial_lines].into_iter().flatten()
    {
        line = replacer.apply(&line);
    }
    for (from, to) in &table.partial_words_always {
        line = line.replace(from.as_str(), to);
    }
    line
}

fn modify_line(
    line: &str,
    entry: &str,
    mods: &[ModId],
    language: &str,
    uppercase: bool,
    ocr: Option<&OcrTable>,
) -> Option<Outcome> {
    let mut line = line.trim().to_string();
    let mut hi_used = false;
    for id in mods {
        match id {
            ModId::OcrFixes => {
                if let Some(table) = ocr {
                    line = post_process(&ocr_line(&line, table));
                }
            }
            ModId::RemoveHi => {
                hi_used = true;
                if HI_FULL_ENTRY.replace_all(entry, "").trim().is_empty() {
                    return Some(Outcome::Drop);
                }
                for rule in HI.iter().filter(|r| r.applies(language, uppercase)) {
                    line = rule.run(&line);
                    if line.is_empty() {
                        break;
                    }
                }
                line = post_process(&line);
            }
            ModId::Common => {
                for rule in COMMON.iter().filter(|r| r.applies(language, uppercase)) {
                    line = rule.run(&line);
                    if line.is_empty() {
                        break;
                    }
                }
                line = post_process(&line);
            }
            ModId::ReverseRtl => {
                line = RTL.replace_all(&line, "${5}${4}${3}${2}").into_owned();
            }
            _ => {}
        }
        if line.trim().is_empty() {
            return None;
        }
    }
    if hi_used {
        line = HI_MUSIC_ONLY.replace_all(&line, "").into_owned();
        if line.trim().is_empty() {
            return None;
        }
        if MUSIC_SYMBOL.is_match(entry).unwrap_or(false) {
            let removed = HI_MUSIC_ENTRY.replace_all(entry, "");
            if removed.trim().is_empty() {
                return Some(Outcome::Drop);
            }
        }
    }
    Some(Outcome::Keep(line))
}

/// Takes `events` as the document's, unless that would leave nothing to show: a subtitle of
/// sound descriptions alone would become an empty file, and its text would be lost.
pub fn keep_if_shown(doc: &mut SubDoc, events: Vec<Event>) {
    if events.iter().any(|e| !e.comment && !e.is_empty()) {
        doc.events = events;
    }
}

/// Runs the line modifications over every event, dropping events that end up empty.
pub fn apply_line_mods(
    doc: &mut SubDoc,
    mods: &[ModId],
    language: Option<&Language>,
    uppercase: bool,
    ocr: Option<std::sync::Arc<OcrTable>>,
) {
    let code = language.map(|l| l.official_code3()).unwrap_or("");
    let ocr = ocr.as_deref();
    let mut kept = Vec::with_capacity(doc.events.len());
    for mut event in doc.events.iter().cloned() {
        let entry = event.text.trim().to_string();
        if entry.is_empty() {
            continue;
        }
        let split: Vec<&str> = entry.split('\n').collect();
        if split.len() > 10 {
            kept.push(event);
            continue;
        }
        let mut lines: Vec<String> = Vec::new();
        let (mut start_tags, mut end_tags) = (Vec::new(), Vec::new());
        let mut dropped = false;
        for raw in &split {
            let mut line = raw.trim().to_string();
            if line.is_empty() {
                continue;
            }
            let mut start_tag = String::new();
            let mut end_tag = String::new();
            if line.starts_with("{\\")
                && line.len() >= 5
                && line.is_char_boundary(5)
                && line.as_bytes()[4] == b'}'
            {
                start_tag = line[..5].to_string();
                line = line[5..].to_string();
            }
            let len = line.len();
            if len >= 5
                && line.is_char_boundary(len - 5)
                && line[len - 5..].starts_with("{\\")
                && line.ends_with('}')
            {
                end_tag = line[len - 5..].to_string();
                line.truncate(len - 5);
            }
            match modify_line(&line, &entry, mods, code, uppercase, ocr) {
                Some(Outcome::Drop) => {
                    dropped = true;
                    break;
                }
                None => continue,
                Some(Outcome::Keep(line)) => {
                    if !start_tag.is_empty() {
                        start_tags.push(start_tag.clone());
                    }
                    if !end_tag.is_empty() {
                        end_tags.push(end_tag.clone());
                    }
                    let cleaned =
                        EMPTY_TAG.replace_all(&format!("{start_tag}{line}{end_tag}"), "").trim().to_string();
                    if cleaned.is_empty() {
                        continue;
                    }
                    if cleaned.len() == 5
                        && cleaned.starts_with("{\\")
                        && cleaned.ends_with("0}")
                        && let Some(previous) = lines.pop()
                    {
                        lines.push(previous + &cleaned);
                        continue;
                    }
                    lines.push(cleaned);
                }
            }
        }
        if dropped || lines.is_empty() {
            continue;
        }
        let mut text = lines.join("\n");
        if start_tags.len() != end_tags.len() {
            let mut add_start = String::new();
            let mut add_end = String::new();
            for tag in &start_tags {
                let end = tag.replace('1', "0");
                if !end_tags.contains(&end)
                    && text.matches(tag.as_str()).count() > text.matches(end.as_str()).count()
                {
                    add_end.push_str(&end);
                }
            }
            for tag in &end_tags {
                let start = tag.replace('0', "1");
                if !start_tags.contains(&start)
                    && text.matches(tag.as_str()).count() > text.matches(start.as_str()).count()
                {
                    add_start.push_str(&start);
                }
            }
            text = format!("{add_start}{text}{add_end}");
        }
        event.text = text;
        kept.push(event);
    }
    keep_if_shown(doc, kept);
}
