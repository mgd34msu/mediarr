//! .NET regular expressions, as definitions write them, on fancy-regex: the pattern syntax is
//! translated where the two differ, and replacements are expanded the .NET way (`$1`, `${name}`,
//! `$$`, `$&`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub use fancy_regex::Regex;

/// Unicode blocks .NET names with `Is`, as the script that fills them.
fn block_to_script(name: &str) -> Option<&'static str> {
    Some(match name {
        "IsCyrillic" | "IsCyrillicSupplement" => "Cyrillic",
        "IsCJKUnifiedIdeographs" | "IsCJKUnifiedIdeographsExtensionA" => "Han",
        "IsGreek" | "IsGreekandCoptic" => "Greek",
        "IsArabic" => "Arabic",
        "IsHebrew" => "Hebrew",
        "IsThai" => "Thai",
        "IsHiragana" => "Hiragana",
        "IsKatakana" => "Katakana",
        "IsHangulSyllables" => "Hangul",
        "IsBasicLatin" => return None,
        _ => return None,
    })
}

/// Translates a .NET pattern to the syntax fancy-regex reads.
pub fn translate(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len() + 8);
    let mut i = 0;
    let mut in_class = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            let Some(&next) = chars.get(i + 1) else {
                out.push_str("\\\\");
                break;
            };
            match next {
                'p' | 'P' if chars.get(i + 2) == Some(&'{') => {
                    let end = chars[i + 3..].iter().position(|x| *x == '}').map(|p| i + 3 + p);
                    if let Some(end) = end {
                        let name: String = chars[i + 3..end].iter().collect();
                        let name = if name.starts_with("Is") {
                            match block_to_script(&name) {
                                Some(script) => script.to_string(),
                                None if name == "IsBasicLatin" => {
                                    out.push_str(if next == 'p' { r"[\x00-\x7F]" } else { r"[^\x00-\x7F]" });
                                    i = end + 1;
                                    continue;
                                }
                                None => name,
                            }
                        } else {
                            name
                        };
                        out.push('\\');
                        out.push(next);
                        out.push('{');
                        out.push_str(&name);
                        out.push('}');
                        i = end + 1;
                        if in_class && chars.get(i) == Some(&'-') && chars.get(i + 1) != Some(&']') {
                            out.push_str("\\-");
                            i += 1;
                        }
                        continue;
                    }
                    out.push('\\');
                    out.push(next);
                }
                'Z' if !in_class => out.push_str(r"(?=\n?\z)"),
                // Escaped characters that mean nothing special in either syntax are written
                // plainly: `\<` and `\>` are word boundaries in the regex crate.
                '_' | '\'' | '"' | '%' | '@' | '!' | '`' | ',' | ';' | ':' | '=' | '/' | '<' | '>' => {
                    out.push(next)
                }
                _ => {
                    out.push('\\');
                    out.push(next);
                }
            }
            i += 2;
            // In .NET a `-` after a class shorthand in a set is a plain `-`.
            if in_class
                && matches!(next, 's' | 'S' | 'd' | 'D' | 'w' | 'W')
                && chars.get(i) == Some(&'-')
                && chars.get(i + 1) != Some(&']')
            {
                out.push_str("\\-");
                i += 1;
            }
            continue;
        }
        if in_class {
            if c == ']' {
                in_class = false;
            }
            // `[` inside a class is literal in .NET; the regex crate reads it as a nested class.
            if c == '[' {
                out.push_str("\\[");
            } else if (c == '&' || c == '~' || c == '-') && chars.get(i + 1) == Some(&c) {
                // `&&`, `~~` and `--` are set operations in the regex crate, literal in .NET.
                out.push('\\');
                out.push(c);
            } else {
                out.push(c);
            }
            i += 1;
            continue;
        }
        if c == '[' {
            in_class = true;
            out.push('[');
            i += 1;
            if chars.get(i) == Some(&'^') {
                out.push('^');
                i += 1;
            }
            // A `]` first in a class is literal.
            if chars.get(i) == Some(&']') {
                out.push_str("\\]");
                i += 1;
            }
            continue;
        }
        if c == '(' && chars.get(i + 1) == Some(&'?') {
            // (?'name' ... ) and (?<name> ... ) as (?P<name> ... ).
            if chars.get(i + 2) == Some(&'\'')
                && let Some(end) = chars[i + 3..].iter().position(|x| *x == '\'').map(|p| i + 3 + p)
            {
                let name: String = chars[i + 3..end].iter().collect();
                out.push_str("(?P<");
                out.push_str(&name);
                out.push('>');
                i = end + 1;
                continue;
            }
            if chars.get(i + 2) == Some(&'<')
                && !matches!(chars.get(i + 3), Some('=') | Some('!'))
                && let Some(end) = chars[i + 3..].iter().position(|x| *x == '>').map(|p| i + 3 + p)
            {
                let name: String = chars[i + 3..end].iter().collect();
                out.push_str("(?P<");
                out.push_str(&name);
                out.push('>');
                i = end + 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

type Cache = Mutex<HashMap<String, Result<Arc<Regex>, String>>>;

fn cache() -> &'static Cache {
    static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A .NET pattern compiled, from a cache shared by all indexers.
pub fn compile(pattern: &str) -> Result<Arc<Regex>, String> {
    if let Ok(cache) = cache().lock()
        && let Some(found) = cache.get(pattern)
    {
        return found.clone();
    }
    let compiled = fancy_regex::RegexBuilder::new(&translate(pattern))
        .backtrack_limit(1_000_000)
        .build()
        .map(Arc::new)
        .map_err(|e| e.to_string());
    if let Ok(mut cache) = cache().lock() {
        if cache.len() > 4096 {
            cache.clear();
        }
        cache.insert(pattern.to_string(), compiled.clone());
    }
    compiled
}

#[derive(Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Group(usize),
    Named(String),
    Whole,
    Before,
    After,
    Input,
    Last,
}

/// Parses a .NET replacement against the groups of a pattern.
fn parse_replacement(re: &Regex, replacement: &str) -> Vec<Piece> {
    let names: Vec<Option<&str>> = re.capture_names().collect();
    let groups = names.len();
    let chars: Vec<char> = replacement.chars().collect();
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut i = 0;
    let flush = |text: &mut String, pieces: &mut Vec<Piece>| {
        if !text.is_empty() {
            pieces.push(Piece::Text(std::mem::take(text)));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if c != '$' || i + 1 >= chars.len() {
            text.push(c);
            i += 1;
            continue;
        }
        let next = chars[i + 1];
        match next {
            '$' => {
                text.push('$');
                i += 2;
            }
            '&' => {
                flush(&mut text, &mut pieces);
                pieces.push(Piece::Whole);
                i += 2;
            }
            '`' => {
                flush(&mut text, &mut pieces);
                pieces.push(Piece::Before);
                i += 2;
            }
            '\'' => {
                flush(&mut text, &mut pieces);
                pieces.push(Piece::After);
                i += 2;
            }
            '_' => {
                flush(&mut text, &mut pieces);
                pieces.push(Piece::Input);
                i += 2;
            }
            '+' => {
                flush(&mut text, &mut pieces);
                pieces.push(Piece::Last);
                i += 2;
            }
            '{' => {
                let end = chars[i + 2..].iter().position(|x| *x == '}').map(|p| i + 2 + p);
                let Some(end) = end else {
                    text.push('$');
                    i += 1;
                    continue;
                };
                let name: String = chars[i + 2..end].iter().collect();
                if let Ok(n) = name.parse::<usize>()
                    && n < groups
                {
                    flush(&mut text, &mut pieces);
                    pieces.push(Piece::Group(n));
                    i = end + 1;
                } else if names.contains(&Some(name.as_str())) {
                    flush(&mut text, &mut pieces);
                    pieces.push(Piece::Named(name));
                    i = end + 1;
                } else {
                    text.push('$');
                    i += 1;
                }
            }
            d if d.is_ascii_digit() => {
                // The longest run of digits that still names a group.
                let mut j = i + 1;
                let mut best: Option<(usize, usize)> = None;
                let mut n = 0usize;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    n = n.saturating_mul(10).saturating_add(chars[j] as usize - '0' as usize);
                    if n < groups {
                        best = Some((n, j + 1));
                    } else {
                        break;
                    }
                    j += 1;
                }
                match best {
                    Some((n, after)) => {
                        flush(&mut text, &mut pieces);
                        pieces.push(Piece::Group(n));
                        i = after;
                    }
                    None => {
                        text.push('$');
                        i += 1;
                    }
                }
            }
            _ => {
                text.push('$');
                i += 1;
            }
        }
    }
    flush(&mut text, &mut pieces);
    pieces
}

/// `Regex.Replace(input, replacement)`: every match replaced.
pub fn replace_all(re: &Regex, input: &str, replacement: &str) -> String {
    let pieces = parse_replacement(re, replacement);
    let mut out = String::with_capacity(input.len());
    let mut last = 0;
    for caps in re.captures_iter(input) {
        let Ok(caps) = caps else { break };
        let Some(whole) = caps.get(0) else { continue };
        out.push_str(&input[last..whole.start()]);
        for piece in &pieces {
            match piece {
                Piece::Text(t) => out.push_str(t),
                Piece::Group(n) => out.push_str(caps.get(*n).map_or("", |m| m.as_str())),
                Piece::Named(n) => out.push_str(caps.name(n).map_or("", |m| m.as_str())),
                Piece::Whole => out.push_str(whole.as_str()),
                Piece::Before => out.push_str(&input[..whole.start()]),
                Piece::After => out.push_str(&input[whole.end()..]),
                Piece::Input => out.push_str(input),
                Piece::Last => {
                    let last_group = (1..caps.len()).rev().find_map(|i| caps.get(i));
                    out.push_str(last_group.map_or("", |m| m.as_str()));
                }
            }
        }
        last = whole.end();
    }
    out.push_str(&input[last..]);
    out
}

/// The first group of the first match, or nothing (the `regexp` filter).
pub fn first_group(re: &Regex, input: &str) -> String {
    match re.captures(input) {
        Ok(Some(caps)) => caps.get(1).map_or(String::new(), |m| m.as_str().to_string()),
        _ => String::new(),
    }
}
