//! What can go wrong with media servers and plex.tv, said so that a person can act on it.

use mediarr_db::sea_orm::DbErr;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} was not found")]
    NotFound(String),
    /// The request itself is wrong; the message says what to change.
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    /// Safe mode is on, and this would have changed something on a media server.
    #[error("safe mode is on, so {0} was not done")]
    SafeMode(String),
    #[error("{server} could not be reached: {message}")]
    Unreachable { server: String, message: String },
    /// The server refused the token, user name or password.
    #[error("{server} refused the credentials: {message}")]
    Authentication { server: String, message: String },
    #[error("{server}: {message}")]
    Server { server: String, message: String },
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

    pub fn server(server: &str, message: impl std::fmt::Display) -> Self {
        Error::Server { server: server.to_string(), message: message.to_string() }
    }

    /// Whether the server refused who was signing in, as opposed to not being reachable.
    pub fn is_refusal(&self) -> bool {
        matches!(self, Error::Authentication { .. })
    }
}
