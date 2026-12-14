//! Upstream's patterns are .NET regular expressions. This module compiles them with
//! fancy-regex while keeping what .NET gives the parser and Rust engines do not:
//!
//! * several groups may share a name; the name then stands for all of them,
//! * a group keeps every capture it made in a repetition (`Group.Captures`): the parser reads
//!   the first, the last and whether there were more than one,
//! * `IgnorePatternWhitespace` drops white space and comments outside character classes only,
//! * escapes of characters that are not special in .NET (`\<`, `\"`, `\/`) are literals,
//! * `\uXXXX` escapes and .NET's replacement syntax (`$1`, `${name}`, `$$`, `$&`).
//!
//! A pattern is read into a small tree, every capturing group is numbered, and a repeated
//! group that holds a capture is unrolled into a first copy and a repeated copy, so the first
//! and the last capture of the repetition land in different groups.

use std::collections::HashMap;

use fancy_regex::Regex;

/// The `RegexOptions` of an upstream pattern that change how it is read.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Opts {
    pub ignore_case: bool,
    pub whitespace: bool,
}

/// `RegexOptions.IgnoreCase`.
pub(crate) const I: Opts = Opts { ignore_case: true, whitespace: false };
/// No options: case-sensitive.
pub(crate) const CS: Opts = Opts { ignore_case: false, whitespace: false };
/// `RegexOptions.IgnoreCase | RegexOptions.IgnorePatternWhitespace`.
pub(crate) const IX: Opts = Opts { ignore_case: true, whitespace: true };
/// `RegexOptions.IgnorePatternWhitespace`, case-sensitive.
pub(crate) const X: Opts = Opts { ignore_case: false, whitespace: true };

/// One upstream pattern, compiled.
#[derive(Debug)]
pub(crate) struct NetRegex {
    regex: Option<Regex>,
    /// The .NET group name and the indexes of the compiled groups that capture for it.
    names: HashMap<String, Vec<usize>>,
    /// The .NET group number (unnamed groups, numbered first as .NET does) and its groups.
    numbers: HashMap<usize, Vec<usize>>,
}

/// A part of the input a group captured, with its byte offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cap<'t> {
    pub start: usize,
    pub end: usize,
    pub text: &'t str,
}

/// One match of a pattern.
#[derive(Debug, Clone)]
pub(crate) struct Caps<'r, 't> {
    re: &'r NetRegex,
    text: &'t str,
    spans: Vec<Option<(usize, usize)>>,
}

impl NetRegex {
    pub(crate) fn new(pattern: &str, opts: Opts) -> Self {
        let mut reader =
            Reader { chars: pattern.chars().collect(), pos: 0, x_mode: opts.whitespace, unnamed: 0 };
        let tree = reader.alternatives(false);
        let mut writer = Writer::default();
        if opts.ignore_case {
            writer.out.push_str("(?i)");
        }
        writer.alternatives(&tree);
        let regex = match Regex::new(&writer.out) {
            Ok(regex) => Some(regex),
            Err(error) => {
                tracing::error!(pattern, compiled = %writer.out, %error, "a release parser pattern does not compile");
                None
            }
        };
        Self { regex, names: writer.names, numbers: writer.numbers }
    }

    pub(crate) fn is_match(&self, text: &str) -> bool {
        self.regex.as_ref().is_some_and(|re| re.is_match(text).unwrap_or(false))
    }

    /// The first match (`Regex.Match`).
    pub(crate) fn captures<'r, 't>(&'r self, text: &'t str) -> Option<Caps<'r, 't>> {
        let re = self.regex.as_ref()?;
        let caps = re.captures(text).ok()??;
        Some(self.wrap(text, &caps))
    }

    /// Every match, left to right (`Regex.Matches`).
    pub(crate) fn captures_all<'r, 't>(&'r self, text: &'t str) -> Vec<Caps<'r, 't>> {
        let Some(re) = self.regex.as_ref() else {
            return Vec::new();
        };
        re.captures_iter(text).filter_map(Result::ok).map(|caps| self.wrap(text, &caps)).collect()
    }

