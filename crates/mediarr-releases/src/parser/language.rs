//! Language parsing: Radarr's and Sonarr's `LanguageParser`. Lidarr reads no language from a
//! release title.

use super::common::{re, re_list};
use super::netre::{I, IX, X};
use crate::kind::ReleaseKind;
use crate::language::Language;

/// The languages a title names, for releases of the kind.
pub fn parse_languages(kind: ReleaseKind, title: &str) -> Vec<Language> {
    match kind {
        ReleaseKind::Movie => radarr_languages(title),
        ReleaseKind::Episode => sonarr_languages(title),
        ReleaseKind::Music => vec![Language::UNKNOWN],
    }
}

re!(
    RADARR_LANGUAGE,
    IX,
    r"(?:\W|_|^)(?<english>\beng\b)|
        (?<italian>\b(?:ita|italian)\b)|
        (?<german>(?:swiss)?german\b|videomann|ger[. ]dub|\bger\b)|
        (?<flemish>flemish)|
        (?<bulgarian>bgaudio)|
        (?<romanian>rodubbed)|
        (?<brazilian>\b(dublado|pt-BR)\b)|
        (?<greek>greek)|
        (?<french>\b(?:FR|VO|VF|VFF|VFQ|VFI|VF2|TRUEFRENCH|FRENCH|FRE|FRA)\b)|
        (?<russian>\b(?:rus|ru)\b)|
        (?<hungarian>\b(?:HUNDUB|HUN)\b)|
        (?<hebrew>\b(?:HebDub|HebDubbed)\b)|
        (?<polish>\b(?:PL\W?DUB|DUB\W?PL|LEK\W?PL|PL\W?LEK)\b)|
        (?<chinese>\[(?:CH[ST]|BIG5|GB)\]|简|繁|字幕)|
        (?<ukrainian>(?:(?:\dx)?UKR))|
        (?<spanish>\b(?:español|castellano)\b)|
        (?<catalan>\b(?:catalan?|catalán|català)\b)|
        (?<latvian>\b(?:lat|lav|lv)\b)|
        (?<telugu>\btel\b)|
        (?<vietnamese>\bVIE\b)|
        (?<japanese>\bJAP\b)|
        (?<korean>\bKOR\b)|
        (?<urdu>\burdu\b)|
        (?<romansh>\b(?:romansh|rumantsch|romansch)\b)|
        (?<mongolian>\b(?:mongolian|khalkha)\b)|
        (?<georgian>\b(?:georgian|geo|ka|kat)\b)|
        (?<irish>\b(?:irish|gaeilge)\b)|
        (?<original>\b(?:orig|original)\b)"
);

re!(
    RADARR_CASE_SENSITIVE_LANGUAGE,
    X,
    r"(?:(?i)(?<!SUB[\W|_|^]))(?:(?<english>\bEN\b)|
        (?<lithuanian>\bLT\b)|
        (?<czech>\bCZ\b)|
        (?<polish>\bPL\b)|
        (?<bulgarian>\bBG\b)|
        (?<slovak>\bSK\b)|
        (?<german>\bDE\b)|
        (?<spanish>\b(?<!DTS[._ -])ES\b))(?:(?i)(?![\W|_|^]SUB))"
);

