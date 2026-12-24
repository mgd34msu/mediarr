//! The settings only movies have (upstream Radarr's metadata `CertificationCountry` and
//! `MovieInfoLanguage`).

use mediarr_core::settings::Section;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The countries whose certifications can be shown (upstream's `TMDbCountryCode`), with
/// their names.
pub const CERTIFICATION_COUNTRIES: &[(&str, &str)] = &[
    ("au", "Australia"),
    ("br", "Brazil"),
    ("ca", "Canada"),
    ("fr", "France"),
    ("de", "Germany"),
    ("gb", "United Kingdom"),
    ("in", "India"),
    ("ie", "Ireland"),
    ("it", "Italy"),
    ("nz", "New Zealand"),
    ("ro", "Romania"),
    ("es", "Spain"),
    ("us", "United States"),
];

/// The languages movie titles and overviews can be shown in (upstream's `MovieInfoLanguage`
/// choices that TMDB translates into), by ISO 639-1 code, with a region for variants, and
/// their names.
pub const INFO_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("ar", "Arabic"),
    ("bg", "Bulgarian"),
    ("ca", "Catalan"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("es", "Spanish"),
    ("es-419", "Spanish (Latino)"),
    ("et", "Estonian"),
    ("fa", "Persian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hr", "Croatian"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("is", "Icelandic"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("lt", "Lithuanian"),
    ("lv", "Latvian"),
    ("nl", "Dutch"),
    ("no", "Norwegian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("pt-BR", "Portuguese (Brazil)"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("sr", "Serbian"),
    ("sv", "Swedish"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
    ("zh", "Chinese"),
];

/// How movies are handled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = MovieSettings)]
pub struct MovieSettings {
    /// The country whose age rating is shown and used in names, as a lower-case ISO code.
    pub certification_country: String,
    /// The language a movie's title and overview are shown in, as an ISO 639-1 code, with a
    /// region where that is a variant of its own (`pt-BR`): TMDB's translation into it when
    /// there is one, its English ones when not. Names of files and folders keep the English
    /// title, as upstream's do.
    pub info_language: String,
}

impl Default for MovieSettings {
    fn default() -> Self {
        Self { certification_country: "us".into(), info_language: "en".into() }
    }
}

impl Section for MovieSettings {
    const KEY: &'static str = "movie";

    fn validate(&self) -> Result<(), String> {
        if !CERTIFICATION_COUNTRIES.iter().any(|(code, _)| *code == self.certification_country) {
            return Err(format!(
                "{} is not a country certifications are known for",
                self.certification_country
            ));
        }
        if !INFO_LANGUAGES.iter().any(|(code, _)| *code == self.info_language) {
            return Err(format!(
                "{} is not a language movie information can be shown in",
                self.info_language
            ));
        }
        Ok(())
    }
}
