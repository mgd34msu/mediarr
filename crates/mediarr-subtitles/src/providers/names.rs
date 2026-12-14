//! Language names some providers use in place of codes.

/// Subscene's language names, as SubSource keeps them, with the two-letter code of each.
pub const SUBSOURCE: &[(&str, &str)] = &[
    ("English", "en"),
    ("Farsi_persian", "fa"),
    ("Abkhazian", "ab"),
    ("Afrikaans", "af"),
    ("Albanian", "sq"),
    ("Amharic", "am"),
    ("Arabic", "ar"),
    ("Aragonese", "an"),
    ("Armenian", "hy"),
    ("Assamese", "as"),
    ("Azerbaijani", "az"),
    ("Basque", "eu"),
    ("Belarusian", "be"),
    ("Bengali", "bn"),
    ("Bosnian", "bs"),
    ("Brazilian_portuguese", "pb"),
    ("Breton", "br"),
    ("Bulgarian", "bg"),
    ("Burmese", "my"),
    ("Catalan", "ca"),
    ("Chinese_bg_code", "zh"),
    ("Croatian", "hr"),
    ("Czech", "cs"),
    ("Danish", "da"),
    ("Dutch", "nl"),
    ("Espranto", "eo"),
    ("Estonian", "et"),
    ("Finnish", "fi"),
    ("French", "fr"),
    ("Gaelic", "gd"),
    ("Georgian", "ka"),
    ("German", "de"),
    ("Greek", "el"),
    ("Hebrew", "he"),
    ("Hindi", "hi"),
    ("Hungarian", "hu"),
    ("Icelandic", "is"),
    ("Igbo", "ig"),
    ("Indonesian", "id"),
    ("Interlingua", "ia"),
    ("Irish", "ga"),
    ("Italian", "it"),
    ("Japanese", "ja"),
    ("Kannada", "kn"),
    ("Kazakh", "kk"),
    ("Khmer", "km"),
    ("Korean", "ko"),
    ("Kurdish", "ku"),
    ("Latvian", "lv"),
    ("Lithuanian", "lt"),
    ("Luxembourgish", "lb"),
    ("Macedonian", "mk"),
    ("Malay", "ms"),
    ("Malayalam", "ml"),
    ("Marathi", "mr"),
    ("Mongolian", "mn"),
    ("Navajo", "nv"),
    ("Nepali", "ne"),
    ("Northen Sami", "se"),
    ("Norwegian", "no"),
    ("Occitan", "oc"),
    ("Polish", "pl"),
    ("Portuguese", "pt"),
    ("Pushto", "ps"),
    ("Romanian", "ro"),
    ("Russian", "ru"),
    ("Serbian", "sr"),
    ("Sindhi", "sd"),
    ("Sinhala", "si"),
    ("Slovak", "sk"),
    ("Slovenian", "sl"),
    ("Somali", "so"),
    ("Spanish", "es"),
    ("Swahili", "sw"),
    ("Swedish", "sv"),
    ("Tagalog", "tl"),
    ("Tamil", "ta"),
    ("Tatar", "tt"),
    ("Telugu", "te"),
    ("Thai", "th"),
    ("Turkish", "tr"),
    ("Turkmen", "tk"),
    ("Ukrainian", "uk"),
    ("Urdu", "ur"),
    ("Uzbek", "uz"),
    ("Vietnamese", "vi"),
    ("Welsh", "cy"),
];

/// The two-letter code of a SubSource language name.
pub fn from_subsource(name: &str) -> Option<&'static str> {
    SUBSOURCE.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, c)| *c)
}

/// The SubSource name of a language.
pub fn to_subsource(code2: &str) -> Option<&'static str> {
    SUBSOURCE.iter().find(|(_, c)| *c == code2).map(|(n, _)| *n)
}

/// Subsarr's name of a Subscene language: lower case, words joined by `-`, with Subscene's
/// own spellings kept.
fn subsarr_name(name: &str) -> String {
    match name {
        "Khmer" => "cambodian-khmer".into(),
        "Pushto" => "pashto".into(),
        "Espranto" => "esperanto".into(),
        "Ukrainian" => "ukranian".into(),
        other => other.to_lowercase().replace(' ', "-"),
    }
}

const SUBSARR_EXTRA: &[(&str, &str)] =
    &[("kinyarwanda", "rw"), ("punjabi", "pa"), ("sundanese", "su"), ("yoruba", "yo")];

pub fn to_subsarr(code2: &str) -> Option<String> {
    SUBSOURCE
        .iter()
        .find(|(_, c)| *c == code2)
        .map(|(n, _)| subsarr_name(n))
        .or_else(|| SUBSARR_EXTRA.iter().find(|(_, c)| *c == code2).map(|(n, _)| n.to_string()))
}

pub fn from_subsarr(name: &str) -> Option<&'static str> {
    SUBSOURCE
        .iter()
        .find(|(n, _)| subsarr_name(n) == name)
        .map(|(_, c)| *c)
        .or_else(|| SUBSARR_EXTRA.iter().find(|(n, _)| *n == name).map(|(_, c)| *c))
}
