//! What can go wrong with notifications, said so that a person can act on it.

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
    /// Safe mode, the HTTP gate or a guard stopped it.
    #[error("{0}")]
    Refused(String),
    /// The service could not be reached.
    #[error("{service} could not be reached: {message}")]
    Unreachable { service: String, message: String },
    /// The service refused the credentials it was given.
    #[error("{service} refused the credentials: {message}")]
    Authentication { service: String, message: String },
    /// The service answered, but with an error of its own.
    #[error("{service}: {message}")]
    Service { service: String, message: String },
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

    pub fn service(service: &str, message: impl std::fmt::Display) -> Self {
        Error::Service { service: service.to_string(), message: message.to_string() }
    }

    /// Whether the target itself is the trouble: it could not be reached, refused the
    /// credentials, or answered with an error. Such failures count against the target.
    pub fn is_target_failure(&self) -> bool {
        matches!(
            self,
            Error::Unreachable { .. }
                | Error::Authentication { .. }
                | Error::Service { .. }
                | Error::Refused(_)
        )
    }
}

impl From<mediarr_http::Error> for Error {
    fn from(error: mediarr_http::Error) -> Self {
        match error {
            mediarr_http::Error::Refused { .. } => Error::Refused(error.to_string()),
            mediarr_http::Error::Transport(e) => {
                Error::Unreachable { service: "the service".into(), message: e.without_url().to_string() }
            }
            other => Error::Invalid(other.to_string()),
        }
    }
}

impl From<mediarr_http::mail::MailError> for Error {
    fn from(error: mediarr_http::mail::MailError) -> Self {
        use mediarr_http::mail::MailError;
        match &error {
            MailError::Refused(_) => Error::Refused(error.to_string()),
            MailError::Invalid(_) => Error::Invalid(error.to_string()),
            e if e.is_authentication() => {
                Error::Authentication { service: "the mail server".into(), message: error.to_string() }
            }
            MailError::Connect { .. } | MailError::Timeout | MailError::Io(_) | MailError::Tls(_) => {
                Error::Unreachable { service: "the mail server".into(), message: error.to_string() }
            }
            _ => Error::Service { service: "the mail server".into(), message: error.to_string() },
        }
    }
}

impl From<mediarr_fs::FsError> for Error {
    fn from(error: mediarr_fs::FsError) -> Self {
        if error.is_safe_mode() {
            Error::Refused(error.to_string())
        } else {
            Error::Internal(error.to_string())
        }
    }
}

impl From<Error> for mediarr_core::Error {
    fn from(error: Error) -> Self {
        match error {
            Error::Core(error) => error,
            Error::NotFound(what) => mediarr_core::Error::NotFound(what),
            Error::Invalid(message) => mediarr_core::Error::Invalid(message),
            Error::Conflict(message) => mediarr_core::Error::Conflict(message),
            Error::Db(error) => mediarr_core::Error::Query(error),
            other => mediarr_core::Error::Internal(other.to_string()),
        }
    }
}
