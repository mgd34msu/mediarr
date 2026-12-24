//! Languages as subtitles know them: the ISO 639-1 languages (Bazarr's list, from pycountry)
//! with their three-letter codes, plus Bazarr's custom languages that the standard has no
//! code for: Brazilian Portuguese (`pb`), Traditional Chinese (`zt`) and Latin American
//! Spanish (`ea`). A wanted or found subtitle is a [`SubLang`]: a language, forced or not,
//! for the hearing impaired or not.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// One language: its two-letter code (the custom ones have made-up codes, as in Bazarr), its
/// ISO 639-2/T and /B codes, and its English name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Language {
    pub code2: &'static str,
    pub code3: &'static str,
    pub code3b: &'static str,
    pub name: &'static str,
    /// The IETF tag files and providers know it by: `pt-BR`, `zh-TW`, `es-MX`; else the code.
    pub ietf: &'static str,
}

const ISO: &[(&str, &str, &str, &str)] = &[
    ("aa", "aar", "aar", "Afar"),
    ("ab", "abk", "abk", "Abkhazian"),
    ("af", "afr", "afr", "Afrikaans"),
    ("ak", "aka", "aka", "Akan"),
    ("am", "amh", "amh", "Amharic"),
    ("ar", "ara", "ara", "Arabic"),
    ("an", "arg", "arg", "Aragonese"),
    ("as", "asm", "asm", "Assamese"),
    ("av", "ava", "ava", "Avaric"),
    ("ae", "ave", "ave", "Avestan"),
    ("ay", "aym", "aym", "Aymara"),
    ("az", "aze", "aze", "Azerbaijani"),
    ("ba", "bak", "bak", "Bashkir"),
    ("bm", "bam", "bam", "Bambara"),
    ("be", "bel", "bel", "Belarusian"),
    ("bn", "ben", "ben", "Bengali"),
    ("bi", "bis", "bis", "Bislama"),
    ("bo", "bod", "tib", "Tibetan"),
    ("bs", "bos", "bos", "Bosnian"),
    ("br", "bre", "bre", "Breton"),
    ("bg", "bul", "bul", "Bulgarian"),
    ("ca", "cat", "cat", "Catalan"),
    ("cs", "ces", "cze", "Czech"),
    ("ch", "cha", "cha", "Chamorro"),
    ("ce", "che", "che", "Chechen"),
    ("cu", "chu", "chu", "Church Slavic"),
    ("cv", "chv", "chv", "Chuvash"),
    ("kw", "cor", "cor", "Cornish"),
    ("co", "cos", "cos", "Corsican"),
    ("cr", "cre", "cre", "Cree"),
    ("cy", "cym", "wel", "Welsh"),
    ("da", "dan", "dan", "Danish"),
    ("de", "deu", "ger", "German"),
    ("dv", "div", "div", "Divehi"),
    ("dz", "dzo", "dzo", "Dzongkha"),
    ("el", "ell", "gre", "Greek"),
    ("en", "eng", "eng", "English"),
    ("eo", "epo", "epo", "Esperanto"),
    ("et", "est", "est", "Estonian"),
    ("eu", "eus", "baq", "Basque"),
    ("ee", "ewe", "ewe", "Ewe"),
    ("fo", "fao", "fao", "Faroese"),
    ("fa", "fas", "per", "Persian"),
    ("fj", "fij", "fij", "Fijian"),
    ("fi", "fin", "fin", "Finnish"),
    ("fr", "fra", "fre", "French"),
    ("fy", "fry", "fry", "Western Frisian"),
    ("ff", "ful", "ful", "Fulah"),
    ("gd", "gla", "gla", "Scottish Gaelic"),
    ("ga", "gle", "gle", "Irish"),
    ("gl", "glg", "glg", "Galician"),
    ("gv", "glv", "glv", "Manx"),
    ("gn", "grn", "grn", "Guarani"),
    ("gu", "guj", "guj", "Gujarati"),
    ("ht", "hat", "hat", "Haitian"),
    ("ha", "hau", "hau", "Hausa"),
    ("sh", "hbs", "hbs", "Serbo-Croatian"),
    ("he", "heb", "heb", "Hebrew"),
    ("hz", "her", "her", "Herero"),
    ("hi", "hin", "hin", "Hindi"),
    ("ho", "hmo", "hmo", "Hiri Motu"),
    ("hr", "hrv", "hrv", "Croatian"),
    ("hu", "hun", "hun", "Hungarian"),
    ("hy", "hye", "arm", "Armenian"),
    ("ig", "ibo", "ibo", "Igbo"),
    ("io", "ido", "ido", "Ido"),
    ("ii", "iii", "iii", "Sichuan Yi"),
    ("iu", "iku", "iku", "Inuktitut"),
    ("ie", "ile", "ile", "Interlingue"),
    ("ia", "ina", "ina", "Interlingua (International Auxiliary Language Association)"),
    ("id", "ind", "ind", "Indonesian"),
    ("ik", "ipk", "ipk", "Inupiaq"),
    ("is", "isl", "ice", "Icelandic"),
    ("it", "ita", "ita", "Italian"),
    ("jv", "jav", "jav", "Javanese"),
    ("ja", "jpn", "jpn", "Japanese"),
    ("kl", "kal", "kal", "Kalaallisut"),
    ("kn", "kan", "kan", "Kannada"),
    ("ks", "kas", "kas", "Kashmiri"),
    ("ka", "kat", "geo", "Georgian"),
    ("kr", "kau", "kau", "Kanuri"),
    ("kk", "kaz", "kaz", "Kazakh"),
    ("km", "khm", "khm", "Khmer"),
    ("ki", "kik", "kik", "Kikuyu"),
    ("rw", "kin", "kin", "Kinyarwanda"),
    ("ky", "kir", "kir", "Kirghiz"),
    ("kv", "kom", "kom", "Komi"),
    ("kg", "kon", "kon", "Kongo"),
    ("ko", "kor", "kor", "Korean"),
    ("kj", "kua", "kua", "Kuanyama"),
    ("ku", "kur", "kur", "Kurdish"),
    ("lo", "lao", "lao", "Lao"),
    ("la", "lat", "lat", "Latin"),
    ("lv", "lav", "lav", "Latvian"),
    ("li", "lim", "lim", "Limburgan"),
    ("ln", "lin", "lin", "Lingala"),
    ("lt", "lit", "lit", "Lithuanian"),
    ("lb", "ltz", "ltz", "Luxembourgish"),
    ("lu", "lub", "lub", "Luba-Katanga"),
    ("lg", "lug", "lug", "Ganda"),
    ("mh", "mah", "mah", "Marshallese"),
    ("ml", "mal", "mal", "Malayalam"),
    ("mr", "mar", "mar", "Marathi"),
    ("mk", "mkd", "mac", "Macedonian"),
    ("mg", "mlg", "mlg", "Malagasy"),
    ("mt", "mlt", "mlt", "Maltese"),
    ("mn", "mon", "mon", "Mongolian"),
    ("mi", "mri", "mao", "Maori"),
    ("ms", "msa", "may", "Malay (macrolanguage)"),
    ("my", "mya", "bur", "Burmese"),
    ("na", "nau", "nau", "Nauru"),
    ("nv", "nav", "nav", "Navajo"),
    ("nr", "nbl", "nbl", "South Ndebele"),
    ("nd", "nde", "nde", "North Ndebele"),
    ("ng", "ndo", "ndo", "Ndonga"),
    ("ne", "nep", "nep", "Nepali (macrolanguage)"),
    ("nl", "nld", "dut", "Dutch"),
    ("nn", "nno", "nno", "Norwegian Nynorsk"),
    ("nb", "nob", "nob", "Norwegian Bokmål"),
    ("no", "nor", "nor", "Norwegian"),
    ("ny", "nya", "nya", "Chichewa"),
    ("oc", "oci", "oci", "Occitan (post 1500)"),
    ("oj", "oji", "oji", "Ojibwa"),
    ("or", "ori", "ori", "Oriya (macrolanguage)"),
    ("om", "orm", "orm", "Oromo"),
    ("os", "oss", "oss", "Ossetian"),
    ("pa", "pan", "pan", "Panjabi"),
    ("pi", "pli", "pli", "Pali"),
    ("pl", "pol", "pol", "Polish"),
    ("pt", "por", "por", "Portuguese"),
    ("ps", "pus", "pus", "Pushto"),
    ("qu", "que", "que", "Quechua"),
    ("rm", "roh", "roh", "Romansh"),
    ("ro", "ron", "rum", "Romanian"),
    ("rn", "run", "run", "Rundi"),
    ("ru", "rus", "rus", "Russian"),
    ("sg", "sag", "sag", "Sango"),
    ("sa", "san", "san", "Sanskrit"),
    ("si", "sin", "sin", "Sinhala"),
    ("sk", "slk", "slo", "Slovak"),
    ("sl", "slv", "slv", "Slovenian"),
    ("se", "sme", "sme", "Northern Sami"),
    ("sm", "smo", "smo", "Samoan"),
    ("sn", "sna", "sna", "Shona"),
    ("sd", "snd", "snd", "Sindhi"),
    ("so", "som", "som", "Somali"),
    ("st", "sot", "sot", "Southern Sotho"),
    ("es", "spa", "spa", "Spanish"),
    ("sq", "sqi", "alb", "Albanian"),
    ("sc", "srd", "srd", "Sardinian"),
    ("sr", "srp", "srp", "Serbian"),
    ("ss", "ssw", "ssw", "Swati"),
    ("su", "sun", "sun", "Sundanese"),
    ("sw", "swa", "swa", "Swahili (macrolanguage)"),
    ("sv", "swe", "swe", "Swedish"),
    ("ty", "tah", "tah", "Tahitian"),
    ("ta", "tam", "tam", "Tamil"),
    ("tt", "tat", "tat", "Tatar"),
    ("te", "tel", "tel", "Telugu"),
    ("tg", "tgk", "tgk", "Tajik"),
    ("tl", "tgl", "tgl", "Tagalog"),
    ("th", "tha", "tha", "Thai"),
    ("ti", "tir", "tir", "Tigrinya"),
    ("to", "ton", "ton", "Tonga (Tonga Islands)"),
    ("tn", "tsn", "tsn", "Tswana"),
    ("ts", "tso", "tso", "Tsonga"),
    ("tk", "tuk", "tuk", "Turkmen"),
    ("tr", "tur", "tur", "Turkish"),
    ("tw", "twi", "twi", "Twi"),
    ("ug", "uig", "uig", "Uighur"),
    ("uk", "ukr", "ukr", "Ukrainian"),
    ("ur", "urd", "urd", "Urdu"),
    ("uz", "uzb", "uzb", "Uzbek"),
    ("ve", "ven", "ven", "Venda"),
    ("vi", "vie", "vie", "Vietnamese"),
    ("vo", "vol", "vol", "Volapük"),
    ("wa", "wln", "wln", "Walloon"),
    ("wo", "wol", "wol", "Wolof"),
    ("xh", "xho", "xho", "Xhosa"),
    ("yi", "yid", "yid", "Yiddish"),
    ("yo", "yor", "yor", "Yoruba"),
    ("za", "zha", "zha", "Zhuang"),
    ("zh", "zho", "chi", "Chinese Simplified"),
    ("zu", "zul", "zul", "Zulu"),
];

