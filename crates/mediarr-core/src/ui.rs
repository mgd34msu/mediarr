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
    /// The application's name in the title bar, on the sign-in page and in notifications;
    /// empty for `Mediarr`.
    pub application_title: String,
    /// The address people reach the application at (`https://media.example.org`), for the
    /// links and pictures of notifications and email; empty for the address it listens on.
    pub application_url: String,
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
        if self.application_title.chars().count() > 100 {
            return Err("the application title is at most 100 characters".into());
        }
        let url = self.application_url.trim();
        if !url.is_empty() && !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("the application URL starts with http:// or https://".into());
        }
        if url.len() > 500 || url.contains(char::is_whitespace) {
            return Err("the application URL is an address without spaces, at most 500 characters".into());
        }
        Ok(())
    }
}