    /// How many matches there are.
    pub(crate) fn count(&self, text: &str) -> usize {
        self.regex.as_ref().map_or(0, |re| re.find_iter(text).filter(Result::is_ok).count())
    }

    fn wrap<'r, 't>(&'r self, text: &'t str, caps: &fancy_regex::Captures<'t, str>) -> Caps<'r, 't> {
        let spans = (0..caps.len()).map(|i| caps.get(i).map(|m| (m.start(), m.end()))).collect();
        Caps { re: self, text, spans }
    }

    /// `Regex.Replace` with a .NET replacement pattern.
    pub(crate) fn replace(&self, text: &str, replacement: &str) -> String {
        self.replace_with(text, |caps| caps.expand(replacement))
    }

    /// `Regex.Replace` with a `MatchEvaluator`.
    pub(crate) fn replace_with(
        &self,
        text: &str,
        mut evaluator: impl FnMut(&Caps<'_, '_>) -> String,
    ) -> String {
        let matches = self.captures_all(text);
        if matches.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for caps in &matches {
            let whole = caps.whole();
            out.push_str(&text[last..whole.start]);
            out.push_str(&evaluator(caps));
            last = whole.end;
        }
        out.push_str(&text[last..]);
        out
    }

    /// `RegexReplace.TryReplace`: replaces, and says whether the pattern matched.
    pub(crate) fn try_replace(&self, text: &mut String, replacement: &str) -> bool {
        let matched = self.is_match(text);
        *text = self.replace(text, replacement);
        matched
    }

    /// `Regex.Split` of a pattern without capturing groups.
    pub(crate) fn split(&self, text: &str) -> Vec<String> {
        let mut parts = Vec::new();
        let mut last = 0;
        for caps in self.captures_all(text) {
            let whole = caps.whole();
            parts.push(text[last..whole.start].to_string());
            last = whole.end;
        }
        parts.push(text[last..].to_string());
        parts
    }
}

impl<'t> Caps<'_, 't> {
    fn span(&self, index: usize) -> Option<Cap<'t>> {
        let (start, end) = (*self.spans.get(index)?)?;
        Some(Cap { start, end, text: &self.text[start..end] })
    }

    /// The whole match.
    pub(crate) fn whole(&self) -> Cap<'t> {
        self.span(0).unwrap_or(Cap { start: 0, end: 0, text: "" })
    }

    fn collect(&self, indexes: Option<&Vec<usize>>) -> Vec<Cap<'t>> {
        let mut caps: Vec<Cap<'t>> =
            indexes.map(|ix| ix.iter().filter_map(|i| self.span(*i)).collect()).unwrap_or_default();
        caps.sort_by_key(|c| (c.start, c.end));
        caps
    }

    /// Every capture of the named group, in the order of the input (`Group.Captures`).
    pub(crate) fn all(&self, name: &str) -> Vec<Cap<'t>> {
        self.collect(self.re.names.get(name))
    }

    /// The last capture of the named group (`Group.Value`, `Group.Index`).
    pub(crate) fn get(&self, name: &str) -> Option<Cap<'t>> {
        self.all(name).pop()
    }

    /// Whether the named group captured anything (`Group.Success`).
    pub(crate) fn ok(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// The last capture of the named group, empty when it captured nothing.
    pub(crate) fn value(&self, name: &str) -> &'t str {
        self.get(name).map_or("", |c| c.text)
    }

    /// Where the named group's last capture ends, 0 when it captured nothing (`EndIndex()`).
    pub(crate) fn end_index(&self, name: &str) -> usize {
        self.get(name).map_or(0, |c| c.end)
    }

    /// The last capture of the numbered group (`Groups[n]`).
    pub(crate) fn number(&self, number: usize) -> Option<Cap<'t>> {
        if number == 0 {
            return Some(self.whole());
        }
        self.collect(self.re.numbers.get(&number)).pop()
    }

    /// Fills in a .NET replacement pattern.
    pub(crate) fn expand(&self, replacement: &str) -> String {
        let chars: Vec<char> = replacement.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c != '$' || i + 1 >= chars.len() {
                out.push(c);
                i += 1;
                continue;
            }
            let next = chars[i + 1];
            if next == '$' {
                out.push('$');
                i += 2;
            } else if next == '&' {
                out.push_str(self.whole().text);
                i += 2;
            } else if next == '{' {
                let close = chars[i + 2..].iter().position(|c| *c == '}').map(|p| p + i + 2);
                match close {
                    Some(close) => {
                        let name: String = chars[i + 2..close].iter().collect();
                        match name.parse::<usize>() {
                            Ok(number) => out.push_str(self.number(number).map_or("", |c| c.text)),
                            Err(_) => out.push_str(self.value(&name)),
                        }
                        i = close + 1;
                    }
                    None => {
                        out.push(c);
                        i += 1;
                    }
                }
            } else if next.is_ascii_digit() {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                let digits: String = chars[i + 1..j].iter().collect();
                let number = digits.parse::<usize>().unwrap_or(0);
                out.push_str(self.number(number).map_or("", |c| c.text));
                i = j;
            } else {
                out.push(c);
                i += 1;
            }
        }
        out
    }
}