/// Bazarr's custom languages: (code2, code3, name, ietf, official code2).
const CUSTOM: &[(&str, &str, &str, &str, &str)] = &[
    ("pb", "pob", "Portuguese (Brazil)", "pt-BR", "pt"),
    ("zt", "zht", "Chinese Traditional", "zh-TW", "zh"),
    ("ea", "spl", "Spanish (Latino)", "es-MX", "es"),
];

fn all_languages() -> &'static [Language] {
    static ALL: std::sync::OnceLock<Vec<Language>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut list: Vec<Language> = ISO
            .iter()
            .map(|&(code2, code3, code3b, name)| Language { code2, code3, code3b, name, ietf: code2 })
            .collect();
        list.extend(CUSTOM.iter().map(|&(code2, code3, name, ietf, _)| Language {
            code2,
            code3,
            code3b: code3,
            name,
            ietf,
        }));
        list.sort_by(|a, b| a.name.cmp(b.name));
        list
    })
}

impl Language {
    /// Every language, by name.
    pub fn all() -> &'static [Language] {
        all_languages()
    }

    pub fn from_code2(code: &str) -> Option<Language> {
        let code = code.trim().to_ascii_lowercase();
        all_languages().iter().copied().find(|l| l.code2 == code)
    }

    /// By ISO 639-2 code, terminological or bibliographic, or a custom three-letter code.
    pub fn from_code3(code: &str) -> Option<Language> {
        let code = code.trim().to_ascii_lowercase();
        all_languages().iter().copied().find(|l| l.code3 == code || l.code3b == code)
    }

    pub fn from_name(name: &str) -> Option<Language> {
        let name = name.trim();
        all_languages().iter().copied().find(|l| l.name.eq_ignore_ascii_case(name)).or_else(|| {
            match name.to_ascii_lowercase().as_str() {
                "chinese" | "chinese (simplified)" | "simplified chinese" => Language::from_code2("zh"),
                "chinese (traditional)" | "traditional chinese" => Language::from_code2("zt"),
                "brazilian" | "portuguese (brazilian)" | "brazilian portuguese" | "portuguese-br" => {
                    Language::from_code2("pb")
                }
                "spanish (latin america)"
                | "latin american spanish"
                | "spanish (latin american)"
                | "latino" => Language::from_code2("ea"),
                "modern greek" | "greek (modern)" => Language::from_code2("el"),
                "farsi" | "farsi/persian" => Language::from_code2("fa"),
                "serbo-croatian" => Language::from_code2("sh"),
                "norwegian bokmal" | "norwegian bokmål" => Language::from_code2("nb"),
                "flemish" => Language::from_code2("nl"),
                _ => None,
            }
        })
    }

    /// From an IETF tag (`pt-BR`, `zh-Hant`, `es-419`, `en`), a two- or three-letter code, or a
    /// name: the forms providers and files use.
    pub fn parse(text: &str) -> Option<Language> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let lower = text.to_ascii_lowercase().replace('_', "-");
        match lower.as_str() {
            "pt-br" | "pob" | "pb" | "pt-brazil" | "por-br" => return Language::from_code2("pb"),
            "pt-pt" | "por-pt" => return Language::from_code2("pt"),
            "zh-tw" | "zh-hant" | "zh-hk" | "zht" | "zt" | "cht" | "zh-hant-tw" | "chi-tw" => {
                return Language::from_code2("zt");
            }
            "zh-cn" | "zh-hans" | "zh-sg" | "zhs" | "chs" | "zh-hans-cn" | "chi-cn" => {
                return Language::from_code2("zh");
            }
            "es-mx" | "es-419" | "es-la" | "spl" | "ea" | "es-ar" | "es-co" | "es-cl" | "es-us" => {
                return Language::from_code2("ea");
            }
            "es-es" => return Language::from_code2("es"),
            // The script with a region behind it, and Macau, which writes the traditional one.
            "zh-mo" => return Language::from_code2("zt"),
            tag if tag.starts_with("zh-hant-") => return Language::from_code2("zt"),
            tag if tag.starts_with("zh-hans-") => return Language::from_code2("zh"),
            _ => {}
        }
        let base = lower.split('-').next().unwrap_or_default();
        match base.len() {
            2 => Language::from_code2(base),
            3 => Language::from_code3(base),
            _ => None,
        }
        .or_else(|| Language::from_name(text))
    }

    /// The code subtitle file names carry: the IETF tag, or with `m49` the UN M.49 form for
    /// regional variants (`es-419`).
    pub fn file_code(&self, m49: bool) -> &'static str {
        if m49 && self.code2 == "ea" {
            return "es-419";
        }
        self.ietf
    }

    /// The standard language behind a custom one: `pt` for `pb`.
    pub fn official_code2(&self) -> &'static str {
        CUSTOM.iter().find(|c| c.0 == self.code2).map(|c| c.4).unwrap_or(self.code2)
    }

    pub fn official_code3(&self) -> &'static str {
        Language::from_code2(self.official_code2()).map(|l| l.code3).unwrap_or(self.code3)
    }
}

