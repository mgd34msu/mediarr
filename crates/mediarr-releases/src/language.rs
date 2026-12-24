//! Languages, numbered as Radarr numbers them; Lidarr's numbers are the first of the same
//! list. Sonarr numbers the languages from 26 on in an order of its own, so a number read
//! from or written for a series application goes through [`Language::from_upstream_id`] and
//! [`Language::upstream_id`]. The languages only Sonarr has are numbered from 101 here, out
//! of the way of the numbers Radarr may still give out. Reference:
//! reference/*/src/NzbDrone.Core/Languages/Language.cs.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::kind::ReleaseKind;

/// How a language is written in the API.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ReleaseLanguage)]
pub struct LanguageResource {
    pub id: i32,
    pub name: String,
}

/// A language. Serialized as `{ "id", "name" }`; read back from the id alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Language {
    pub id: i32,
}

/// The first number at which Sonarr's list differs.
const SONARR_REORDERED_FROM: i32 = 26;

/// Sonarr's languages from [`SONARR_REORDERED_FROM`] on, in the order of its numbers.
const SONARR_REORDERED: [Language; 28] = [
    Language::ARABIC,
    Language::HINDI,
    Language::BULGARIAN,
    Language::MALAYALAM,
    Language::UKRAINIAN,
    Language::SLOVAK,
    Language::THAI,
    Language::PORTUGUESE_BR,
    Language::SPANISH_LATINO,
    Language::ROMANIAN,
    Language::LATVIAN,
    Language::PERSIAN,
    Language::CATALAN,
    Language::CROATIAN,
    Language::SERBIAN,
    Language::BOSNIAN,
    Language::ESTONIAN,
    Language::TAMIL,
    Language::INDONESIAN,
    Language::MACEDONIAN,
    Language::SLOVENIAN,
    Language::AZERBAIJANI,
    Language::UZBEK,
    Language::MALAY,
    Language::URDU,
    Language::ROMANSH,
    Language::GEORGIAN,
    Language::IRISH,
];

/// A language Sonarr has no number for is written for it as this plus Mediarr's number, which
/// Sonarr refuses instead of taking it for another language.
const NO_SONARR_NUMBER: i32 = 1000;

const TABLE: &[(i32, &str)] = &[
    (0, "Unknown"),
    (1, "English"),
    (2, "French"),
    (3, "Spanish"),
    (4, "German"),
    (5, "Italian"),
    (6, "Danish"),
    (7, "Dutch"),
    (8, "Japanese"),
    (9, "Icelandic"),
    (10, "Chinese"),
    (11, "Russian"),
    (12, "Polish"),
    (13, "Vietnamese"),
    (14, "Swedish"),
    (15, "Norwegian"),
    (16, "Finnish"),
    (17, "Turkish"),
    (18, "Portuguese"),
    (19, "Flemish"),
    (20, "Greek"),
    (21, "Korean"),
    (22, "Hungarian"),
    (23, "Hebrew"),
    (24, "Lithuanian"),
    (25, "Czech"),
    (26, "Hindi"),
    (27, "Romanian"),
    (28, "Thai"),
    (29, "Bulgarian"),
    (30, "Portuguese (Brazil)"),
    (31, "Arabic"),
    (32, "Ukrainian"),
    (33, "Persian"),
    (34, "Bengali"),
    (35, "Slovak"),
    (36, "Latvian"),
    (37, "Spanish (Latino)"),
    (38, "Catalan"),
    (39, "Croatian"),
    (40, "Serbian"),
    (41, "Bosnian"),
    (42, "Estonian"),
    (43, "Tamil"),
    (44, "Indonesian"),
    (45, "Telugu"),
    (46, "Macedonian"),
    (47, "Slovenian"),
    (48, "Malayalam"),
    (49, "Kannada"),
    (50, "Albanian"),
    (51, "Afrikaans"),
    (52, "Marathi"),
    (53, "Tagalog"),
    (54, "Urdu"),
    (55, "Romansh"),
    (56, "Mongolian"),
    (57, "Georgian"),
    (58, "Irish"),
    (101, "Azerbaijani"),
    (102, "Uzbek"),
    (103, "Malay"),
    (-1, "Any"),
    (-2, "Original"),
];

