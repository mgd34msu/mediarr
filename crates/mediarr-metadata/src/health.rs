//! What the health page says about metadata.

use std::sync::Arc;

use mediarr_core::health::{HealthCheck, HealthIssue, Level};

use crate::fetch::PROVIDER_EVENT;
use crate::gateway::{CACHE_EVENT, Gateway, SOURCE_EVENT};

const TRIGGERS: [&str; 3] = [PROVIDER_EVENT, SOURCE_EVENT, "settings/metadata"];

/// A provider refused the key the user entered.
#[derive(Debug)]
pub struct KeyRejectedCheck(pub Arc<Gateway>);

#[async_trait::async_trait]
impl HealthCheck for KeyRejectedCheck {
    fn name(&self) -> &'static str {
        "MetadataKeyRejected"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        self.0
            .refused_keys()
            .into_iter()
            .map(|name| {
                HealthIssue::new(
                    Level::Error,
                    format!("{name} refused the key that is set for it. Enter a valid key in the metadata settings."),
                )
            })
            .collect()
    }
}

/// A media type is in use and none of the providers of its details can be asked.
#[derive(Debug)]
pub struct NoUsableProviderCheck(pub Arc<Gateway>);

#[async_trait::async_trait]
impl HealthCheck for NoUsableProviderCheck {
    fn name(&self) -> &'static str {
        "MetadataNoUsableProvider"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        self.0
            .starving()
            .await
            .into_iter()
            .map(|(media, reasons)| {
                HealthIssue::new(
                    Level::Error,
                    format!(
                        "No metadata provider for {} can be used: {}. Enter a key in the metadata settings, or put a provider that needs none into the order.",
                        media.plural.to_lowercase(),
                        reasons.join("; ")
                    ),
                )
            })
            .collect()
    }
}

/// Series of the library stay as they are, because the provider they come from has no key.
#[derive(Debug)]
pub struct SeriesWithoutKeyCheck(pub Arc<Gateway>);

#[async_trait::async_trait]
impl HealthCheck for SeriesWithoutKeyCheck {
    fn name(&self) -> &'static str {
        "MetadataSeriesWithoutKey"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let lacking = match self.0.series_without_key().await {
            Ok(lacking) => lacking,
            Err(error) => {
                tracing::warn!(%error, "the series whose provider has no key could not be counted");
                return Vec::new();
            }
        };
        lacking
            .into_iter()
            .map(|(name, count)| {
                let which = match count {
                    1 => "One series takes its seasons and episodes".to_string(),
                    _ => format!("{count} series take their seasons and episodes"),
                };
                HealthIssue::new(
                    Level::Warning,
                    format!(
                        "{which} from {name}, which needs a key, and none is set. Nothing about them is read again until there is one, because other providers number seasons and episodes in their own way. Enter a key for {name} in the metadata settings."
                    ),
                )
            })
            .collect()
    }
}

/// The pictures in use do not fit into the room they are given.
#[derive(Debug)]
pub struct PictureRoomCheck(pub Arc<Gateway>);

#[async_trait::async_trait]
impl HealthCheck for PictureRoomCheck {
    fn name(&self) -> &'static str {
        "MetadataPictureRoom"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec![CACHE_EVENT, "settings/metadata"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let issue = |allowed: u32| {
            HealthIssue::new(
                Level::Notice,
                format!(
                    "The pictures of the library need more room than the {allowed} MB they are given, so pictures seen in the last days were removed and have to be fetched again. Raise \"Most megabytes of pictures\" in the metadata settings."
                ),
            )
        };
        self.0.pictures_out_of_room().map(issue).into_iter().collect()
    }
}

/// A provider that asks for a contact was asked without one.
#[derive(Debug)]
pub struct ContactMissingCheck(pub Arc<Gateway>);

#[async_trait::async_trait]
impl HealthCheck for ContactMissingCheck {
    fn name(&self) -> &'static str {
        "MetadataContactMissing"
    }

    fn triggers(&self) -> Vec<&'static str> {
        TRIGGERS.to_vec()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        self.0
            .asked_without_contact()
            .into_iter()
            .map(|name| {
                HealthIssue::new(
                    Level::Warning,
                    format!(
                        "{name} asks every application to say how its operator can be reached, and no contact is set. Requests go out with the name and version of the application only. Enter an e-mail address or a web address as the contact in the metadata settings."
                    ),
                )
            })
            .collect()
    }
}