/// How a language is shown in the API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleLanguage {
    pub code2: String,
    pub code3: String,
    pub code3b: String,
    pub name: String,
}

impl From<Language> for SubtitleLanguage {
    fn from(l: Language) -> Self {
        Self { code2: l.code2.into(), code3: l.code3.into(), code3b: l.code3b.into(), name: l.name.into() }
    }
}

/// A language with the two marks a subtitle carries: forced (foreign parts only) and for the
/// hearing impaired. Written `en`, `en:forced` or `en:hi`, as Bazarr writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubLang {
    pub language: Language,
    pub forced: bool,
    pub hi: bool,
}

impl SubLang {
    pub fn new(language: Language, forced: bool, hi: bool) -> Self {
        Self { language, forced, hi }
    }

    pub fn plain(language: Language) -> Self {
        Self { language, forced: false, hi: false }
    }

    pub fn code(&self) -> &'static str {
        self.language.code2
    }

    /// `en`, `en:forced` or `en:hi`.
    pub fn key(&self) -> String {
        if self.forced {
            format!("{}:forced", self.language.code2)
        } else if self.hi {
            format!("{}:hi", self.language.code2)
        } else {
            self.language.code2.to_string()
        }
    }

    pub fn parse_key(text: &str) -> Option<SubLang> {
        let mut parts = text.split(':');
        let language = Language::from_code2(parts.next()?)?;
        let mark = parts.next().unwrap_or_default().to_ascii_lowercase();
        Some(SubLang { language, forced: mark == "forced", hi: mark == "hi" })
    }

    /// `English`, `English (forced)`, `English (HI)`.
    pub fn label(&self) -> String {
        if self.forced {
            format!("{} (forced)", self.language.name)
        } else if self.hi {
            format!("{} (HI)", self.language.name)
        } else {
            self.language.name.to_string()
        }
    }

    /// The same language and marks as `other`, the language compared as itself.
    pub fn same_as(&self, other: &SubLang) -> bool {
        self.language.code2 == other.language.code2 && self.forced == other.forced && self.hi == other.hi
    }
}

