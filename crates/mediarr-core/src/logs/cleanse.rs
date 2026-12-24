//! Removal of secrets from text before it is logged.
//!
//! Log files get attached to bug reports and read over shoulders. API keys, passwords,
//! tracker passkeys, webhook addresses and the name in a home directory path must not be in
//! them. The first rules are those of Sonarr's `CleanseLogMessage`, in the same order, and its
//! test corpus passes against them.
//!
//! Upstream's rules name the keys they know. After them come this application's own rules,
//! which go by what a name says instead: a value is removed when the name it is given under
//! contains one of the words in [`SECRET_WORDS`], in every form a name and a value are written
//! in ([`OWN_RULES`]), and the name and password in front of the host of an address are
//! removed whatever they are.
//!
//! The upstream rules are written for a pattern language with lookaround, which the `regex`
//! crate leaves out to guarantee linear running time. Each such rule is expressed here with
//! what the crate has:
//!
//! - text a rule only looks at before the match (`behind`) or after it (`ahead`) is a named
//!   group, and matching resumes so that the next match may use that text again;
//! - a condition in the middle of a rule is checked in code on each candidate match;
//! - where upstream's `$` appears, the end of the text or a final line break is accepted, as
//!   upstream's `$` does.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use regex::{Captures, Regex};

/// What a secret is replaced by.
pub const REMOVED: &str = "(removed)";

/// A condition on a candidate match that the pattern itself cannot state.
enum Check {
    None,
    /// The secret must not begin with `rss`: that is a feed address, handled by the next rule.
    NotFeedPath,
    /// A key ending in `token` is left alone when it reads `usetoken` or `get_token`.
    TokenKey,
    /// The match holds one or more `key=secret` pairs; the pattern here finds each secret.
    Pairs(Regex),
    /// The name the value is given under must say that it is a secret.
    SecretName,
    /// What follows the word is not a word of an ordinary sentence about it.
    NotProse,
}

struct Rule {
    regex: Regex,
    /// Indexes of the groups that hold a secret, in the order they appear in the pattern.
    secrets: Vec<usize>,
    /// Whether the pattern starts with a `behind` group.
    behind: bool,
    check: Check,
    /// A byte every match contains; text without it is not searched at all.
    needs: Option<u8>,
}

impl Rule {
    fn new(pattern: &str, needs: Option<u8>, check: Check) -> Self {
        let regex = compile(pattern);
        let secrets = regex
            .capture_names()
            .enumerate()
            .filter(|(_, name)| name.is_some_and(|n| n.starts_with("secret")))
            .map(|(index, _)| index)
            .collect();
        let behind = regex.capture_names().flatten().any(|n| n == "behind");
        Self { regex, secrets, behind, check, needs }
    }

    /// The text with this rule's secrets replaced, or `None` when the rule found nothing.
    fn apply(&self, text: &str) -> Option<String> {
        if let Some(byte) = self.needs
            && !text.as_bytes().contains(&byte)
        {
            return None;
        }
        let mut out = String::new();
        // Everything before this position is already in `out`.
        let mut copied = 0;
        // The next match may not begin before this position.
        let mut resume = 0;
        let mut spans: Vec<Range<usize>> = Vec::new();
        while resume <= text.len() {
            // The character a rule looks behind at may be the last one of the previous match.
            let from = if self.behind && resume > 0 && text.is_char_boundary(resume - 1) {
                resume - 1
            } else {
                resume
            };
            let Some(found) = self.regex.captures_at(text, from) else { break };
            let Some(whole) = found.get(0) else { break };
            spans.clear();
            let next = if self.secrets_of(&found, text, &mut spans) {
                for span in &spans {
                    out.push_str(&text[copied..span.start]);
                    out.push_str(REMOVED);
                    copied = span.end;
                }
                found.name("ahead").map_or(whole.end(), |ahead| ahead.start())
            } else {
                following_boundary(text, whole.start())
            };
            // Every pattern consumes text past its `behind` group, so this always moves on;
            // the comparison is here so that a mistake in a pattern cannot loop forever.
            if next <= resume {
                resume = following_boundary(text, resume);
            } else {
                resume = next;
            }
        }
        if copied == 0 {
            return None;
        }
        out.push_str(&text[copied..]);
        Some(out)
    }

