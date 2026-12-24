//! The words of the interface, by language (upstream's localization API): the catalogues the
//! web interface reads, served for programs that show Mediarr's words themselves.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use mediarr_core::Core;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, ApiResult, Path, answers};

#[derive(rust_embed::RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../web/src/i18n"]
struct Catalogues;

/// The languages there is a catalogue of, by tag, with their names in English.
const LANGUAGES: [(&str, &str); 49] = [
    ("en", "English"),
    ("ar", "Arabic"),
    ("bg", "Bulgarian"),
    ("bn", "Bengali"),
    ("bs", "Bosnian"),
    ("ca", "Catalan"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("es", "Spanish"),
    ("es-MX", "Spanish (Mexico)"),
    ("et", "Estonian"),
    ("eu", "Basque"),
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
    ("kab", "Kabyle"),
    ("ko", "Korean"),
    ("lb", "Luxembourgish"),
    ("lt", "Lithuanian"),
    ("lv", "Latvian"),
    ("nb-NO", "Norwegian Bokmål"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("pt-BR", "Portuguese (Brazil)"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("sq", "Albanian"),
    ("sr", "Serbian"),
    ("sv", "Swedish"),
    ("ta", "Tamil"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
    ("zh-Hans", "Chinese (Simplified)"),
    ("zh-Hant", "Chinese (Traditional)"),
];

/// The words of the interface in one language.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LocalizationStrings {
    /// The language the words are in.
    pub language: String,
    /// Each English text of the interface, and what it is in that language. Words with no
    /// translation are in English.
    pub strings: BTreeMap<String, String>,
}

/// A language the interface can be shown in.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LocalizationOption {
    /// The language tag, as `uiLanguage` takes it.
    pub value: String,
    pub name: String,
}

fn catalogue(tag: &str) -> Option<BTreeMap<String, String>> {
    let file = Catalogues::get(&format!("{tag}.json"))?;
    serde_json::from_slice(&file.data).ok()
}

/// The tag of the catalogue for a language tag: itself, else its language alone, else English.
/// The same choice as the web interface makes (`catalogueFor` in `web/src/lib/locales.ts`), so
/// that a tag gives the same language in both.
fn resolve(tag: &str) -> &'static str {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    let known = |wanted: &str| {
        LANGUAGES.iter().find(|(known, _)| known.eq_ignore_ascii_case(wanted)).map(|(known, _)| *known)
    };
    if let Some(exact) = known(&tag) {
        return exact;
    }
    let mut parts = tag.split('-');
    match parts.next().unwrap_or_default() {
        // Chinese is told apart by the script, which a region stands for when none is named.
        "zh" if parts.any(|part| matches!(part, "hant" | "tw" | "hk" | "mo")) => "zh-Hant",
        "zh" => "zh-Hans",
        "no" | "nb" | "nn" => "nb-NO",
        language => known(language).unwrap_or("en"),
    }
}

fn strings_for(tag: &'static str) -> Result<LocalizationStrings, ApiError> {
    let mut strings = catalogue("en").ok_or_else(|| {
        ApiError::from(mediarr_core::Error::Internal("the English catalogue is missing".into()))
    })?;
    // A regional catalogue stands on its language's where it has no word of its own.
    let fallback = match tag {
        "es-MX" => Some("es"),
        _ => None,
    };
    for one in fallback.into_iter().chain(std::iter::once(tag)) {
        for (key, value) in catalogue(one).unwrap_or_default() {
            if !value.is_empty() {
                strings.insert(key, value);
            }
        }
    }
    Ok(LocalizationStrings { language: tag.to_string(), strings })
}

/// The words of the interface in the installation's language (the interface settings'
/// language; English when none is set).
#[utoipa::path(
    get,
    path = "/localization",
    operation_id = "getLocalization",
    tag = "Localization",
    responses((status = 200, description = "The words", body = LocalizationStrings), answers::Internal)
)]
pub async fn installation(State(core): State<Core>) -> ApiResult<LocalizationStrings> {
    let ui: mediarr_core::host::UiSettings = core.settings().get();
    Ok(Json(strings_for(resolve(&ui.ui_language))?))
}

/// The words of the interface in one language, by its tag (`de`, `pt-BR`); a language there is
/// no catalogue of gets its base language's, else English.
#[utoipa::path(
    get,
    path = "/localization/{id}",
    operation_id = "getLocalizationOf",
    tag = "Localization",
    params(("id", description = "The language tag, for example `de` or `pt-BR`")),
    responses((status = 200, description = "The words", body = LocalizationStrings), answers::Internal)
)]
pub async fn of_language(Path(id): Path<String>) -> ApiResult<LocalizationStrings> {
    Ok(Json(strings_for(resolve(&id))?))
}

/// The languages the interface can be shown in.
#[utoipa::path(
    get,
    path = "/localization/options",
    operation_id = "listLocalizationOptions",
    tag = "Localization",
    responses((status = 200, description = "The languages", body = Vec<LocalizationOption>))
)]
pub async fn options() -> Json<Vec<LocalizationOption>> {
    Json(
        LANGUAGES
            .iter()
            .filter(|(tag, _)| Catalogues::get(&format!("{tag}.json")).is_some())
            .map(|(tag, name)| LocalizationOption { value: (*tag).to_string(), name: (*name).to_string() })
            .collect(),
    )
}

pub fn routes() -> OpenApiRouter<Core> {
    OpenApiRouter::new().routes(routes!(installation)).routes(routes!(options)).routes(routes!(of_language))
}