/// Words that mark a subtitle file as for the hearing impaired.
pub const HI_MARKS: &[&str] = &["hi", "sdh", "cc"];
/// Words that mark a subtitle file as forced.
pub const FORCED_MARKS: &[&str] = &["forced", "foreign"];

/// Words that say which of a video's subtitles a file is, besides its language and marks.
pub(crate) const FILE_TAGS: &[&str] = &[
    "default",
    "full",
    "normal",
    "original",
    "synced",
    "ocr",
    "und",
    "embedded",
    "custom",
    "sub",
    "subs",
    "subtitle",
    "subtitles",
    "dialog",
    "dialogue",
    "signs",
    "songs",
    "commentary",
    "ai",
    "machine",
    "translated",
    "utf8",
    "utf-8",
    "latin",
    "america",
    "american",
    "european",
    "canadian",
    "castilian",
];

/// Whether a subtitle file is named for this video: the video's name, then nothing or a dot and
/// what tells it from the video's other subtitles (`Movie.en.hi.srt`). A name that only starts
/// the same (`Movie 2.en.srt`, `Movie - 4K.en.srt`) is another video's.
///
/// After the dot stands what people and programs like: the number of a copy (`Movie.2.en.srt`, as
/// Sonarr writes it), the title of a track, a word about how it was made. Only in a folder that
/// is `shared` with videos from elsewhere every word has to be known: `Movie.Returns.en.srt` can
/// be the subtitle of a `Movie.Returns.mkv` there.
pub fn is_named_for(video_stem: &str, file_name: &str, shared: bool) -> bool {
    let without_ext = file_name.rsplit_once('.').map(|(head, _)| head).unwrap_or(file_name);
    let Some(rest) = without_ext.strip_prefix(video_stem) else { return false };
    if !rest.is_empty() && !rest.starts_with('.') {
        return false;
    }
    if !shared {
        return true;
    }
    let rest = rest.to_lowercase();
    let mut told = false;
    name_words(&rest).iter().filter(|t| *t != "-").all(|token| {
        let token = token.as_str();
        let says = FORCED_MARKS.contains(&token)
            || HI_MARKS.contains(&token)
            || custom_suffix(token).is_some()
            || Language::parse(token).is_some();
        // A number is a second copy after the language (`.en.2`), else part of another title.
        let copy = told && token.len() <= 2 && token.bytes().all(|b| b.is_ascii_digit());
        told |= says;
        says || copy || FILE_TAGS.contains(&token)
    })
}

