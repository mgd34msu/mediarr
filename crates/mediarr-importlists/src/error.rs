//! What can go wrong with import lists, said so that a person can act on it.

use std::time::Duration;

use mediarr_db::sea_orm::DbErr;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The named thing does not exist.
    #[error("{0} was not found")]
    NotFound(String),
    /// The request itself is wrong; the message says what to change.
    #[error("{0}")]
    Invalid(String),
    /// The request cannot be carried out in the current state.
    #[error("{0}")]
    Conflict(String),
    /// The list could not be read: the service is down, refused, or answered with something
    /// that is not a list. Such failures count against the list.
    #[error("{0}")]
    Fetch(String),
    /// The service asked to be left alone for a while.
    #[error("the service allows no further request for {} seconds", retry_after.as_secs())]
    RateLimited { retry_after: Duration },
    /// The list needs a sign-in that has not been made (or has been lost).
    #[error("{0}")]
    NotSignedIn(String),
    /// Safe mode is on, and this would have sent something other than a read.
    #[error("safe mode is on, so {0} was not done")]
    SafeMode(String),
    #[error(transparent)]
    Core(#[from] mediarr_core::Error),
    #[error("database error: {0}")]
    Db(#[from] DbErr),
    #[error("{0}")]
    Internal(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl mediarr_db::WriteError for Error {
    fn database_error(&self) -> Option<&DbErr> {
        match self {
            Error::Db(error) => Some(error),
            Error::Core(error) => mediarr_db::WriteError::database_error(error),
            _ => None,
        }
    }
}

impl Error {
    pub fn invalid(message: impl std::fmt::Display) -> Self {
        Error::Invalid(message.to_string())
    }

    pub fn not_found(what: impl std::fmt::Display) -> Self {
        Error::NotFound(what.to_string())
    }

    pub fn fetch(message: impl std::fmt::Display) -> Self {
        Error::Fetch(message.to_string())
    }

    /// The error of a request that did not get through, or was refused on the way. The address
    /// that was asked is never in it: it can hold a key, and the message is stored, shown and
    /// logged.
    pub fn from_http(what: &str, error: mediarr_http::Error) -> Self {
        let why = match error {
            mediarr_http::Error::Refused { guard, reason, .. } => {
                return Error::Fetch(format!(
                    "the request to {what} was refused by the outbound guard {guard}: {reason}"
                ));
            }
            mediarr_http::Error::Transport(error) => {
                let error = error.without_url();
                let mut why = error.to_string();
                let mut cause = std::error::Error::source(&error);
                while let Some(inner) = cause {
                    why = format!("{why}: {inner}");
                    cause = inner.source();
                }
                why
            }
            mediarr_http::Error::TooManyRedirects(_) => "too many redirects".into(),
            mediarr_http::Error::InvalidUrl(_) => "the address is not valid".into(),
            other => other.to_string(),
        };
        Error::Fetch(format!("{what} could not be reached: {why}"))
    }
}

impl From<mediarr_metadata::Error> for Error {
    fn from(error: mediarr_metadata::Error) -> Self {
        match error {
            mediarr_metadata::Error::RateLimited { retry_after, .. } => Error::RateLimited { retry_after },
            mediarr_metadata::Error::NoKey { provider } => Error::Invalid(format!(
                "{provider} needs a key before its lists can be read; enter it under Settings > Metadata"
            )),
            mediarr_metadata::Error::Invalid(message) => Error::Invalid(message),
            other => Error::Fetch(other.to_string()),
        }
    }
}

impl From<Error> for mediarr_core::Error {
    fn from(error: Error) -> Self {
        match error {
            Error::Core(error) => error,
            Error::NotFound(what) => mediarr_core::Error::NotFound(what),
            Error::Invalid(message) | Error::NotSignedIn(message) => mediarr_core::Error::Invalid(message),
            Error::Conflict(message) => mediarr_core::Error::Conflict(message),
            Error::Db(error) => mediarr_core::Error::Query(error),
            other => mediarr_core::Error::Internal(other.to_string()),
        }
    }
}
