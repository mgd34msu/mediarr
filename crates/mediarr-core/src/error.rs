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
}

impl From<DbErr> for Error {
    fn from(e: DbErr) -> Self {
        Error::Query(e)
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
