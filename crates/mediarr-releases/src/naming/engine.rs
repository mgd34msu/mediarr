//! The token engine: finds the tokens of a format and replaces each by what its handler
//! gives, as upstream's `ReplaceTokens` and `ReplaceToken` do.

use std::collections::HashMap;

use super::config::NamingConfig;
use super::text;
use crate::kind::ReleaseKind;

/// The regular expressions upstream names formats and tokens with.
pub mod patterns {
    use std::sync::LazyLock;

    fn re(pattern: &str) -> regex::Regex {
        regex::Regex::new(pattern)
            .unwrap_or_else(|e| panic!("naming pattern {pattern:?} does not compile: {e}"))
    }

    fn fancy(pattern: &str) -> fancy_regex::Regex {
        fancy_regex::Regex::new(pattern)
            .unwrap_or_else(|e| panic!("naming pattern {pattern:?} does not compile: {e}"))
    }

    pub fn matches(regex: &regex::Regex, text: &str) -> bool {
        regex.is_match(text)
    }

    pub fn fancy_matches(regex: &fancy_regex::Regex, text: &str) -> bool {
        regex.is_match(text).unwrap_or(false)
    }

    /// Radarr's token: an optional `{imdb-` or `{edition-` tag around it, a prefix and a
    /// suffix of separators and brackets, `Word` or `Word<sep>Word`, and `:format`.
    pub static MOVIE_TOKEN: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        fancy(
            r"(?i)(?P<tag>\{(?P<tagprefix>[-{ ._\[(]*)(?:imdb(?:id)?-|edition-))?\{(?P<prefix>[-{ ._\[(]*)(?P<token>(?:[a-z0-9]+)(?:(?P<separator>[- ._]+)(?:[a-z0-9]+))?)(?::(?P<customFormat>[ ,a-z0-9|+-]+(?<![- ])))?(?P<suffix>[-} ._)\]]*)\}",
        )
    });

    /// Sonarr's token, with `{{` and `}}` as escaped braces.
    pub static EPISODE_TOKEN: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        fancy(
            r"(?i)(?P<escaped>\{\{|\}\})|\{(?P<prefix>[- ._\[(]*)(?P<token>(?:[a-z0-9]+)(?:(?P<separator>[- ._]+)(?:[a-z0-9]+))?)(?::(?P<customFormat>[ ,a-z0-9+-]+(?<![- ])))?(?P<suffix>[- ._)\]]*)\}",
        )
    });

    /// Lidarr's token, with `{{` and `}}` as escaped braces.
    pub static MUSIC_TOKEN: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        fancy(
            r"(?i)(?P<escaped>\{\{|\}\})|\{(?P<prefix>[- ._\[(]*)(?P<token>(?:[a-z0-9]+)(?:(?P<separator>[- ._]+)(?:[a-z0-9]+))?)(?::(?P<customFormat>[ a-z0-9+-]+(?<![- ])))?(?P<suffix>[- ._)\]]*)\}",
        )
    });

    pub static RELEASE_YEAR: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)\{[-{ ._\[(]*Release[- ._]Year[-} ._)\]]*\}"));
    pub static MOVIE_TITLE: LazyLock<regex::Regex> = LazyLock::new(|| {
        re(r"(?i)\{Movie[- ._](?:Clean)?(?:OriginalTitle|Title(?:The)?)(?::[a-z0-9|-]+)?\}")
    });
    pub static ORIGINAL_TOKEN: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)\{Original[- ._](?:Title|Filename)\}"));
    pub static DEPRECATED_MOVIE_FOLDER_TOKENS: LazyLock<regex::Regex> = LazyLock::new(|| {
        re(
            r"(?i)\{[- ._\[\(]?(?:Original[- ._](?:Title|Filename)|Release[- ._]Group|Edition[- ._]Tags|Quality[- ._](?:Full|Title|Proper|Real)|MediaInfo[- ._](?:Video|VideoCodec|VideoBitDepth|Audio|AudioCodec|AudioChannels|AudioLanguages|AudioLanguagesAll|SubtitleLanguages|SubtitleLanguagesAll|3D|Simple|Full|VideoDynamicRange|VideoDynamicRangeType))[- ._\]\)]?\}",
        )
    });

    pub static EPISODE: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)(?P<episode>\{episode(?::0+)?\})"));
    pub static SEASON: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?i)(?P<season>\{season(?::0+)?\})"));
    pub static ABSOLUTE: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)(?P<absolute>\{absolute(?::0+)?\})"));
    /// `S{season}E{episode}` and its forms, with the separators around it. Upstream names
    /// both separators `separator`; the one after wins when both are there.
    pub static SEASON_EPISODE_PATTERN: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        fancy(
            r"(?i)(?P<separator1>(?<=\})[- ._]+?)?(?P<seasonEpisode>s?\{season(?::0+)?\}(?P<episodeSeparator>[- ._]?[ex])(?P<episode>\{episode(?::0+)?\}))(?P<separator2>[- ._]+?(?=\{))?",
        )
    });
    pub static ABSOLUTE_EPISODE_PATTERN: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        fancy(
            r"(?i)(?P<separator1>(?<=\})[- ._]+?)?(?P<absolute>\{absolute(?::0+)?\})(?P<separator2>[- ._]+?(?=\{))?",
        )
    });
    pub static AIR_DATE: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?i)\{Air(\s|\W|_)Date\}"));
    pub static SERIES_TITLE: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)\{Series[- ._](Clean)?Title(The)?(Without)?(Year)?(?::[0-9-]+)?\}"));
    pub static SEASON_FOLDER: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?i)(\{season(:\d+)?\})"));

    pub static TRACK: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?i)(?P<track>\{track(?::0+)?\})"));
    pub static MEDIUM: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?i)(?P<medium>\{medium(?::0+)?\})"));
    pub static ARTIST_NAME: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)\{Artist[- ._](Clean)?Name(The)?(?::[0-9-]+)?\}"));
    pub static ALBUM_TITLE: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)\{Album[- ._](Clean)?Title(The)?(?::[0-9-]+)?\}"));
    pub static TRACK_TITLE: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"(?i)\{Track[- ._](Clean)?Title(?::[0-9-]+)?\}"));
}

