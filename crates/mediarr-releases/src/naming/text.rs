//! Title forms and the cleaning of names, as upstream's `FileNameBuilder` makes them.

use std::sync::LazyLock;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use super::config::{ColonReplacement, NamingConfig};
use crate::kind::ReleaseKind;

fn re(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).unwrap_or_else(|e| panic!("naming pattern {pattern:?} does not compile: {e}"))
}

fn fancy(pattern: &str) -> fancy_regex::Regex {
    fancy_regex::Regex::new(pattern)
        .unwrap_or_else(|e| panic!("naming pattern {pattern:?} does not compile: {e}"))
}

/// Sonarr's and Radarr's `ScenifyRemoveChars`.
static SCENIFY_REMOVE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy(
        r#"(?i)(?<=\s)(,|<|>|\/|\\|;|:|'|"|\||`|’|~|!|\?|@|$|%|^|\*|-|_|=){1}(?=\s)|('|`|’|:|\?|,)(?=(?:(?:s|m|t|ve|ll|d|re)\s)|\s|$)|(\(|\)|\[|\]|\{|\})"#,
    )
});

/// Lidarr's `ScenifyRemoveChars`.
static SCENIFY_REMOVE_MUSIC: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy(
        r#"(?i)(?<=\s)(,|<|>|\/|\\|;|:|'|"|\||`|~|!|\?|@|$|%|^|\*|-|_|=){1}(?=\s)|('|:|\?|,)(?=(?:(?:s|m)\s)|\s|$)|(\(|\)|\[|\]|\{|\})"#,
    )
});

static TITLE_PREFIX: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"(?i)^(The|An|A) (.*?)((?: *\([^)]+\))*)$"));
static YEAR_SUFFIX: LazyLock<regex::Regex> = LazyLock::new(|| re(r"\(\d{4}\)$"));
static RESERVED_DEVICE_NAMES: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"(?i)^(?:aux|com[1-9]|con|lpt[1-9]|nul|prn)\."));
static TRIM_SEPARATORS: LazyLock<regex::Regex> = LazyLock::new(|| re(r"[- ._]+$"));
/// Sonarr's `MultiPartCleanupRegex`: `(1)` or `Part 1` at the end of an episode title.
static MULTI_PART_EPISODE: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"(?i)(?::?\s?(?:\(\d+\)|(Part|Pt\.?)\s?\d+))$"));
/// Lidarr's `MultiPartCleanupRegex`.
static MULTI_PART_TRACK: LazyLock<regex::Regex> =
    LazyLock::new(|| re(r"(?i)(?:\(\d+\)|(Part|Pt\.?)\s?\d+)$"));

/// Characters a file name cannot hold, and what they become when illegal characters are
/// replaced (upstream's `BadCharacters` and `GoodCharacters`).
pub const BAD_CHARACTERS: [(char, &str); 8] =
    [('\\', "+"), ('/', "+"), ('<', ""), ('>', ""), ('?', "!"), ('*', "-"), ('|', ""), ('"', "")];

/// Letters with their accents removed (upstream's `RemoveDiacritics`).
pub fn remove_diacritics(text: &str) -> String {
    text.nfd().filter(|c| !is_combining_mark(*c)).nfc().collect()
}

/// A title made safe for a scene name: `&` becomes `and`, `/` a space, and punctuation goes
/// (upstream's `CleanTitle`; Radarr and Lidarr also remove accents).
pub fn clean_title(kind: ReleaseKind, title: &str) -> String {
    let title = title.replace('&', "and").replace('/', " ");
    let remove = match kind {
        ReleaseKind::Music => &*SCENIFY_REMOVE_MUSIC,
        _ => &*SCENIFY_REMOVE,
    };
    let title = remove.replace_all(&title, "").into_owned();
    match kind {
        ReleaseKind::Episode => title,
        _ => remove_diacritics(&title),
    }
}

/// A leading article moved to the end: `The Title (2010)` becomes `Title, The (2010)`.
pub fn title_the(title: &str) -> String {
    if title.trim().is_empty() {
        return String::new();
    }
    TITLE_PREFIX.replace(title, "$2, $1$3").into_owned()
}

/// [`clean_title`] of [`title_the`].
pub fn clean_title_the(kind: ReleaseKind, title: &str) -> String {
    if title.trim().is_empty() {
        return String::new();
    }
    if let Some(c) = TITLE_PREFIX.captures(title) {
        let part = |i: usize| c.get(i).map_or("", |m| m.as_str());
        return format!("{}, {}{}", clean_title(kind, part(2)).trim(), part(1), clean_title(kind, part(3)));
    }
    clean_title(kind, title)
}