    /// Collects where the secrets of a candidate match are. False when the match does not
    /// count after all.
    fn secrets_of(&self, found: &Captures<'_>, text: &str, spans: &mut Vec<Range<usize>>) -> bool {
        match &self.check {
            Check::None => {}
            Check::NotFeedPath => {
                let secret = self.secrets.first().and_then(|index| found.get(*index));
                if secret.is_some_and(|s| starts_with_ignoring_case(s.as_str(), "rss")) {
                    return false;
                }
            }
            Check::TokenKey => {
                if let Some(token) = found.name("token") {
                    let before = &text[..token.start()];
                    if ends_with_ignoring_case(before, "use") || ends_with_ignoring_case(before, "get_") {
                        return false;
                    }
                }
            }
            Check::SecretName => {
                if !found.name("name").is_some_and(|name| names_a_secret(name.as_str())) {
                    return false;
                }
            }
            Check::NotProse => {
                let secret = self.secrets.first().and_then(|index| found.get(*index));
                if secret.is_some_and(|s| PROSE.iter().any(|word| s.as_str().eq_ignore_ascii_case(word))) {
                    return false;
                }
            }
            Check::Pairs(each) => {
                let Some(pairs) = found.name("pairs") else { return false };
                let inner = pairs.as_str();
                let mut at = 0;
                while at < inner.len() {
                    let Some(pair) = each.captures_at(inner, at) else { break };
                    let Some(secret) = pair.name("secret") else { break };
                    spans.push(pairs.start() + secret.start()..pairs.start() + secret.end());
                    at = pair.name("ahead").map_or(inner.len(), |ahead| ahead.start()).max(secret.end());
                }
                return !spans.is_empty();
            }
        }
        spans.extend(self.secrets.iter().filter_map(|index| found.get(*index)).map(|group| group.range()));
        !spans.is_empty()
    }
}

/// Words that follow "Bearer" in sentences about tokens.
const PROSE: [&str; 8] =
    ["token", "tokens", "auth", "authentication", "authorization", "scheme", "challenge", "header"];

fn compile(pattern: &str) -> Regex {
    // The patterns are fixed text in this file, and every one of them is run by the tests.
    Regex::new(pattern)
        .unwrap_or_else(|error| panic!("log cleansing pattern {pattern:?} is invalid: {error}"))
}

/// The first character boundary after `index`.
fn following_boundary(text: &str, index: usize) -> usize {
    let mut next = index + 1;
    while next < text.len() && !text.is_char_boundary(next) {
        next += 1;
    }
    next
}