/// One token found in a format.
#[derive(Debug, Clone, Default)]
pub struct TokenMatch {
    /// Radarr's `{imdb-` or `{edition-` around the token.
    pub tag: String,
    pub prefix: String,
    pub separator: String,
    pub suffix: String,
    pub token: String,
    /// What follows the colon: a length, a filter, a number format, language codes.
    pub custom_format: Option<String>,
}

impl TokenMatch {
    /// The value used when the token has nothing, unless it has a prefix or suffix
    /// (upstream's `DefaultValue`).
    pub fn default_value(&self, value: &str) -> String {
        if self.prefix.is_empty() && self.suffix.is_empty() { value.to_string() } else { String::new() }
    }

    pub fn format(&self) -> Option<&str> {
        self.custom_format.as_deref()
    }
}

/// What a token is replaced by: `None` keeps the token as it is written.
pub type Handler<'a> = Box<dyn Fn(&TokenMatch) -> Option<String> + 'a>;

/// The handlers of one name, by token, compared as upstream compares tokens: without case,
/// spaces, underscores and punctuation (`{Movie Title}`, `{movie.title}`, `{MOVIE_TITLE}`).
#[derive(Default)]
pub struct Handlers<'a> {
    map: HashMap<String, Handler<'a>>,
}

impl std::fmt::Debug for Handlers<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handlers").field("tokens", &self.map.len()).finish()
    }
}

/// Upstream's `FileNameBuilderTokenEqualityComparer.SimplifyToken`.
pub fn simplify_token(token: &str) -> String {
    token.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

impl<'a> Handlers<'a> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the handler of a token, given as upstream writes it (`{Movie Title}`).
    pub fn set(&mut self, token: &str, handler: impl Fn(&TokenMatch) -> Option<String> + 'a) {
        self.map.insert(simplify_token(token), Box::new(handler));
    }

    /// Sets a handler that always gives a value.
    pub fn value(&mut self, token: &str, handler: impl Fn(&TokenMatch) -> String + 'a) {
        self.set(token, move |m| Some(handler(m)));
    }

    /// Sets a token to a fixed text.
    pub fn text(&mut self, token: &str, value: impl Into<String>) {
        let value = value.into();
        self.set(token, move |_| Some(value.clone()));
    }

    fn get(&self, token: &str) -> Option<&Handler<'a>> {
        self.map.get(&simplify_token(token))
    }
}