/// The regions that follow a language as a word of their own, as in `Movie.pt.br.srt`. Several
/// are codes of other languages too (`br` is Breton, `ca` Catalan, `tw` Twi).
const REGIONS_AFTER_A_DOT: &[(&str, &[&str])] = &[
    ("pt", &["br", "pt"]),
    ("zh", &["cn", "tw", "hk", "mo", "sg", "hans", "hant"]),
    ("es", &["es", "mx", "la", "419"]),
    ("en", &["gb", "us", "au"]),
    ("fr", &["fr", "ca"]),
    ("de", &["de", "at", "ch"]),
    ("nl", &["nl", "be"]),
];

/// Whether a word is a language with its region or script: `pt-br`, `es-419`, `zh-hant-hk`.
fn is_regional_tag(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let language = parts.next().unwrap_or_default();
    let mut rest = parts.peekable();
    // `en_hi` and `en_cc` are English with a mark, not India or the Cocos Islands.
    let follows = |part: &str| match part.len() {
        2 => !HI_MARKS.contains(&part) && part.bytes().all(|b| b.is_ascii_alphabetic()),
        3 => part.bytes().all(|b| b.is_ascii_digit()),
        4 => matches!(part, "hans" | "hant" | "latn" | "cyrl"),
        _ => false,
    };
    (2..=3).contains(&language.len())
        && !HI_MARKS.contains(&language)
        && rest.peek().is_some()
        && rest.all(follows)
        && Language::parse(language).is_some()
}

