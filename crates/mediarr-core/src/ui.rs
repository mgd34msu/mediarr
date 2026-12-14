//! Settings of the web interface that hold for the whole installation.

use crate::settings::Section;

/// The installation's interface settings. Each user may choose a language of their own; this
/// is the language for everyone who has not, and for the sign-in page.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UiSettings {
    /// The language of the interface, as a language tag (`en`, `de`, `pt-BR`); empty for the
    /// language each browser asks for.
    pub ui_language: String,
}

/// Whether `tag` is shaped like a language tag: letters, digits, `-` and `_`, at most 20.
pub fn is_language_tag(tag: &str) -> bool {
    tag.len() <= 20 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Section for UiSettings {
    const KEY: &'static str = "ui";

    fn validate(&self) -> std::result::Result<(), String> {
        if !is_language_tag(&self.ui_language) {
            return Err("give the language of the interface as a code, such as en or pt-BR".into());
        }
        Ok(())
    }
}