// Sonarr's `LanguagesOnlyRegex`: the tags a series release names its languages with. JAP and
// JPN stand alone, so that `Japan` in an episode's title is not taken for the tag.
macro_rules! sonarr_language_tags {
    () => {
        r"(?<english>\b(?:ing|eng)\b)|(?<italian>\b(?:ita|italian)\b)|(?<german>(?:swiss)?german\b|videomann|ger[. ]dub|\bger\b)|(?<flemish>flemish)|(?<greek>greek)|(?<french>(?:_|\b)(?:FR|VF|VF2|VFF|VFI|VFQ|TRUEFRENCH|FRENCH|FRE|FRA)(?:_|\b))|(?<russian>\b(?:rus|ru)\b)|(?<hungarian>\b(?:HUNDUB|HUN)\b)|(?<hebrew>\bHebDub\b)|(?<polish>\b(?:PL\W?DUB|DUB\W?PL|LEK\W?PL|PL\W?LEK)\b)|(?<chinese>\[(?:CH[ST]|BIG5|GB)\]|简|繁|字幕|国语音轨[.+])|(?<bulgarian>\bbgaudio\b)|(?<spanish>\b(?:español|castellano|esp|spa(?!\(Latino\)))\b)|(?<ukrainian>\b(?:\dx?)?(?:ukr))|(?<thai>\b(?:THAI)\b)|(?<romanian>\b(?:RoDubbed|ROMANIAN)\b)|(?<catalan>[-,. ]cat[. ](?:DD|subs)|\b(?:catalan|catalán)\b)|(?<latvian>\b(?:lat|lav|lv)\b)|(?<turkish>\b(?:tur)\b)|(?<urdu>\burdu\b)|(?<romansh>\b(?:romansh|rumantsch|romansch)\b)|(?<georgian>\b(?:geo|ka|kat|georgian)\b)|(?<irish>\b(?:irish|gaeilge)\b)|(?<japanese>\(JA\)|\b(?:JAP|JPN)\b)|(?<portuguese>[_. ]por[_. ])|(?<original>\b(?:orig|original)\b)"
    };
}

// A tag followed by `sub` or `subs`, alone or with more tags between, names subtitles.
re!(
    SONARR_LANGUAGE,
    I,
    concat!(
        "(?:",
        sonarr_language_tags!(),
        ")(?!(?:[-_. ](?:",
        sonarr_language_tags!(),
        "))*[-_. ]subs?)"
    )
);

re!(
    SONARR_CASE_SENSITIVE_LANGUAGE,
    super::netre::CS,
    r"(?:(?i)(?<!SUB[\W|_|^]))(?:(?<lithuanian>\bLT\b)|(?<czech>\bCZ\b)|(?<polish>\bPL\b)|(?<bulgarian>\bBG\b)|(?<slovak>\bSK\b)|(?<german>\bDE\b))(?:(?i)(?![\W|_|^]SUB))"
);

re_list!(SONARR_CLEAN_SERIES_TITLE, [(I, r".*?[_. ](S\d{2}(?:E\d{2,4})*[_. ].*)")]);

re!(GERMAN_DUAL_LANGUAGE, I, r"(?<!WEB[-_. ]?)\bDL\b");
re!(GERMAN_MULTI_LANGUAGE, I, r"\bML\b");

/// Adds the German dual and multi language markers and removes repeats.
fn finish(title: &str, mut languages: Vec<Language>) -> Vec<Language> {
    if languages.is_empty() {
        languages.push(Language::UNKNOWN);
    }
    if languages.len() == 1 && languages[0] == Language::GERMAN {
        if GERMAN_DUAL_LANGUAGE.is_match(title) {
            languages.push(Language::ORIGINAL);
        } else if GERMAN_MULTI_LANGUAGE.is_match(title) {
            languages.push(Language::ORIGINAL);
            languages.push(Language::ENGLISH);
        }
    }
    let mut distinct: Vec<Language> = Vec::with_capacity(languages.len());
    for language in languages {
        if !distinct.contains(&language) {
            distinct.push(language);
        }
    }
    distinct
}

