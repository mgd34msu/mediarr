//! The error type shared by the core services.

use mediarr_db::sea_orm::{DbErr, SqlErr};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The named thing does not exist.
    #[error("{0} was not found")]
    NotFound(String),
    /// The request is well formed but cannot be carried out in the current state.
    #[error("{0}")]
    Conflict(String),
    /// The request itself is wrong; the message says what to change.
    #[error("{0}")]
    Invalid(String),
    /// A service outside the application cannot be asked right now: it is unreachable, limits
    /// requests or refuses the key.
    #[error("{0}")]
    Unavailable(String),
    #[error(transparent)]
    Database(#[from] mediarr_db::Error),
    #[error("database error: {0}")]
    Query(DbErr),
    #[error(transparent)]
    Fs(#[from] mediarr_fs::FsError),
    #[error(transparent)]
    Http(#[from] mediarr_http::Error),
    #[error("{0}")]
    Internal(String),
    /// The data was imported from real installs and is marked so: it is opened in safe mode
    /// or not at all.
    #[error("{0}")]
    SafeModeRequired(String),
    /// Another process is already working on this data directory or this database.
    #[error("{0}")]
    AlreadyRunning(String),
}

impl From<DbErr> for Error {
    fn from(e: DbErr) -> Self {
        Error::Query(e)
    }
}

impl mediarr_db::WriteError for Error {
    fn database_error(&self) -> Option<&DbErr> {
        match self {
            Error::Query(error) | Error::Database(mediarr_db::Error::Db(error)) => Some(error),
            _ => None,
        }
    }
}

impl Error {
    pub fn not_found(what: impl std::fmt::Display) -> Self {
        Error::NotFound(what.to_string())
    }

    pub fn invalid(message: impl std::fmt::Display) -> Self {
        Error::Invalid(message.to_string())
    }

    pub fn conflict(message: impl std::fmt::Display) -> Self {
        Error::Conflict(message.to_string())
    }

    pub fn unavailable(message: impl std::fmt::Display) -> Self {
        Error::Unavailable(message.to_string())
    }

    /// True when the error is a filesystem or outbound request refused by safe mode or a guard.
    pub fn is_refused(&self) -> bool {
        match self {
            Error::Fs(e) => e.is_safe_mode(),
            Error::Http(e) => e.is_refused(),
            _ => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Turns a unique-constraint violation into a conflict with the given message and leaves
/// every other database error as it is.
pub(crate) fn unique_as_conflict(message: impl FnOnce() -> String) -> impl FnOnce(DbErr) -> Error {
    move |e| match e.sql_err() {
        Some(SqlErr::UniqueConstraintViolation(_)) => Error::Conflict(message()),
        _ => Error::Query(e),
    }
}