/// The title with its year, `Title (2010)`, unless the year is unknown or already there.
pub fn title_year(title: &str, year: i32) -> String {
    if year == 0 || YEAR_SUFFIX.is_match(title) {
        return title.to_string();
    }
    format!("{title} ({year})")
}

/// [`clean_title_the`] followed by the year.
pub fn clean_title_the_year(kind: ReleaseKind, title: &str, year: i32) -> String {
    if year == 0 {
        return clean_title_the(kind, title);
    }
    if let Some(m) = YEAR_SUFFIX.find(title) {
        let before = title[..m.start()].trim();
        let written = m.as_str().trim_matches(|c| c == '(' || c == ')');
        return format!("{} {written}", clean_title_the(kind, before));
    }
    format!("{} {year}", clean_title_the(kind, title))
}

/// The title without a `(2010)` at its end.
pub fn title_without_year(title: &str) -> String {
    YEAR_SUFFIX.replace(title, "").into_owned()
}

/// Where the year at the end of the title begins, with the space before it, or the end of the
/// title when it has none.
pub fn year_at_end(title: &str) -> usize {
    static YEAR_AT_END: LazyLock<regex::Regex> = LazyLock::new(|| re(r" (?:\(\d{4}\)|\d{4})$"));
    YEAR_AT_END.find(title).map_or(title.len(), |m| m.start())
}

/// The first letter or digit of the title among its first two characters, upper case and
/// without accent, or `_`.
pub fn title_first_character(title: &str) -> String {
    for c in title.chars().take(2) {
        if c.is_alphanumeric() {
            let upper: String = c.to_uppercase().collect();
            return remove_diacritics(&upper).chars().next().map_or_else(|| "_".to_string(), String::from);
        }
    }
    "_".to_string()
}

/// A text made fit for a file name with the user's colon and illegal character settings
/// (upstream's `CleanFileName`).
pub fn clean_file_name(name: &str, config: &NamingConfig) -> String {
    let mut result = if config.replace_illegal_characters {
        match config.colon_replacement {
            ColonReplacement::Smart => name.replace(": ", " - ").replace(':', "-"),
            ColonReplacement::Delete => name.replace(':', ""),
            ColonReplacement::Dash => name.replace(':', "-"),
            ColonReplacement::SpaceDash => name.replace(':', " -"),
            ColonReplacement::SpaceDashSpace => name.replace(':', " - "),
            ColonReplacement::Custom => name.replace(':', &config.custom_colon_replacement),
        }
    } else {
        name.replace(':', "")
    };
    for (bad, good) in BAD_CHARACTERS {
        result = result.replace(bad, if config.replace_illegal_characters { good } else { "" });
    }
    result.trim_start_matches([' ', '.']).trim_end_matches(' ').to_string()
}

/// A text made fit for a file name with upstream's default settings.
pub fn clean_file_name_default(name: &str) -> String {
    clean_file_name(name, &NamingConfig::default_for(ReleaseKind::Movie))
}

/// Upstream's `FileNameCleanupRegex` (`([- ._])(\1)+`): a run of one separator becomes one.
pub fn collapse_separators(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last: Option<char> = None;
    for c in name.chars() {
        if matches!(c, '-' | ' ' | '.' | '_') && last == Some(c) {
            continue;
        }
        last = Some(c);
        out.push(c);
    }
    out
}

/// Separators at the end removed.
pub fn trim_separators(name: &str) -> String {
    TRIM_SEPARATORS.replace(name, "").into_owned()
}

/// A folder name: runs of separators collapsed, spaces and dots trimmed.
pub fn clean_folder_name(name: &str) -> String {
    collapse_separators(name).trim_matches([' ', '.']).to_string()
}