/// Radarr's `ParseLanguages`.
pub(crate) fn radarr_languages(title: &str) -> Vec<Language> {
    let lower = title.to_lowercase();
    let mut languages = Vec::new();
    let words: [(&[&str], Language); 37] = [
        (&["english"], Language::ENGLISH),
        (&["spanish"], Language::SPANISH),
        (&["danish"], Language::DANISH),
        (&["dutch"], Language::DUTCH),
        (&["japanese"], Language::JAPANESE),
        (&["icelandic"], Language::ICELANDIC),
        (&["mandarin", "cantonese", "chinese"], Language::CHINESE),
        (&["korean"], Language::KOREAN),
        (&["russian"], Language::RUSSIAN),
        (&["romanian"], Language::ROMANIAN),
        (&["hindi"], Language::HINDI),
        (&["arabic"], Language::ARABIC),
        (&["thai"], Language::THAI),
        (&["bulgarian"], Language::BULGARIAN),
        (&["polish"], Language::POLISH),
        (&["vietnamese"], Language::VIETNAMESE),
        (&["swedish"], Language::SWEDISH),
        (&["norwegian"], Language::NORWEGIAN),
        (&["finnish"], Language::FINNISH),
        (&["turkish"], Language::TURKISH),
        (&["portuguese"], Language::PORTUGUESE),
        (&["brazilian"], Language::PORTUGUESE_BR),
        (&["hungarian"], Language::HUNGARIAN),
        (&["hebrew"], Language::HEBREW),
        (&["ukrainian"], Language::UKRAINIAN),
        (&["persian"], Language::PERSIAN),
        (&["bengali"], Language::BENGALI),
        (&["slovak"], Language::SLOVAK),
        (&["latvian"], Language::LATVIAN),
        (&["latino"], Language::SPANISH_LATINO),
        (&["tamil"], Language::TAMIL),
        (&["telugu"], Language::TELUGU),
        (&["malayalam"], Language::MALAYALAM),
        (&["kannada"], Language::KANNADA),
        (&["albanian"], Language::ALBANIAN),
        (&["afrikaans"], Language::AFRIKAANS),
        (&["marathi"], Language::MARATHI),
    ];
    for (needles, language) in words {
        if needles.iter().any(|n| lower.contains(n)) {
            languages.push(language);
        }
    }
    if lower.contains("tagalog") {
        languages.push(Language::TAGALOG);
    }

    for found in RADARR_CASE_SENSITIVE_LANGUAGE.captures_all(title) {
        for (group, language) in [
            ("english", Language::ENGLISH),
            ("lithuanian", Language::LITHUANIAN),
            ("czech", Language::CZECH),
            ("polish", Language::POLISH),
            ("bulgarian", Language::BULGARIAN),
            ("slovak", Language::SLOVAK),
            ("spanish", Language::SPANISH),
            ("german", Language::GERMAN),
        ] {
            if found.ok(group) {
                languages.push(language);
            }
        }
    }

    for found in RADARR_LANGUAGE.captures_all(title) {
        for (group, language) in [
            ("english", Language::ENGLISH),
            ("italian", Language::ITALIAN),
            ("german", Language::GERMAN),
            ("flemish", Language::FLEMISH),
            ("greek", Language::GREEK),
            ("french", Language::FRENCH),
            ("russian", Language::RUSSIAN),
            ("bulgarian", Language::BULGARIAN),
            ("brazilian", Language::PORTUGUESE_BR),
            ("hungarian", Language::HUNGARIAN),
            ("hebrew", Language::HEBREW),
            ("polish", Language::POLISH),
            ("chinese", Language::CHINESE),
            ("spanish", Language::SPANISH),
            ("catalan", Language::CATALAN),
            ("ukrainian", Language::UKRAINIAN),
            ("latvian", Language::LATVIAN),
            ("romanian", Language::ROMANIAN),
            ("telugu", Language::TELUGU),
            ("vietnamese", Language::VIETNAMESE),
            ("japanese", Language::JAPANESE),
            ("korean", Language::KOREAN),
            ("urdu", Language::URDU),
            ("romansh", Language::ROMANSH),
            ("mongolian", Language::MONGOLIAN),
            ("georgian", Language::GEORGIAN),
            ("irish", Language::IRISH),
            ("original", Language::ORIGINAL),
        ] {
            if found.ok(group) {
                languages.push(language);
            }
        }
    }

    finish(title, languages)
}