/// The token syntax of a kind: Radarr's, Sonarr's or Lidarr's.
fn token_regex(kind: ReleaseKind) -> &'static fancy_regex::Regex {
    match kind {
        ReleaseKind::Movie => &patterns::MOVIE_TOKEN,
        ReleaseKind::Episode => &patterns::EPISODE_TOKEN,
        ReleaseKind::Music => &patterns::MUSIC_TOKEN,
    }
}

/// The tokens of a format, as found.
pub fn find_tokens(kind: ReleaseKind, pattern: &str) -> Vec<TokenMatch> {
    token_regex(kind)
        .captures_iter(pattern)
        .map_while(Result::ok)
        .filter(|c| c.name("escaped").is_none())
        .map(|c| token_match(&c))
        .collect()
}

fn token_match(c: &fancy_regex::Captures<'_, str>) -> TokenMatch {
    let group = |name: &str| c.name(name).map_or(String::new(), |m| m.as_str().to_string());
    let custom = group("customFormat");
    TokenMatch {
        tag: group("tag"),
        prefix: group("prefix"),
        separator: group("separator"),
        suffix: group("suffix"),
        token: group("token"),
        custom_format: (!custom.trim().is_empty()).then_some(custom),
    }
}

/// Replaces every match of a fancy regular expression by what `replace` makes of it. A
/// match the engine gives up on ends the replacing; the rest of the text stays as it is.
pub fn replace_fancy(
    regex: &fancy_regex::Regex,
    text: &str,
    mut replace: impl FnMut(&fancy_regex::Captures<'_, str>) -> String,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for caps in regex.captures_iter(text) {
        let Ok(caps) = caps else { break };
        let Some(whole) = caps.get(0) else { continue };
        out.push_str(&text[last..whole.start()]);
        out.push_str(&replace(&caps));
        last = whole.end();
    }
    out.push_str(&text[last..]);
    out
}

/// Upstream's `ReplaceTokens`: every token of `pattern` replaced. With `escape`, escaped
/// braces stay escaped and braces in replacements are escaped, for a second pass.
pub fn replace_tokens(
    kind: ReleaseKind,
    pattern: &str,
    handlers: &Handlers<'_>,
    config: &NamingConfig,
    escape: bool,
) -> String {
    replace_fancy(token_regex(kind), pattern, |caps| replace_token(caps, handlers, config, escape))
}

fn replace_token(
    caps: &fancy_regex::Captures<'_, str>,
    handlers: &Handlers<'_>,
    config: &NamingConfig,
    escape: bool,
) -> String {
    let whole = caps.get(0).map_or("", |m| m.as_str());
    if caps.name("escaped").is_some() {
        if escape {
            return whole.to_string();
        }
        return if whole == "{{" { "{".into() } else { "}".into() };
    }
    let token = token_match(caps);
    let replacement = match handlers.get(&token.token) {
        Some(handler) => handler(&token),
        None => Some(String::new()),
    };
    let Some(replacement) = replacement else {
        // The handler keeps the token for a later pass.
        return whole.to_string();
    };
    let mut replacement = replacement.trim().to_string();
    let letters = || token.token.chars().filter(|c| c.is_alphabetic());
    if letters().all(char::is_lowercase) {
        replacement = replacement.to_lowercase();
    } else if letters().all(char::is_uppercase) {
        replacement = replacement.to_uppercase();
    }
    if !token.separator.trim().is_empty() {
        replacement = replacement.replace(' ', &token.separator);
    }
    replacement = text::clean_file_name(&replacement, config);
    if !replacement.trim().is_empty() {
        replacement = format!("{}{}{}{}", token.tag, token.prefix, replacement, token.suffix);
    }
    if escape {
        replacement = replacement.replace('{', "{{").replace('}', "}}");
    }
    replacement
}