/// A piece of a pattern.
#[derive(Debug, Clone)]
enum Node {
    /// Pattern text written out as it is: a literal, an escape, a class, an anchor or a flag.
    Text(String),
    /// `\k<name>`.
    Backref(String),
    Group {
        kind: GroupKind,
        alternatives: Vec<Vec<Node>>,
    },
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        lazy: bool,
    },
}

#[derive(Debug, Clone)]
enum GroupKind {
    /// A group that captures nothing, with its opening text: `(?:`, `(?=`, `(?<!`, `(?>`, `(?i:`.
    Plain(String),
    /// An unnamed capturing group and its .NET number.
    Unnamed(usize),
    Named(String),
}

impl GroupKind {
    fn is_lookbehind(&self) -> bool {
        matches!(self, GroupKind::Plain(open) if open == "(?<=" || open == "(?<!")
    }
}

/// Characters that keep their escape outside a class.
const META: &str = "\\.+*?()|[]{}^$#&-~";
/// Characters that keep their escape inside a class.
const CLASS_META: &str = "\\[]^-&~";

struct Reader {
    chars: Vec<char>,
    pos: usize,
    x_mode: bool,
    unnamed: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    /// Reads alternatives up to the closing `)` of a group (consumed) or the end.
    fn alternatives(&mut self, in_group: bool) -> Vec<Vec<Node>> {
        let mut alternatives = vec![Vec::new()];
        while let Some(c) = self.peek() {
            if self.x_mode && c.is_whitespace() {
                self.pos += 1;
                continue;
            }
            if self.x_mode && c == '#' {
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == '\n' {
                        break;
                    }
                }
                continue;
            }
            if c == '|' {
                self.pos += 1;
                alternatives.push(Vec::new());
                continue;
            }
            if c == ')' && in_group {
                self.pos += 1;
                return alternatives;
            }
            let Some(current) = alternatives.last_mut() else { break };
            match c {
                ')' => {
                    self.pos += 1;
                    current.push(Node::Text("\\)".to_string()));
                }
                '(' => {
                    self.pos += 1;
                    if let Some(node) = self.group() {
                        current.push(node);
                    }
                }
                '[' => {
                    let class = self.class();
                    current.push(Node::Text(class));
                }
                '\\' => {
                    let node = self.escape();
                    current.push(node);
                }
                '*' | '+' | '?' => {
                    self.pos += 1;
                    let (min, max) = match c {
                        '*' => (0, None),
                        '+' => (1, None),
                        _ => (0, Some(1)),
                    };
                    self.quantify(current, min, max);
                }
                '{' => match self.braces() {
                    Some((min, max, len)) => {
                        self.pos += len;
                        self.quantify(current, min, max);
                    }
                    None => {
                        self.pos += 1;
                        current.push(Node::Text("\\{".to_string()));
                    }
                },
                '}' | ']' => {
                    self.pos += 1;
                    current.push(Node::Text(format!("\\{c}")));
                }
                _ => {
                    self.pos += 1;
                    current.push(Node::Text(c.to_string()));
                }
            }
        }
        alternatives
    }

    /// Applies a quantifier to the last piece read, with its lazy `?`.
    fn quantify(&mut self, current: &mut Vec<Node>, min: u32, max: Option<u32>) {
        let lazy = self.peek() == Some('?');
        if lazy {
            self.pos += 1;
        }
        match current.pop() {
            Some(node) => current.push(Node::Repeat { node: Box::new(node), min, max, lazy }),
            None => current.push(Node::Text(String::new())),
        }
    }

    /// Reads `{n}`, `{n,}` or `{n,m}` at the current position: (min, max, length).
    fn braces(&self) -> Option<(u32, Option<u32>, usize)> {
        let rest: String = self.chars[self.pos..].iter().take_while(|c| **c != '}').collect();
        if self.chars.get(self.pos + rest.chars().count()) != Some(&'}') {
            return None;
        }
        let inner = &rest[1..];
        let len = rest.chars().count() + 1;
        let (min, max) = match inner.split_once(',') {
            None => {
                let n = inner.parse::<u32>().ok()?;
                (n, Some(n))
            }
            Some((lo, hi)) => {
                let lo = lo.parse::<u32>().ok()?;
                let hi = if hi.is_empty() { None } else { Some(hi.parse::<u32>().ok()?) };
                (lo, hi)
            }
        };
        Some((min, max, len))
    }

    fn name_until(&mut self, close: char) -> String {
        let mut name = String::new();
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == close {
                break;
            }
            name.push(c);
        }
        name
    }

    /// Reads a group after its `(`; `None` for a comment.
    fn group(&mut self) -> Option<Node> {
        if self.peek() != Some('?') {
            self.unnamed += 1;
            let number = self.unnamed;
            let alternatives = self.alternatives(true);
            return Some(Node::Group { kind: GroupKind::Unnamed(number), alternatives });
        }
        let kind = match (self.peek_at(1), self.peek_at(2)) {
            (Some(':'), _) => {
                self.pos += 2;
                GroupKind::Plain("(?:".to_string())
            }
            (Some('='), _) => {
                self.pos += 2;
                GroupKind::Plain("(?=".to_string())
            }
            (Some('!'), _) => {
                self.pos += 2;
                GroupKind::Plain("(?!".to_string())
            }
            (Some('>'), _) => {
                self.pos += 2;
                GroupKind::Plain("(?>".to_string())
            }
            (Some('<'), Some('=')) => {
                self.pos += 3;
                GroupKind::Plain("(?<=".to_string())
            }
            (Some('<'), Some('!')) => {
                self.pos += 3;
                GroupKind::Plain("(?<!".to_string())
            }
            (Some('<'), _) => {
                self.pos += 2;
                GroupKind::Named(self.name_until('>'))
            }
            (Some('\''), _) => {
                self.pos += 2;
                GroupKind::Named(self.name_until('\''))
            }
            (Some('P'), Some('<')) => {
                self.pos += 3;
                GroupKind::Named(self.name_until('>'))
            }
            (Some('#'), _) => {
                self.name_until(')');
                return None;
            }
            _ => {
                // Inline options: (?imnsx-imnsx) or (?imnsx-imnsx: ...).
                self.pos += 1;
                let mut flags = String::new();
                while let Some(c) = self.peek() {
                    if "imnsx-".contains(c) {
                        flags.push(c);
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                // Explicit capture and pattern white space are not carried over.
                let kept: String = flags.chars().filter(|c| "ims-".contains(*c)).collect();
                let kept = kept.trim_end_matches('-').to_string();
                match self.peek() {
                    Some(')') => {
                        self.pos += 1;
                        if kept.is_empty() {
                            return Some(Node::Text(String::new()));
                        }
                        return Some(Node::Text(format!("(?{kept})")));
                    }
                    _ => {
                        self.pos += 1;
                        if kept.is_empty() {
                            GroupKind::Plain("(?:".to_string())
                        } else {
                            GroupKind::Plain(format!("(?{kept}:"))
                        }
                    }
                }
            }
        };
        let alternatives = self.alternatives(true);
        Some(Node::Group { kind, alternatives })
    }

    /// Reads hex digits for `\u` and `\x`.
    fn hex(&mut self, count: usize) -> Option<u32> {
        let digits: String = self.chars[self.pos..].iter().take(count).collect();
        if digits.chars().count() != count || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        self.pos += count;
        u32::from_str_radix(&digits, 16).ok()
    }

    /// Reads an escape outside a class, at its `\`.
    fn escape(&mut self) -> Node {
        self.pos += 1;
        let Some(c) = self.peek() else {
            return Node::Text("\\\\".to_string());
        };
        self.pos += 1;
        match c {
            'k' if matches!(self.peek(), Some('<') | Some('\'')) => {
                let close = if self.peek() == Some('<') { '>' } else { '\'' };
                self.pos += 1;
                Node::Backref(self.name_until(close))
            }
            'u' => match self.hex(4) {
                Some(code) => Node::Text(format!("\\x{{{code:X}}}")),
                None => Node::Text("u".to_string()),
            },
            'x' => match self.hex(2) {
                Some(code) => Node::Text(format!("\\x{{{code:X}}}")),
                None => Node::Text("x".to_string()),
            },
            'p' | 'P' => {
                let mut text = format!("\\{c}");
                if self.peek() == Some('{') {
                    text.push_str(
                        &self.name_until('}').chars().chain(std::iter::once('}')).collect::<String>(),
                    );
                }
                Node::Text(text)
            }
            ' ' => Node::Text(" ".to_string()),
            _ if c.is_ascii_punctuation() => {
                if META.contains(c) {
                    Node::Text(format!("\\{c}"))
                } else {
                    Node::Text(c.to_string())
                }
            }
            _ => Node::Text(format!("\\{c}")),
        }
    }

    /// Reads a character class at its `[` and writes it for fancy-regex.
    fn class(&mut self) -> String {
        self.pos += 1;
        let mut out = String::from("[");
        if self.peek() == Some('^') {
            out.push('^');
            self.pos += 1;
        }
        if self.peek() == Some(']') {
            out.push_str("\\]");
            self.pos += 1;
        }
        while let Some(c) = self.peek() {
            self.pos += 1;
            match c {
                ']' => {
                    out.push(']');
                    return out;
                }
                '\\' => {
                    let Some(e) = self.peek() else { break };
                    self.pos += 1;
                    match e {
                        'u' => match self.hex(4) {
                            Some(code) => out.push_str(&format!("\\x{{{code:X}}}")),
                            None => out.push('u'),
                        },
                        'x' => match self.hex(2) {
                            Some(code) => out.push_str(&format!("\\x{{{code:X}}}")),
                            None => out.push('x'),
                        },
                        'p' | 'P' => {
                            out.push('\\');
                            out.push(e);
                            if self.peek() == Some('{') {
                                out.push_str(&self.name_until('}'));
                                out.push('}');
                            }
                        }
                        ' ' => out.push(' '),
                        _ if e.is_ascii_punctuation() => {
                            if CLASS_META.contains(e) {
                                out.push('\\');
                            }
                            out.push(e);
                        }
                        _ => {
                            out.push('\\');
                            out.push(e);
                        }
                    }
                }
                '[' | '&' | '~' => {
                    out.push('\\');
                    out.push(c);
                }
                '-' if self.peek() == Some('-') => out.push_str("\\-"),
                _ => out.push(c),
            }
        }
        out.push(']');
        out
    }
}

#[derive(Default)]
struct Writer {
    out: String,
    groups: usize,
    names: HashMap<String, Vec<usize>>,
    numbers: HashMap<usize, Vec<usize>>,
    lookbehind: usize,
}

impl Writer {
    fn alternatives(&mut self, alternatives: &[Vec<Node>]) {
        for (i, alternative) in alternatives.iter().enumerate() {
            if i > 0 {
                self.out.push('|');
            }
            for node in alternative {
                self.node(node);
            }
        }
    }

    fn node(&mut self, node: &Node) {
        match node {
            Node::Text(text) => self.out.push_str(text),
            Node::Backref(name) => match self.names.get(name).and_then(|g| g.last()) {
                Some(group) => self.out.push_str(&format!("(?:\\{group})")),
                // .NET fails a reference to a group that does not exist.
                None => self.out.push_str("(?!)"),
            },
            Node::Group { kind, alternatives } => {
                let lookbehind = kind.is_lookbehind();
                match kind {
                    // Nothing reads captures made inside a lookbehind; they are left out so
                    // the lookbehind can run on the delegated engines.
                    GroupKind::Unnamed(_) | GroupKind::Named(_) if self.lookbehind > 0 => {
                        self.out.push_str("(?:")
                    }
                    GroupKind::Plain(open) => self.out.push_str(open),
                    GroupKind::Unnamed(number) => {
                        self.groups += 1;
                        self.numbers.entry(*number).or_default().push(self.groups);
                        self.out.push('(');
                    }
                    GroupKind::Named(name) => {
                        self.groups += 1;
                        self.names.entry(name.clone()).or_default().push(self.groups);
                        self.out.push('(');
                    }
                }
                if lookbehind {
                    self.lookbehind += 1;
                }
                self.alternatives(alternatives);
                if lookbehind {
                    self.lookbehind -= 1;
                }
                self.out.push(')');
            }
            Node::Repeat { node, min, max, lazy } => {
                let many = max.is_none_or(|m| m > 1);
                if many && self.lookbehind == 0 && captures(node) {
                    self.unroll(node, *min, *max, *lazy);
                } else {
                    self.atom(node);
                    self.out.push_str(&quantifier(*min, *max, *lazy));
                }
            }
        }
    }

    /// Writes a piece so that a quantifier after it applies to all of it.
    fn atom(&mut self, node: &Node) {
        match node {
            Node::Text(text) if text.chars().count() > 1 && !is_single_atom(text) => {
                self.out.push_str("(?:");
                self.out.push_str(text);
                self.out.push(')');
            }
            _ => self.node(node),
        }
    }

    /// `X{min,max}` as a first copy of X and a repeated copy, so both ends of the repetition
    /// keep their captures.
    fn unroll(&mut self, node: &Node, min: u32, max: Option<u32>, lazy: bool) {
        let rest_max = max.map(|m| m.saturating_sub(1));
        if min == 0 {
            self.out.push_str("(?:");
            self.atom(node);
            self.rest(node, 0, rest_max, lazy);
            self.out.push_str(")?");
            if lazy {
                self.out.push('?');
            }
        } else {
            self.atom(node);
            self.rest(node, min - 1, rest_max, lazy);
        }
    }

    fn rest(&mut self, node: &Node, min: u32, max: Option<u32>, lazy: bool) {
        if max == Some(0) {
            return;
        }
        self.out.push_str("(?:");
        self.atom(node);
        self.out.push(')');
        self.out.push_str(&quantifier(min, max, lazy));
    }
}

/// Whether a written text is one atom a quantifier can follow directly.
fn is_single_atom(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    match chars.first() {
        Some('\\') => {
            // \d, \., \x{...}, \p{..}
            chars.len() == 2 || (chars.len() > 2 && matches!(chars[1], 'x' | 'p' | 'P') && chars[2] == '{')
        }
        Some('[') => chars.last() == Some(&']'),
        _ => chars.len() == 1,
    }
}

fn quantifier(min: u32, max: Option<u32>, lazy: bool) -> String {
    let base = match (min, max) {
        (1, Some(1)) => return String::new(),
        (0, None) => "*".to_string(),
        (1, None) => "+".to_string(),
        (0, Some(1)) => "?".to_string(),
        (n, None) => format!("{{{n},}}"),
        (n, Some(m)) if n == m => format!("{{{n}}}"),
        (n, Some(m)) => format!("{{{n},{m}}}"),
    };
    if lazy { format!("{base}?") } else { base }
}

/// Whether a piece holds a capturing group.
fn captures(node: &Node) -> bool {
    match node {
        Node::Text(_) | Node::Backref(_) => false,
        Node::Group { kind, alternatives } => {
            matches!(kind, GroupKind::Unnamed(_) | GroupKind::Named(_))
                || alternatives.iter().flatten().any(captures)
        }
        Node::Repeat { node, .. } => captures(node),
    }
}
