//! What can go wrong with users, sign-in, requests and issues, said so that a person can act
//! on it.

use mediarr_db::sea_orm::DbErr;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} was not found")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    /// Nobody is signed in, or the credentials given are not accepted.
    #[error("{0}")]
    Unauthorized(String),
    /// Who is signed in may not do this.
    #[error("{0}")]
    Forbidden(String),
    /// The user has used up what they may request.
    #[error("{0}")]
    QuotaExceeded(String),
    /// Safe mode is on, and this would have changed something outside.
    #[error("safe mode is on, so {0} was not done")]
    SafeMode(String),
    /// A service outside could not answer.
    #[error("{0}")]
    Unavailable(String),
    #[error(transparent)]
    Core(#[from] mediarr_core::Error),
    #[error(transparent)]
    Metadata(#[from] mediarr_metadata::Error),
    #[error(transparent)]
    MediaServer(#[from] mediarr_mediaservers::Error),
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

    pub fn forbidden(message: impl std::fmt::Display) -> Self {
        Error::Forbidden(message.to_string())
    }

    pub fn conflict(message: impl std::fmt::Display) -> Self {
        Error::Conflict(message.to_string())
    }
}