/// The ISO 639-1 and 639-2 codes of each language, with the codes of its own that TMDB uses, `cn`
/// for Cantonese and `mo` for Moldovan, and those TheTVDB uses for forms of Chinese: `yue` for
/// Cantonese and `zhtw` for that of Taiwan (upstream's `IsoLanguages`).
const ISO_CODES: &[(Language, &str)] = &[
    (Language::ENGLISH, "en eng"),
    (Language::FRENCH, "fr fra fre"),
    (Language::SPANISH, "es spa"),
    (Language::GERMAN, "de deu ger"),
    (Language::ITALIAN, "it ita"),
    (Language::DANISH, "da dan"),
    (Language::DUTCH, "nl nld dut"),
    (Language::JAPANESE, "ja jpn"),
    (Language::ICELANDIC, "is isl ice"),
    (Language::CHINESE, "zh zho chi cn yue zhtw"),
    (Language::RUSSIAN, "ru rus"),
    (Language::POLISH, "pl pol"),
    (Language::VIETNAMESE, "vi vie"),
    (Language::SWEDISH, "sv swe"),
    (Language::NORWEGIAN, "no nor nb nob nn nno"),
    (Language::FINNISH, "fi fin"),
    (Language::TURKISH, "tr tur"),
    (Language::PORTUGUESE, "pt por"),
    (Language::GREEK, "el ell gre"),
    (Language::KOREAN, "ko kor"),
    (Language::HUNGARIAN, "hu hun"),
    (Language::HEBREW, "he heb"),
    (Language::LITHUANIAN, "lt lit"),
    (Language::CZECH, "cs ces cze"),
    (Language::HINDI, "hi hin"),
    (Language::ROMANIAN, "ro ron rum mo"),
    (Language::THAI, "th tha"),
    (Language::BULGARIAN, "bg bul"),
    (Language::ARABIC, "ar ara"),
    (Language::UKRAINIAN, "uk ukr"),
    (Language::PERSIAN, "fa fas per"),
    (Language::BENGALI, "bn ben"),
    (Language::SLOVAK, "sk slk slo"),
    (Language::LATVIAN, "lv lav"),
    (Language::CATALAN, "ca cat"),
    (Language::CROATIAN, "hr hrv"),
    (Language::SERBIAN, "sr srp"),
    (Language::BOSNIAN, "bs bos"),
    (Language::ESTONIAN, "et est"),
    (Language::TAMIL, "ta tam"),
    (Language::INDONESIAN, "id ind"),
    (Language::TELUGU, "te tel"),
    (Language::MACEDONIAN, "mk mkd mac"),
    (Language::SLOVENIAN, "sl slv"),
    (Language::MALAYALAM, "ml mal"),
    (Language::KANNADA, "kn kan"),
    (Language::ALBANIAN, "sq sqi alb"),
    (Language::AFRIKAANS, "af afr"),
    (Language::MARATHI, "mr mar"),
    (Language::TAGALOG, "tl tgl fil"),
    (Language::URDU, "ur urd"),
    (Language::ROMANSH, "rm roh"),
    (Language::MONGOLIAN, "mn mon"),
    (Language::GEORGIAN, "ka kat geo"),
    (Language::IRISH, "ga gle"),
    (Language::AZERBAIJANI, "az aze"),
    (Language::UZBEK, "uz uzb"),
    (Language::MALAY, "ms msa may"),
];

impl Language {
    pub const UNKNOWN: Language = Language { id: 0 };
    pub const ENGLISH: Language = Language { id: 1 };
    pub const FRENCH: Language = Language { id: 2 };
    pub const SPANISH: Language = Language { id: 3 };
    pub const GERMAN: Language = Language { id: 4 };
    pub const ITALIAN: Language = Language { id: 5 };
    pub const DANISH: Language = Language { id: 6 };
    pub const DUTCH: Language = Language { id: 7 };
    pub const JAPANESE: Language = Language { id: 8 };
    pub const ICELANDIC: Language = Language { id: 9 };
    pub const CHINESE: Language = Language { id: 10 };
    pub const RUSSIAN: Language = Language { id: 11 };
    pub const POLISH: Language = Language { id: 12 };
    pub const VIETNAMESE: Language = Language { id: 13 };
    pub const SWEDISH: Language = Language { id: 14 };
    pub const NORWEGIAN: Language = Language { id: 15 };
    pub const FINNISH: Language = Language { id: 16 };
    pub const TURKISH: Language = Language { id: 17 };
    pub const PORTUGUESE: Language = Language { id: 18 };
    pub const FLEMISH: Language = Language { id: 19 };
    pub const GREEK: Language = Language { id: 20 };
    pub const KOREAN: Language = Language { id: 21 };
    pub const HUNGARIAN: Language = Language { id: 22 };
    pub const HEBREW: Language = Language { id: 23 };
    pub const LITHUANIAN: Language = Language { id: 24 };
    pub const CZECH: Language = Language { id: 25 };
    pub const HINDI: Language = Language { id: 26 };
    pub const ROMANIAN: Language = Language { id: 27 };
    pub const THAI: Language = Language { id: 28 };
    pub const BULGARIAN: Language = Language { id: 29 };
    pub const PORTUGUESE_BR: Language = Language { id: 30 };
    pub const ARABIC: Language = Language { id: 31 };
    pub const UKRAINIAN: Language = Language { id: 32 };
    pub const PERSIAN: Language = Language { id: 33 };
    pub const BENGALI: Language = Language { id: 34 };
    pub const SLOVAK: Language = Language { id: 35 };
    pub const LATVIAN: Language = Language { id: 36 };
    pub const SPANISH_LATINO: Language = Language { id: 37 };
    pub const CATALAN: Language = Language { id: 38 };
    pub const CROATIAN: Language = Language { id: 39 };
    pub const SERBIAN: Language = Language { id: 40 };
    pub const BOSNIAN: Language = Language { id: 41 };
    pub const ESTONIAN: Language = Language { id: 42 };
    pub const TAMIL: Language = Language { id: 43 };
    pub const INDONESIAN: Language = Language { id: 44 };
    pub const TELUGU: Language = Language { id: 45 };
    pub const MACEDONIAN: Language = Language { id: 46 };
    pub const SLOVENIAN: Language = Language { id: 47 };
    pub const MALAYALAM: Language = Language { id: 48 };
    pub const KANNADA: Language = Language { id: 49 };
    pub const ALBANIAN: Language = Language { id: 50 };
    pub const AFRIKAANS: Language = Language { id: 51 };
    pub const MARATHI: Language = Language { id: 52 };
    pub const TAGALOG: Language = Language { id: 53 };
    pub const URDU: Language = Language { id: 54 };
    pub const ROMANSH: Language = Language { id: 55 };
    pub const MONGOLIAN: Language = Language { id: 56 };
    pub const GEORGIAN: Language = Language { id: 57 };
    pub const IRISH: Language = Language { id: 58 };
    pub const AZERBAIJANI: Language = Language { id: 101 };
    pub const UZBEK: Language = Language { id: 102 };
    pub const MALAY: Language = Language { id: 103 };
    /// In a profile: any language is accepted.
    pub const ANY: Language = Language { id: -1 };
    /// In a profile or custom format: the title's original language.
    pub const ORIGINAL: Language = Language { id: -2 };