/// The words of what follows the video's name in a subtitle file name, in lower case. A language
/// and its region stay one word, however they are joined: `pt-br`, `pt_br` and `pt.br`.
pub(crate) fn name_words(rest: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for chunk in rest.split(['.', ' ', '[', ']', '(', ')']) {
        for (n, word) in chunk.split('_').filter(|w| !w.is_empty()).enumerate() {
            if let Some(last) = words.last_mut() {
                let joined = format!("{last}-{word}");
                let one_tag = if n > 0 {
                    is_regional_tag(&joined)
                } else {
                    Language::parse(last).is_some_and(|l| {
                        REGIONS_AFTER_A_DOT
                            .iter()
                            .any(|(code, regions)| l.code2 == *code && regions.contains(&word))
                    })
                };
                if one_tag {
                    *last = joined;
                    continue;
                }
            }
            words.push(word.to_string());
        }
    }
    words
}

/// What the end of a subtitle file name says about it, given the name of the video it belongs
/// to: `Movie.en.hi.srt` is English for the hearing impaired. Bazarr reads the same tokens.
pub fn parse_file_name(video_stem: &str, file_name: &str) -> Option<SubLang> {
    let lower = file_name.to_lowercase();
    let stem = video_stem.to_lowercase();
    let without_ext = lower.rsplit_once('.').map(|(head, _)| head).unwrap_or(&lower);
    let rest = without_ext.strip_prefix(&stem).unwrap_or(without_ext);
    let words = name_words(rest);
    let tokens: Vec<&str> = words.iter().map(String::as_str).collect();
    let mut forced = false;
    let mut hi = false;
    let mut language = None;
    let mut latin = false;
    for token in tokens.iter().rev() {
        if FORCED_MARKS.contains(token) {
            forced = true;
            continue;
        }
        if HI_MARKS.contains(token) {
            hi = true;
            continue;
        }
        // Mostly a part of another name: `Latin American Spanish`, `Serbian Latin`.
        if *token == "latin" {
            latin = true;
            continue;
        }
        if language.is_none()
            && let Some(found) = custom_suffix(token).or_else(|| Language::parse(token))
        {
            language = Some(found);
        }
    }
    // `hi` is the code of Hindi too, and before another mark it is nothing else: Mediarr writes
    // `Movie.hi.forced.srt` and `Movie.hi.hi.srt`.
    if language.is_none()
        && let [.., "hi", mark] = tokens.as_slice()
        && (HI_MARKS.contains(mark) || FORCED_MARKS.contains(mark))
    {
        let forced = FORCED_MARKS.contains(mark);
        return Language::from_code2("hi").map(|language| SubLang { language, forced, hi: !forced });
    }
    language
        .map(|found| variant_in_words(found.code2, &tokens).unwrap_or(found))
        .or_else(|| {
            let america = tokens.iter().any(|t| t.starts_with("america"));
            Language::from_code2(if america { "ea" } else { "la" }).filter(|_| latin)
        })
        .map(|language| SubLang { language, forced, hi: hi && !forced })
}

