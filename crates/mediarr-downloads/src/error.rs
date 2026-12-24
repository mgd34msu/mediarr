//! What can go wrong with download clients, said so that a person can act on it.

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
    /// Safe mode is on, and this would have changed something in a download client or on disk.
    #[error("safe mode is on, so {0} was not done")]
    SafeMode(String),
    /// The client could not be reached at all.
    #[error("{client} could not be reached: {message}")]
    Unreachable { client: String, message: String },
    /// The client refused the credentials it was given.
    #[error("{client} refused the user name, password or key: {message}")]
    Authentication { client: String, message: String },
    /// The client answered, but with an error of its own.
    #[error("{client}: {message}")]
    Client { client: String, message: String },
    /// The client cannot do what was asked, for example add a magnet link.
    #[error("{0}")]
    Unsupported(String),
    /// The release could not be fetched from where the indexer said it is; it may be later.
    #[error("the release could not be fetched: {0}")]
    ReleaseUnavailable(String),
    /// The indexer has the release no more: asking again does not help.
    #[error("the release could not be fetched: {0}")]
    ReleaseGone(String),
    /// The release was refused before it reached a client, for example because it is blocklisted.
    #[error("{0}")]
    ReleaseRejected(String),
    /// No enabled download client can take the release.
    #[error("{0}")]
    NoClient(String),
    #[error(transparent)]
    Core(#[from] mediarr_core::Error),
    #[error("database error: {0}")]
    Db(#[from] DbErr),
    #[error(transparent)]
    Fs(#[from] mediarr_fs::FsError),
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

    pub fn client(client: &str, message: impl std::fmt::Display) -> Self {
        Error::Client { client: client.to_string(), message: message.to_string() }
    }

    /// Whether the client itself is the trouble: it could not be reached, refused the
    /// credentials, or answered with an error. Such failures count against the client.
    pub fn is_client_failure(&self) -> bool {
        matches!(self, Error::Unreachable { .. } | Error::Authentication { .. } | Error::Client { .. })
    }

    /// Whether safe mode stopped it, here or in the filesystem gate.
    pub fn is_safe_mode(&self) -> bool {
        match self {
            Error::SafeMode(_) => true,
            Error::Fs(error) => error.is_safe_mode(),
            Error::Core(mediarr_core::Error::Fs(error)) => error.is_safe_mode(),
            _ => false,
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
            Error::Fs(error) => mediarr_core::Error::Fs(error),
            other => mediarr_core::Error::Internal(other.to_string()),
        }
    }
}