    /// The language with this id, when there is one.
    pub fn find(id: i32) -> Option<Language> {
        TABLE.iter().any(|(i, _)| *i == id).then_some(Language { id })
    }

    /// The language the upstream application of this kind means by `id`: Sonarr for
    /// episodes, Radarr for films, Lidarr for music.
    pub fn from_upstream_id(kind: ReleaseKind, id: i32) -> Option<Language> {
        if kind != ReleaseKind::Episode || id < SONARR_REORDERED_FROM {
            return Language::find(id);
        }
        if id >= NO_SONARR_NUMBER {
            let found = Language::find(id - NO_SONARR_NUMBER)?;
            return (found.upstream_id(kind) == id).then_some(found);
        }
        SONARR_REORDERED.get(usize::try_from(id - SONARR_REORDERED_FROM).ok()?).copied()
    }

    /// The number the upstream application of this kind has for the language.
    pub fn upstream_id(self, kind: ReleaseKind) -> i32 {
        if kind != ReleaseKind::Episode {
            return self.id;
        }
        match SONARR_REORDERED.iter().zip(SONARR_REORDERED_FROM..).find(|(l, _)| **l == self) {
            Some((_, id)) => id,
            None if self.id < SONARR_REORDERED_FROM => self.id,
            None => NO_SONARR_NUMBER + self.id,
        }
    }

    /// The language with this name, compared without regard to case.
    pub fn by_name(name: &str) -> Option<Language> {
        TABLE
            .iter()
            .find(|(_, n)| {
                n.eq_ignore_ascii_case(name) || n.replace(['(', ')', ' '], "").eq_ignore_ascii_case(name)
            })
            .map(|(id, _)| Language { id: *id })
    }

    /// The language with this two- or three-letter code, compared without regard to case.
    pub fn by_code(code: &str) -> Option<Language> {
        let code = code.trim();
        ISO_CODES
            .iter()
            .find(|(_, codes)| codes.split(' ').any(|c| c.eq_ignore_ascii_case(code)))
            .map(|(language, _)| *language)
    }

    pub fn name(self) -> &'static str {
        TABLE.iter().find(|(i, _)| *i == self.id).map_or("Unknown", |(_, n)| n)
    }

    /// Every language, in upstream order, with Any and Original last.
    pub fn all() -> Vec<Language> {
        TABLE.iter().map(|(id, _)| Language { id: *id }).collect()
    }

    /// The languages a release or file can be in: all but Any and Original.
    pub fn real() -> Vec<Language> {
        TABLE.iter().filter(|(id, _)| *id >= 0).map(|(id, _)| Language { id: *id }).collect()
    }
}

impl std::fmt::Display for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl Serialize for Language {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Language", 2)?;
        st.serialize_field("id", &self.id)?;
        st.serialize_field("name", self.name())?;
        st.end()
    }
}

impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Given {
            Id(i32),
            Object { id: i32 },
        }
        let id = match Given::deserialize(d)? {
            Given::Id(id) | Given::Object { id } => id,
        };
        Language::find(id).ok_or_else(|| serde::de::Error::custom(format!("{id} is not a known language")))
    }
}

impl utoipa::PartialSchema for Language {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        <LanguageResource as utoipa::PartialSchema>::schema()
    }
}

impl ToSchema for Language {
    fn name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("ReleaseLanguage")
    }
}
