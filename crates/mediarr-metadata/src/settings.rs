//! What the user decides about metadata, apart from the keys.
//!
//! The keys are not here: they are kept with the provider's state, never leave the gateway
//! and are not part of any settings document or event.

use std::collections::BTreeMap;

use mediarr_core::settings::Section;
use serde::{Deserialize, Serialize};

/// The providers one media type takes its metadata from, each list in order of preference.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceOrder {
    /// Providers of search, lookup and details. The first that knows a title supplies it;
    /// the ones after it fill what it left empty.
    pub lookup: Vec<String>,
    /// Providers of artwork.
    pub artwork: Vec<String>,
    /// Providers of scene and anime numbering.
    pub mappings: Vec<String>,
}

/// How much the cache may hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CacheLimits {
    /// The most megabytes of answers kept; the least recently used go first.
    pub max_megabytes: u32,
    /// How many days an answer is kept after it went out of date, to be served when its
    /// provider cannot be asked.
    pub keep_stale_days: u32,
    /// The most megabytes of pictures kept.
    pub image_max_megabytes: u32,
    /// How many days a picture is kept after it was last asked for.
    pub image_keep_days: u32,
}

impl Default for CacheLimits {
    fn default() -> Self {
        Self { max_megabytes: 512, keep_stale_days: 30, image_max_megabytes: 2048, image_keep_days: 180 }
    }
}

/// The stored settings. Media types that are not mentioned use the order they declared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MetadataSettings {
    /// How the operator of this installation can be reached, for providers that ask: an
    /// e-mail address or the address of a page. Empty when the user gave none.
    pub contact: String,
    /// The longest a request waits for a provider's rate limit before the next provider or
    /// the cache is used instead.
    pub longest_wait_seconds: u64,
    pub sources: BTreeMap<String, SourceOrder>,
    pub cache: CacheLimits,
}

impl Default for MetadataSettings {
    fn default() -> Self {
        Self {
            contact: String::new(),
            longest_wait_seconds: 10,
            sources: BTreeMap::new(),
            cache: CacheLimits::default(),
        }
    }
}

impl Section for MetadataSettings {
    const KEY: &'static str = "metadata";

    fn validate(&self) -> Result<(), String> {
        check_contact(&self.contact)?;
        if self.longest_wait_seconds > 120 {
            return Err("the longest wait for a rate limit is at most 120 seconds".into());
        }
        let limits = &self.cache;
        if limits.max_megabytes == 0 || limits.image_max_megabytes == 0 {
            return Err("the cache needs room for at least one megabyte".into());
        }
        if limits.keep_stale_days > 3650 || limits.image_keep_days == 0 || limits.image_keep_days > 3650 {
            return Err("the days to keep cached answers and pictures must be between 1 and 3650".into());
        }
        Ok(())
    }
}

/// A contact is sent in a header, between brackets: one line of plain characters without
/// brackets.
pub fn check_contact(contact: &str) -> Result<(), String> {
    if contact.len() > 200 {
        return Err("the contact is at most 200 characters".into());
    }
    if contact.chars().any(|c| !(' '..='~').contains(&c) || c == '(' || c == ')') {
        return Err("the contact is an e-mail address or a web address: plain characters, no brackets".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_must_fit_in_a_header() {
        for good in ["", "admin@example.org", "https://example.org/contact", "me at example dot org"] {
            assert_eq!(check_contact(good), Ok(()), "{good}");
        }
        for bad in ["a\nb", "tab\there", "(nested)", "caf\u{e9}@example.org", &"x".repeat(201)] {
            assert!(check_contact(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn stored_settings_are_checked() {
        assert_eq!(MetadataSettings::default().validate(), Ok(()));
        let mut settings = MetadataSettings { longest_wait_seconds: 121, ..Default::default() };
        assert!(settings.validate().is_err());
        settings.longest_wait_seconds = 0;
        assert_eq!(settings.validate(), Ok(()));
        settings.cache.max_megabytes = 0;
        assert!(settings.validate().is_err());
        settings.cache = CacheLimits { image_keep_days: 0, ..CacheLimits::default() };
        assert!(settings.validate().is_err());
        settings.cache = CacheLimits::default();
        settings.contact = "line\nbreak".into();
        assert!(settings.validate().is_err());
    }
}