/// Sonarr's `ParseLanguages`.
pub(crate) fn sonarr_languages(title: &str) -> Vec<Language> {
    let mut title = title.to_string();
    for regex in SONARR_CLEAN_SERIES_TITLE.iter() {
        if regex.try_replace(&mut title, "$1") {
            break;
        }
    }
    let lower = title.to_lowercase();
    let mut languages = Vec::new();
    let words: [(&[&str], Language); 28] = [
        (&["spanish"], Language::SPANISH),
        (&["danish"], Language::DANISH),
        (&["dutch"], Language::DUTCH),
        (&["japanese"], Language::JAPANESE),
        (&["icelandic"], Language::ICELANDIC),
        (&["mandarin", "cantonese", "chinese"], Language::CHINESE),
        (&["korean"], Language::KOREAN),
        (&["russian"], Language::RUSSIAN),
        (&["polish"], Language::POLISH),
        (&["vietnamese"], Language::VIETNAMESE),
        (&["swedish"], Language::SWEDISH),
        (&["norwegian"], Language::NORWEGIAN),
        (&["finnish"], Language::FINNISH),
        (&["turkish"], Language::TURKISH),
        (&["portuguese"], Language::PORTUGUESE),
        (&["hungarian"], Language::HUNGARIAN),
        (&["hebrew"], Language::HEBREW),
        (&["arabic"], Language::ARABIC),
        (&["hindi"], Language::HINDI),
        (&["malayalam"], Language::MALAYALAM),
        (&["ukrainian"], Language::UKRAINIAN),
        (&["bulgarian"], Language::BULGARIAN),
        (&["slovak"], Language::SLOVAK),
        (&["brazilian", "dublado"], Language::PORTUGUESE_BR),
        (&["latino"], Language::SPANISH_LATINO),
        (&["latvian"], Language::LATVIAN),
        (&["azerbaijan"], Language::AZERBAIJANI),
        (&["uzbek"], Language::UZBEK),
    ];
    for (needles, language) in words {
        if needles.iter().any(|n| lower.contains(n)) {
            languages.push(language);
        }
    }

    // Sonarr's RegexLanguage: the first case-sensitive match, then every case-insensitive one.
    if let Some(found) = SONARR_CASE_SENSITIVE_LANGUAGE.captures(&title) {
        for (group, language) in [
            ("lithuanian", Language::LITHUANIAN),
            ("czech", Language::CZECH),
            ("polish", Language::POLISH),
            ("bulgarian", Language::BULGARIAN),
            ("slovak", Language::SLOVAK),
            ("german", Language::GERMAN),
        ] {
            if found.ok(group) {
                languages.push(language);
            }
        }
    }
    for found in SONARR_LANGUAGE.captures_all(&title) {
        for (group, language) in [
            ("english", Language::ENGLISH),
            ("italian", Language::ITALIAN),
            ("german", Language::GERMAN),
            ("flemish", Language::FLEMISH),
            ("greek", Language::GREEK),
            ("french", Language::FRENCH),
            ("russian", Language::RUSSIAN),
            ("hungarian", Language::HUNGARIAN),
            ("hebrew", Language::HEBREW),
            ("polish", Language::POLISH),
            ("chinese", Language::CHINESE),
            ("bulgarian", Language::BULGARIAN),
            ("ukrainian", Language::UKRAINIAN),
            ("spanish", Language::SPANISH),
            ("thai", Language::THAI),
            ("romanian", Language::ROMANIAN),
            ("catalan", Language::CATALAN),
            ("latvian", Language::LATVIAN),
            ("turkish", Language::TURKISH),
            ("urdu", Language::URDU),
            ("romansh", Language::ROMANSH),
            ("georgian", Language::GEORGIAN),
            ("irish", Language::IRISH),
            ("japanese", Language::JAPANESE),
            ("portuguese", Language::PORTUGUESE),
            ("original", Language::ORIGINAL),
        ] {
            if found.ok(group) {
                languages.push(language);
            }
        }
    }

    if lower.contains("english") {
        languages.push(Language::ENGLISH);
    }

    finish(&title, languages)
}
