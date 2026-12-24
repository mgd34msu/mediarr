//! What can go wrong when metadata is asked for.

use std::time::Duration;

use crate::model::SourceReport;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    /// No provider that was asked knows the item.
    #[error("{0} was not found")]
    NotFound(String),
    /// The request cannot be answered as it was put: an unknown provider, a media type
    /// without metadata, an identifier of the wrong form.
    #[error("{0}")]
    Invalid(String),
    #[error("{provider} needs a key, and none is set")]
    NoKey { provider: String },
    #[error("{provider} refused the key that is set")]
    KeyRejected { provider: String },
    #[error("{provider} allows no further request for {} seconds", retry_after.as_secs().max(1))]
    RateLimited { provider: String, retry_after: Duration },
    /// A picture is on its way, or left alone after it failed: it can be asked for again later.
    #[error("the picture at {provider} is not here yet")]
    NotYet { provider: String, retry_after: Duration },
    #[error("{provider} could not be reached: {detail}")]
    Unreachable { provider: String, detail: String },
    #[error("{provider} gave an answer that could not be used: {detail}")]
    Unexpected { provider: String, detail: String },
    /// No provider could answer, and none of them said the item does not exist.
    #[error("no metadata provider could answer: {reason}")]
    Unavailable { reason: String, sources: Vec<SourceReport> },
    #[error("{0}")]
    Internal(String),
}

impl Error {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub fn not_found(what: impl Into<String>) -> Self {
        Self::NotFound(what.into())
    }

    /// When it is worth asking the same thing again, for a failure that passes by itself.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimited { retry_after, .. } | Self::NotYet { retry_after, .. } => Some(*retry_after),
            Self::Unreachable { .. } => Some(crate::images::SILENCE),
            _ => None,
        }
    }

    pub(crate) fn unexpected(provider: &str, detail: impl Into<String>) -> Self {
        Self::Unexpected { provider: provider.to_string(), detail: detail.into() }
    }
}

impl From<mediarr_db::sea_orm::DbErr> for Error {
    fn from(error: mediarr_db::sea_orm::DbErr) -> Self {
        Self::Internal(format!("the metadata tables could not be used: {error}"))
    }
}

impl From<mediarr_core::Error> for Error {
    fn from(error: mediarr_core::Error) -> Self {
        match error {
            mediarr_core::Error::Invalid(message) => Self::Invalid(message),
            other => Self::Internal(other.to_string()),
        }
    }
}

/// What a provider could not answer is kept apart from what the library refuses: asking again
/// later can help there.
impl From<Error> for mediarr_core::Error {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound(what) => Self::NotFound(what),
            Error::Invalid(message) => Self::Invalid(message),
            Error::Internal(message) => Self::Internal(message),
            other => Self::Unavailable(other.to_string()),
        }
    }
}

impl From<mediarr_db::Error> for Error {
    fn from(error: mediarr_db::Error) -> Self {
        Self::Internal(error.to_string())
    }
}

impl From<mediarr_fs::FsError> for Error {
    fn from(error: mediarr_fs::FsError) -> Self {
        Self::Internal(format!("the artwork folder could not be used: {error}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