/// The regional variant that the words around the language name: `Spanish (Latin America)`,
/// `Brazilian.por`.
fn variant_in_words(code2: &str, tokens: &[&str]) -> Option<Language> {
    let names = |starts: &[&str]| tokens.iter().any(|t| starts.iter().any(|s| t.starts_with(s)));
    match code2 {
        "es" if names(&["latin", "latam"]) => Language::from_code2("ea"),
        "pt" if names(&["brazil", "brasil"]) => Language::from_code2("pb"),
        _ => None,
    }
}

/// The many spellings of languages in file names that are no code of theirs: those of the custom
/// languages (Bazarr's `_extensions`), and the countries people write instead.
fn custom_suffix(token: &str) -> Option<Language> {
    const TRADITIONAL: &[&str] =
        &["cht", "tc", "zh-tw", "zht", "zh-hant", "zhhant", "hant", "big5", "traditional"];
    const SIMPLIFIED: &[&str] = &["chs", "sc", "zhs", "zh-hans", "hans", "zhhans", "gb", "simplified"];
    const BRAZIL: &[&str] = &["pt-br", "pob", "pb", "brazilian", "brasil", "brazil"];
    // In a file name `lat` is Latin American far more often than Latin, which is written `la`.
    const LATINO: &[&str] = &["es-mx", "es-419", "es-la", "spl", "ea", "lat", "latino", "latam"];
    const COUNTRIES: &[(&str, &str)] = &[
        ("cn", "zh"),
        ("cz", "cs"),
        ("dk", "da"),
        ("gr", "el"),
        ("jp", "ja"),
        ("rs", "sr"),
        ("ua", "uk"),
        ("vn", "vi"),
    ];
    if TRADITIONAL.contains(&token) || token.contains(['繁', '雙', '體']) {
        return Language::from_code2("zt");
    }
    if SIMPLIFIED.contains(&token) || token.contains(['简', '双', '中']) {
        return Language::from_code2("zh");
    }
    if BRAZIL.contains(&token) {
        return Language::from_code2("pb");
    }
    if LATINO.contains(&token) {
        return Language::from_code2("ea");
    }
    if let Some((_, code)) = COUNTRIES.iter().find(|(country, _)| *country == token) {
        return Language::from_code2(code);
    }
    // Chinese subtitles often have a second language below the first: `chs&eng`.
    let parts = token.split(['&', '+']);
    if parts.clone().nth(1).is_some() {
        return parts
            .filter_map(|part| custom_suffix(part).or_else(|| Language::parse(part)))
            .find(|l| l.official_code2() == "zh");
    }
    None
}
