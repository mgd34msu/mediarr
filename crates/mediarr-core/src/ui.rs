//! Settings of the web interface that hold for the whole installation. They are kept with
//! the other interface settings in [`crate::host::UiSettings`]: the language there is the
//! language for everyone who has not chosen one of their own, and for the sign-in page.

pub use crate::host::UiSettings;

/// Whether `tag` is shaped like a language tag: letters, digits, `-` and `_`, at most 20.
pub fn is_language_tag(tag: &str) -> bool {
    tag.len() <= 20 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}
