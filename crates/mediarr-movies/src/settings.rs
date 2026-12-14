//! The settings only movies have (upstream Radarr's metadata `CertificationCountry`).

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

/// How movies are handled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = MovieSettings)]
pub struct MovieSettings {
    /// The country whose age rating is shown and used in names, as a lower-case ISO code.
    pub certification_country: String,
}

impl Default for MovieSettings {
    fn default() -> Self {
        Self { certification_country: "us".into() }
    }
}

impl Section for MovieSettings {
    const KEY: &'static str = "movie";

    fn validate(&self) -> Result<(), String> {
        if CERTIFICATION_COUNTRIES.iter().any(|(code, _)| *code == self.certification_country) {
            Ok(())
        } else {
            Err(format!("{} is not a country certifications are known for", self.certification_country))
        }
    }
}