fn starts_with_ignoring_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len() && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn ends_with_ignoring_case(text: &str, suffix: &str) -> bool {
    text.len() >= suffix.len()
        && text.as_bytes()[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let rule = |pattern: &str, needs: u8| Rule::new(pattern, Some(needs), Check::None);
    vec![
        // Addresses: credentials in the query string.
        rule(
            r#"(?i)(?P<behind>[?&])(?:apikey|token|passkey|auth|authkey|user|uid|api|[a-z_]*apikey|account|passwd|key)=(?P<secret>[^&="]+?)(?P<ahead>[ "&=]|\n?\z)"#,
            b'=',
        ),
        rule(
            r"(?i)(?P<behind>[?&])[^=]*?(?:username|password)=(?P<secret>[^&=]+?)(?P<ahead>[ &]|\n?\z)",
            b'=',
        ),
        // Addresses: credentials in the path.
        Rule::new(
            r"(?i)rss(?:24h)?\.torrentleech\.org/(?P<secret>[0-9a-z]+)",
            Some(b'/'),
            Check::NotFeedPath,
        ),
        rule(r"(?i)torrentleech\.org/rss/download/[0-9]+/(?P<secret>[0-9a-z]+)", b'/'),
        Rule::new(
            r"(?i)iptorrents\.com/[/a-z0-9?&;]*?(?P<pairs>(?:[?&;](?:u|tp)=[^&=;]+?)+)(?P<ahead>[ ;&]|\n?\z)",
            Some(b'='),
            Check::Pairs(compile(r"(?i)[?&;](?:u|tp)=(?P<secret>[^&=;]+?)(?P<ahead>[?&;](?:u|tp)=|\z)")),
        ),
        rule(r"/fetch/[a-z0-9]{32}/(?P<secret>[a-z0-9]{32})", b'/'),
        rule(r"(?i)getnzb.*?[?&]r=(?P<secret>[^&=]+?)(?P<ahead>[ &]|\n?\z)", b'='),
        // Any `…token=`, `…username=` or `…password=`, wherever it stands.
        Rule::new(
            r"(?i)\b\w*?(?:(?P<token>token)|username|passwo?rd)=(?P<secret>[^&=]+?)(?P<ahead>[ &;]|\n?\z)",
            Some(b'='),
            Check::TokenKey,
        ),
        rule(r"(?i)-hd.me/torrent/[a-z0-9-]\.[0-9]+\.(?P<secret>[0-9a-z]+)", b'/'),
        // Tracker announce keys, plain or percent-encoded as download clients report them.
        Rule::new(
            r"(?i)announce(?:\.php)?(?:/|%2f|%3fpasskey%3d)(?P<secret>[a-z0-9]{16,})|(?P<secret2>[a-z0-9]{16,})(?:/|%2f)announce",
            None,
            Check::None,
        ),
        // The account name in a home directory path.
        rule(r#"(?i)C:\\Users\\(?P<secret>[^"]+?)(?:\\|\n?\z)"#, b'\\'),
        rule(r#"(?i)/(?:home|Users)/(?P<secret>[^/"]+?)(?:/|\n?\z)"#, b'/'),
        // NZBGet configuration.
        rule(
            r#"(?i)"Name"\s*:\s*"[^"]*(?:username|password)"\s*,\s*"Value"\s*:\s*"(?P<secret>(?:\\.|[^"\\])+?)""#,
            b'"',
        ),
        // SABnzbd configuration. A quote with a backslash in front is part of the value.
        rule(
            r#"(?i)"[^"]*(?:username|password|api_?key|nzb_key)"\s*:\s*"(?P<secret>(?:\\.|[^"\\])+?)""#,
            b'"',
        ),
        rule(r#"(?i)"email_(?:account|to|from|pwd)"\s*:\s*"(?P<secret>(?:\\.|[^"\\])+?)""#, b'"'),
        // uTorrent settings.
        rule(r#"(?i)\["[a-z._]*(?:username|password)",\d,"(?P<secret>[^"]+?)""#, b'"'),
        rule(r#"(?i)\["(?:boss_key|boss_key_salt|proxy\.proxy)",\d,"(?P<secret>[^"]+?)""#, b'"'),
        // Deluge login call.
        rule(r#"(?i)auth.login\("(?P<secret>[^"]+?)""#, b'"'),
        // BroadcastheNet calls and download addresses.
        rule(r#"(?i)"?method"?\s*:\s*"(?:getTorrents)",\s*"?params"?\s*:\s*\[\s*"(?P<secret>[^"]+?)""#, b'"'),
        rule(r#"(?i)getTorrents\("(?P<secret>[^"]+?)""#, b'"'),
        rule(
            r#"(?i)(?P<behind>[?&])(?:authkey|torrent_pass)=(?P<secret>[^&=]+?)(?P<ahead>["&]|\n?\z)"#,
            b'=',
        ),
        // Plex.
        rule(
            r"(?i)(?P<behind>[?&])(?:X-Plex-Client-Identifier|X-Plex-Token)=(?P<secret>[^&=]+?)(?P<ahead>[ &]|\n?\z)",
            b'=',
        ),
        // Notifiarr webhooks. Upstream names its own application in the path; this application
        // stands in for all of them, so each of their names is accepted, and its own.
        rule(
            r"(?i)api/v[0-9]/notification/(?:sonarr|radarr|lidarr|prowlarr|mediarr)/(?P<secret>[\w-]+)",
            b'/',
        ),
        // Discord webhooks, under the service's present name and its former one.
        rule(r"(?i)discord(?:app)?\.com/api/webhooks/(?:(?P<secret>[\w-]+)/)?(?P<secret2>[\w-]+)", b'/'),
        // Telegram bot addresses, with or without a method after the token.
        rule(r"(?i)api\.telegram\.org/bot(?P<id>[\d]+):(?P<secret>[\w-]+)", b'/'),
        // Slack webhooks.
        rule(
            r"(?i)hooks\.slack\.com/services/(?P<secret>[\w-]+)/(?P<secret2>[\w-]+)/(?P<secret3>[\w-]+)",
            b'/',
        ),
        // Trackers that put the account's key into the path (Prowlarr's rules). BeyondHD's
        // is the one its API is asked at.
        rule(r"(?i)beyond-hd\.[a-z]+/api/torrents/(?P<secret>[a-z0-9]+)", b'/'),
        rule(r"(?i)beyond-hd\.[a-z]+/torrent/download/[\w-]+\.[0-9]+\.(?P<secret>[a-z0-9]+)", b'/'),
        rule(r"(?i)sharewood\.[a-z]{2,3}/api/(?P<secret>[a-z0-9]{16,})/", b'/'),
        // Download addresses of UNIT3D, of the AvistaZ family and of AnimeBytes, and the
        // same shapes on other sites.
        rule(r"(?i)/torrent/download/[0-9]+\.(?P<secret>[a-z0-9]{16,})", b'/'),
        rule(
            r"(?i)(?:avistaz|exoticaz|cinemaz|privatehd)\.[a-z]{2,3}/rss/download/(?P<secret>[^&=/\s]+)/(?P<secret2>[^&=/\s]+?)\.torrent",
            b'/',
        ),
        rule(r"(?i)/rss/download/[0-9]+/(?P<secret>[a-z0-9]{16,})\.torrent", b'/'),
        rule(r"(?i)/torrent/[0-9]+/download/(?P<secret>[a-z0-9]{16,})", b'/'),
        // NZBGet takes its name and password as the first part of the path. The slash in
        // front is not the one before a host, which may be followed by a port.
        rule(
            r#"(?i)(?P<behind>\A|[^/:])/(?P<secret>[^/\s"'?:]+):(?P<secret2>[^/\s"'?]+)/(?:jsonrpc|jsonprpc|xmlrpc)"#,
            b':',
        ),
        // Keys in a query under short names: `r` as Newznab feeds give it, `pass`, `pid`.
        rule(r"(?i)(?P<behind>[?&])r=(?P<secret>[a-f0-9]{16,})", b'='),
        rule(r#"(?i)(?P<behind>[?&]|: )(?:pass|pwd|pid)=(?P<secret>[^&="\s]+?)(?P<ahead>[ "&]|\n?\z)"#, b'='),
        // A token sent as a bearer, wherever it is quoted.
        Rule::new(r"\bBearer[ \t]+(?P<secret>[A-Za-z0-9._~+/=-]{3,})", None, Check::NotProse),
    ]
});

/// Words that make a name the name of a secret, wherever in the name they stand and however
/// the name is capitalised: `client_secret`, `X-Api-Key`, `refreshToken`, `PGPASSWORD`,
/// `session_id`. Written as a pattern; words made of two parts are accepted joined, or with a
/// dash, an underscore or a space between the parts.
const SECRET_WORDS: &str = "secret|token|passwo?rd|passwd|(?:api|pass|auth|rss|private)[-_ ]?key|authorization|cookie|session|credential";

static SECRET_WORD: LazyLock<Regex> = LazyLock::new(|| compile(&format!("(?i){SECRET_WORDS}")));

/// Whether a value given under this name is a secret because of the name alone.
///
/// A name that reads `usetoken` or `get_token` is a switch that mentions a token, not one,
/// as in upstream's rule for tokens.
pub(super) fn names_a_secret(name: &str) -> bool {
    SECRET_WORD.find_iter(name).any(|word| {
        let before = &name[..word.start()];
        let switch = word.as_str().eq_ignore_ascii_case("token")
            && (ends_with_ignoring_case(before, "use") || ends_with_ignoring_case(before, "get_"));
        !switch
    })
}

/// This application's own rules, applied after upstream's.
static OWN_RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    // A name: the characters names are written with, around one of the words, starting
    // where a word starts. A candidate that is refused is tried again one character on; the
    // boundary keeps that from finding `token` inside `usetoken`. Between quotes a name is
    // everything up to the closing quote.
    let name = format!(r"\b(?P<name>[\w.-]*(?:{SECRET_WORDS})[\w.-]*)");
    let quoted = format!(r#"(?P<name>[^"\\]*(?:{SECRET_WORDS})[^"\\]*)"#);
    let by_name = |pattern: String, needs: u8| Rule::new(&pattern, Some(needs), Check::SecretName);
    vec![
        // The name and password in front of the host of an address: `scheme://name:password@host`.
        Rule::new(r#"(?i)\b[a-z][a-z0-9+.-]*://(?P<secret>[^/?#\s"'<>]+)@"#, Some(b'@'), Check::None),
        // A JSON member, and the same inside a JSON string, where every quote has a backslash.
        by_name(
            format!(
                r#"(?i)"{quoted}"\s*:\s*(?:"(?P<secret>(?:[^"\\]|\\.)+)"|(?P<secret2>-?[0-9][0-9.eE+-]*))"#
            ),
            b'"',
        ),
        by_name(format!(r#"(?i)\\"{quoted}\\"\s*:\s*\\"(?P<secret>[^"\\]+)\\""#), b'"'),
        // `name=value`: a parameter of an address, a part of a connection string, a setting.
        // The value ends at a space, `&` or `;`, or at its closing quote. `==` and `=>`
        // compare and point; they give nothing a value.
        by_name(
            format!(
                r#"(?i){name}[ \t]*=[ \t]*(?:"(?P<secret>[^"]+)"|'(?P<secret2>[^']+)'|(?P<secret3>[^&\s;"'=>][^&\s;"']*))"#
            ),
            b'=',
        ),
        // `password:value` with nothing in between. Only for names that end in the word, so
        // that a place in a file such as `secrets.rs:12` is left alone.
        by_name(
            r#"(?i)\b(?P<name>[\w-]*(?:passwo?rd|passwd|api[-_]?key)):(?P<secret>[^\s:"'/\\,;&()\[\]{}<>][^\s"',;&)\]}<>]*)"#
                .to_string(),
            b':',
        ),
        // `Name: value`, as a header is written: the value is the rest of the line, or what
        // is between quotes when it is quoted.
        by_name(format!(r#"(?i){name}:[ \t]+(?:"(?P<secret>[^"]+)"|(?P<secret2>[^\s"][^\r\n]*))"#), b':'),
    ]
});

/// A remote address after `from` or after an authentication event other than a failed one.
static REMOTE_ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    compile(r"(?:Auth-(?P<kind>\w+) ip|from) (?P<address>\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3})")
});

/// Removes secrets from a log message.
///
/// Credentials are replaced by [`REMOVED`]. The middle of a public IPv4 address that follows
/// `from` or a successful authentication event is replaced by `*.*`; addresses of failed
/// attempts stay whole, because they are what a person reading the log is looking for.
pub fn cleanse(text: &str) -> String {
    if text.trim().is_empty() {
        return text.to_string();
    }
    let mut current = Cow::Borrowed(text);
    for rule in RULES.iter().chain(OWN_RULES.iter()) {
        if let Some(changed) = rule.apply(&current) {
            current = Cow::Owned(changed);
        }
    }
    if let Some(changed) = mask_remote_addresses(&current) {
        current = Cow::Owned(changed);
    }
    current.into_owned()
}

/// Removes secrets from the value of a named field.
///
/// A value is cleansed as text of its own, which catches addresses and the like. A value can
/// also be a secret only because of its name (`password = hunter2`). When the name says so
/// ([`names_a_secret`]), the value is removed whole, whatever it is made of; yes, no and
/// nothing are not secrets and stay. For the names upstream's rules know in one position
/// only, the rules are asked: name and value are put to them the two ways they are written
/// in messages, as a query parameter and as a JSON member, and a value they remove in either
/// form is removed whole.
pub(super) fn cleanse_field(name: &str, value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    // As parameters of an address `user` and `key` hold an account and a key. As fields of a
    // record they say who did something and what something is called.
    let asks_rules = !matches!(name, "user" | "key");
    if names_a_secret(name) && !matches!(value, Value::Bool(_) | Value::Null) {
        return Value::String(REMOVED.to_string());
    }
    match value {
        Value::String(text) => {
            let text = cleanse(&text);
            if text.is_empty() {
                return Value::String(text);
            }
            // The value on its own may hold something the rules replace on every pass. Only
            // what the name adds counts, so the comparison is with the value cleansed alone.
            let alone = cleanse(&text);
            let by_name = asks_rules
                && (cleanse(&format!("?{name}={text}")) != format!("?{name}={alone}")
                    || cleanse(&format!("\"{name}\":\"{text}\"")) != format!("\"{name}\":\"{alone}\""));
            Value::String(if by_name { REMOVED.to_string() } else { text })
        }
        Value::Number(number) => {
            let probe = format!("?{name}={number}");
            if !asks_rules || cleanse(&probe) == probe {
                Value::Number(number)
            } else {
                Value::String(REMOVED.to_string())
            }
        }
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|item| cleanse_field(name, item)).collect())
        }
        Value::Object(members) => Value::Object(
            members
                .into_iter()
                .map(|(key, member)| {
                    let member = cleanse_field(&key, member);
                    (key, member)
                })
                .collect(),
        ),
        other => other,
    }
}

fn mask_remote_addresses(text: &str) -> Option<String> {
    // An address is written with dots.
    if !text.as_bytes().contains(&b'.') {
        return None;
    }
    let mut out = String::new();
    let mut copied = 0;
    let mut resume = 0;
    while resume <= text.len() {
        let Some(found) = REMOTE_ADDRESS.captures_at(text, resume) else { break };
        let (Some(whole), Some(address)) = (found.get(0), found.name("address")) else { break };
        let failed = found.name("kind").is_some_and(|kind| {
            kind.as_str().ends_with("Failure") || kind.as_str().ends_with("Unauthorized")
        });
        if failed {
            resume = following_boundary(text, whole.start());
            continue;
        }
        let parts: Vec<&str> = address.as_str().split('.').collect();
        if let Some(octets) = parse_ipv4(&parts)
            && !is_local(octets)
        {
            out.push_str(&text[copied..address.start()]);
            out.push_str(parts[0]);
            out.push_str(".*.*.");
            out.push_str(parts[3]);
            copied = address.end();
        }
        resume = whole.end().max(following_boundary(text, resume));
    }
    if copied == 0 {
        return None;
    }
    out.push_str(&text[copied..]);
    Some(out)
}

/// Reads the four parts of a dotted address the way upstream's platform does: a part with a
/// leading zero is octal. Anything that is not an address stays as it is in the message.
fn parse_ipv4(parts: &[&str]) -> Option<[u8; 4]> {
    if parts.len() != 4 {
        return None;
    }
    let mut octets = [0u8; 4];
    for (octet, part) in octets.iter_mut().zip(parts) {
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *octet = if part.len() > 1 && part.starts_with('0') {
            u8::from_str_radix(part, 8).ok()?
        } else {
            part.parse().ok()?
        };
    }
    Some(octets)
}

/// Loopback, link-local and private ranges: addresses that identify nobody outside the
/// network the application runs in.
fn is_local(octets: [u8; 4]) -> bool {
    match octets {
        [127, ..] | [10, ..] | [169, 254, ..] | [192, 168, ..] => true,
        [172, second, ..] => (16..=31).contains(&second),
        _ => false,
    }
}