/// A name starting with a reserved Windows device name (`con.`, `aux.`) gets `_` for the dot.
pub fn replace_reserved_device_names(name: &str) -> String {
    RESERVED_DEVICE_NAMES.replace(name, |c: &regex::Captures<'_>| c[0].replace('.', "_")).into_owned()
}

/// `(1)` or `Part 1` removed from the end of an episode or track title.
pub fn cleanup_multi_part(kind: ReleaseKind, title: &str) -> String {
    let regex = if kind == ReleaseKind::Music { &*MULTI_PART_TRACK } else { &*MULTI_PART_EPISODE };
    regex.replace(title, "").trim().to_string()
}

/// The length a `:30` or `:-30` format gives: 0 when there is none.
pub fn max_length(format: Option<&str>) -> i64 {
    format.and_then(|f| f.trim().parse::<i64>().ok()).unwrap_or(0)
}

/// The first `n` characters of the text.
fn first_chars(text: &str, n: usize) -> &str {
    text.char_indices().nth(n).map_or(text, |(i, _)| &text[..i])
}

/// The last `n` characters of the text.
fn last_chars(text: &str, n: usize) -> &str {
    let count = text.chars().count();
    if n >= count {
        return text;
    }
    text.char_indices().nth(count - n).map_or(text, |(i, _)| &text[i..])
}

/// The text cut to the length of the format: `:30` keeps the start and ends with
/// `{ellipsis}`, `:-30` keeps the end and starts with it (upstream's `Truncate`).
pub fn truncate(input: &str, format: Option<&str>) -> String {
    if input.trim().is_empty() {
        return String::new();
    }
    let max = max_length(format);
    let length = input.chars().count() as i64;
    if max == 0 || length <= max.abs() {
        return input.to_string();
    }
    let keep = usize::try_from(max.abs() - 3).unwrap_or(0);
    if max < 0 {
        let tail = last_chars(input, keep).trim_start_matches([' ', '.']);
        return format!("{{ellipsis}}{tail}");
    }
    let head = first_chars(input, keep).trim_end_matches([' ', '.']);
    format!("{head}{{ellipsis}}")
}

/// The longest start of the text whose UTF-8 length is at most `max` bytes.
pub fn truncate_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A number written with a .NET number format: `00` pads to two digits, `D3` to three;
/// anything else writes the number as it is.
pub fn format_number(value: i32, format: Option<&str>) -> String {
    let Some(format) = format.map(str::trim).filter(|f| !f.is_empty()) else {
        return value.to_string();
    };
    let width = if format.chars().all(|c| c == '0') {
        format.len()
    } else if let Some(digits) = format.strip_prefix(['D', 'd']) {
        digits.parse::<usize>().unwrap_or(0)
    } else {
        0
    };
    if value < 0 { format!("-{:0width$}", value.unsigned_abs()) } else { format!("{value:0width$}") }
}

/// Upstream's `ReplaceNumberToken`: `{season:00}` written for the value.
pub fn replace_number_token(token: &str, value: i32) -> String {
    let inner = token.trim_matches(['{', '}']);
    format_number(value, inner.split_once(':').map(|(_, f)| f))
}

/// The file name of a path without its extension (upstream's `GetFileNameWithoutExtension`).
pub fn file_stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

/// Edition tags in title case, with ordinals lower case and `IMAX`, `3D`, `SDR`, `HDR` and
/// `DV` upper case (Radarr's `GetEditionToken`).
pub fn edition_token(edition: &str) -> String {
    let lower = edition.to_lowercase();
    let mut titled = String::with_capacity(lower.len());
    let mut at_word_start = true;
    for c in lower.chars() {
        if c.is_alphabetic() {
            if at_word_start {
                titled.extend(c.to_uppercase());
            } else {
                titled.push(c);
            }
            at_word_start = false;
        } else {
            titled.push(c);
            at_word_start = !(c.is_alphanumeric() || c == '\'' || c == '’');
        }
    }
    static ORDINAL: LazyLock<fancy_regex::Regex> =
        LazyLock::new(|| fancy(r"(?i)((?:\b|_)\d{1,3}(?:st|th|rd|nd|mm)(?:\b|_))"));
    static UPPER: LazyLock<fancy_regex::Regex> =
        LazyLock::new(|| fancy(r"(?i)((?:\b|_)(?:IMAX|3D|SDR|HDR|DV)(?:\b|_))"));
    let titled = super::engine::replace_fancy(&ORDINAL, &titled, |c| {
        c.get(1).map_or(String::new(), |m| m.as_str().to_lowercase())
    });
    super::engine::replace_fancy(&UPPER, &titled, |c| {
        c.get(1).map_or(String::new(), |m| m.as_str().to_uppercase())
    })
}

/// Upstream's `Iso639BTMap`: bibliographic ISO 639-2 codes to their terminology codes.
const ISO_639_BT: &[(&str, &str)] = &[
    ("alb", "sqi"),
    ("arm", "hye"),
    ("baq", "eus"),
    ("bur", "mya"),
    ("chi", "zho"),
    ("cze", "ces"),
    ("dut", "nld"),
    ("fre", "fra"),
    ("geo", "kat"),
    ("ger", "deu"),
    ("gre", "ell"),
    ("gsw", "deu"),
    ("ice", "isl"),
    ("mac", "mkd"),
    ("mao", "mri"),
    ("may", "msa"),
    ("per", "fas"),
    ("rum", "ron"),
    ("slo", "slk"),
    ("tib", "bod"),
    ("wel", "cym"),
    ("khk", "mon"),
    ("mvf", "mon"),
];

/// ISO 639-2 terminology codes (and two-letter codes) to ISO 639-1, as .NET's culture data
/// gives `TwoLetterISOLanguageName`.
const ISO_639_2_TO_1: &[(&str, &str)] = &[
    ("aar", "aa"),
    ("abk", "ab"),
    ("afr", "af"),
    ("aka", "ak"),
    ("amh", "am"),
    ("ara", "ar"),
    ("arg", "an"),
    ("asm", "as"),
    ("ava", "av"),
    ("ave", "ae"),
    ("aym", "ay"),
    ("aze", "az"),
    ("bak", "ba"),
    ("bam", "bm"),
    ("bel", "be"),
    ("ben", "bn"),
    ("bis", "bi"),
    ("bod", "bo"),
    ("bos", "bs"),
    ("bre", "br"),
    ("bul", "bg"),
    ("cat", "ca"),
    ("ces", "cs"),
    ("cha", "ch"),
    ("che", "ce"),
    ("chu", "cu"),
    ("chv", "cv"),
    ("cor", "kw"),
    ("cos", "co"),
    ("cre", "cr"),
    ("cym", "cy"),
    ("dan", "da"),
    ("deu", "de"),
    ("div", "dv"),
    ("dzo", "dz"),
    ("ell", "el"),
    ("eng", "en"),
    ("epo", "eo"),
    ("est", "et"),
    ("eus", "eu"),
    ("ewe", "ee"),
    ("fao", "fo"),
    ("fas", "fa"),
    ("fij", "fj"),
    ("fil", "fil"),
    ("fin", "fi"),
    ("fra", "fr"),
    ("fry", "fy"),
    ("ful", "ff"),
    ("gla", "gd"),
    ("gle", "ga"),
    ("glg", "gl"),
    ("glv", "gv"),
    ("grn", "gn"),
    ("guj", "gu"),
    ("hat", "ht"),
    ("hau", "ha"),
    ("heb", "he"),
    ("her", "hz"),
    ("hin", "hi"),
    ("hmo", "ho"),
    ("hrv", "hr"),
    ("hun", "hu"),
    ("hye", "hy"),
    ("ibo", "ig"),
    ("ido", "io"),
    ("iii", "ii"),
    ("iku", "iu"),
    ("ile", "ie"),
    ("ina", "ia"),
    ("ind", "id"),
    ("ipk", "ik"),
    ("isl", "is"),
    ("ita", "it"),
    ("jav", "jv"),
    ("jpn", "ja"),
    ("kal", "kl"),
    ("kan", "kn"),
    ("kas", "ks"),
    ("kat", "ka"),
    ("kau", "kr"),
    ("kaz", "kk"),
    ("khm", "km"),
    ("kik", "ki"),
    ("kin", "rw"),
    ("kir", "ky"),
    ("kom", "kv"),
    ("kon", "kg"),
    ("kor", "ko"),
    ("kua", "kj"),
    ("kur", "ku"),
    ("lao", "lo"),
    ("lat", "la"),
    ("lav", "lv"),
    ("lim", "li"),
    ("lin", "ln"),
    ("lit", "lt"),
    ("ltz", "lb"),
    ("lub", "lu"),
    ("lug", "lg"),
    ("mah", "mh"),
    ("mal", "ml"),
    ("mar", "mr"),
    ("mkd", "mk"),
    ("mlg", "mg"),
    ("mlt", "mt"),
    ("mon", "mn"),
    ("mri", "mi"),
    ("msa", "ms"),
    ("mya", "my"),
    ("nau", "na"),
    ("nav", "nv"),
    ("nbl", "nr"),
    ("nde", "nd"),
    ("ndo", "ng"),
    ("nep", "ne"),
    ("nld", "nl"),
    ("nno", "nn"),
    ("nob", "nb"),
    ("nor", "no"),
    ("nya", "ny"),
    ("oci", "oc"),
    ("oji", "oj"),
    ("ori", "or"),
    ("orm", "om"),
    ("oss", "os"),
    ("pan", "pa"),
    ("pli", "pi"),
    ("pol", "pl"),
    ("por", "pt"),
    ("pus", "ps"),
    ("que", "qu"),
    ("roh", "rm"),
    ("ron", "ro"),
    ("run", "rn"),
    ("rus", "ru"),
    ("sag", "sg"),
    ("san", "sa"),
    ("sin", "si"),
    ("slk", "sk"),
    ("slv", "sl"),
    ("sme", "se"),
    ("smo", "sm"),
    ("sna", "sn"),
    ("snd", "sd"),
    ("som", "so"),
    ("sot", "st"),
    ("spa", "es"),
    ("sqi", "sq"),
    ("srd", "sc"),
    ("srp", "sr"),
    ("ssw", "ss"),
    ("sun", "su"),
    ("swa", "sw"),
    ("swe", "sv"),
    ("tah", "ty"),
    ("tam", "ta"),
    ("tat", "tt"),
    ("tel", "te"),
    ("tgk", "tg"),
    ("tgl", "tl"),
    ("tha", "th"),
    ("tir", "ti"),
    ("ton", "to"),
    ("tsn", "tn"),
    ("tso", "ts"),
    ("tuk", "tk"),
    ("tur", "tr"),
    ("twi", "tw"),
    ("uig", "ug"),
    ("ukr", "uk"),
    ("urd", "ur"),
    ("uzb", "uz"),
    ("ven", "ve"),
    ("vie", "vi"),
    ("vol", "vo"),
    ("wln", "wa"),
    ("wol", "wo"),
    ("xho", "xh"),
    ("yid", "yi"),
    ("yor", "yo"),
    ("zha", "za"),
    ("zho", "zh"),
    ("zul", "zu"),
];

/// A stream's language code as upstream writes it in names: the two-letter code in upper
/// case when the code is known, otherwise the code as it is.
fn language_code(code: &str) -> String {
    let trimmed = code.trim();
    let mut token = trimmed.to_lowercase();
    if let Some((_, mapped)) = ISO_639_BT.iter().find(|(b, _)| *b == token) {
        token = (*mapped).to_string();
    }
    if token.len() == 2 && token.chars().all(|c| c.is_ascii_alphabetic()) {
        return token.to_uppercase();
    }
    if let Some((_, two)) = ISO_639_2_TO_1.iter().find(|(three, _)| *three == token) {
        return two.to_uppercase();
    }
    trimmed.to_string()
}

/// The two-letter code of a language given by its two- or three-letter code, upper case;
/// `None` when the code is not a known language.
pub fn language_code_two_letter(code: &str) -> Option<String> {
    let mapped = language_code(code);
    (mapped.len() == 2 && mapped.chars().all(|c| c.is_ascii_uppercase())).then_some(mapped)
}

/// Upstream's `GetLanguagesToken`: the languages of the streams as `[EN+DE]`. A filter
/// `-EN` leaves languages out, `EN+DE` keeps only those, and a filter ending in `+` adds `--`
/// when it left some out. With `skip_english_only`, English alone gives nothing.
pub fn languages_token(
    languages: &[String],
    filter: Option<&str>,
    skip_english_only: bool,
    quoted: bool,
) -> String {
    let mut tokens: Vec<String> = Vec::new();
    for language in languages.iter().filter(|l| !l.trim().is_empty() && l.as_str() != "und") {
        let code = language_code(language);
        if !tokens.contains(&code) {
            tokens.push(code);
        }
    }
    let filter = filter.filter(|f| !f.trim().is_empty());
    let mut filtered: Vec<String> = match filter {
        Some(f) if f.starts_with('-') => {
            let excluded: Vec<&str> = f.split('-').collect();
            tokens.iter().filter(|t| !excluded.contains(&t.as_str())).cloned().collect()
        }
        Some(f) => {
            let mut kept: Vec<String> = Vec::new();
            for wanted in f.split('+') {
                if tokens.iter().any(|t| t == wanted) && !kept.iter().any(|k| k == wanted) {
                    kept.push(wanted.to_string());
                }
            }
            kept
        }
        None => tokens.clone(),
    };
    if filter.is_some_and(|f| f.ends_with('+')) && filtered.len() != tokens.len() {
        filtered.push("--".to_string());
    }
    if skip_english_only && filtered.len() == 1 && filtered[0] == "EN" {
        return String::new();
    }
    let joined = filtered.join("+");
    if quoted && !joined.trim().is_empty() { format!("[{joined}]") } else { joined }
}
