//! What can go wrong with subtitles, said so that a person can act on it.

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
    /// Something the subtitles need is not there: the media files, a program, a provider.
    #[error("{0}")]
    Unavailable(String),
    /// A subtitle provider failed; the pool decides whether to throttle it.
    #[error("{0}")]
    Provider(#[from] ProviderError),
    #[error(transparent)]
    Core(#[from] mediarr_core::Error),
    #[error(transparent)]
    Fs(#[from] mediarr_fs::FsError),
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

    pub fn internal(message: impl std::fmt::Display) -> Self {
        Error::Internal(message.to_string())
    }

    /// Whether the filesystem gate refused this because safe mode is on.
    pub fn is_safe_mode(&self) -> bool {
        matches!(self, Error::Fs(e) if e.is_safe_mode())
            || matches!(self, Error::Core(mediarr_core::Error::Fs(e)) if e.is_safe_mode())
    }
}

/// The kinds of failure a provider reports, as Bazarr's providers raise them. The kind decides
/// how long the provider is left alone afterwards (see [`crate::pool::throttle_for`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleProviderErrorKind)]
pub enum ProviderErrorKind {
    /// The provider asked to be called less often.
    TooManyRequests,
    /// The account's daily downloads are used up.
    DownloadLimitExceeded,
    /// The account's searches are used up.
    SearchLimitReached,
    /// The provider is down or answered with a server error.
    ServiceUnavailable,
    /// The provider's interface throttled the request.
    ApiThrottled,
    /// The answer could not be read: the site changed.
    ParseResponseError,
    /// The provider blocks this address.
    IpAddressBlocked,
    /// The provider refused the credentials.
    Authentication,
    /// The provider refused the request although signed in.
    Forbidden,
    /// The provider is not set up correctly: a key or a setting is missing.
    Configuration,
    /// The request timed out.
    Timeout,
    /// The provider could not be reached.
    Connection,
    /// This one subtitle could not be had; the provider itself is fine and is not left alone.
    SubtitleUnavailable,
    /// The provider said something else went wrong.
    Other,
}

impl ProviderErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TooManyRequests => "TooManyRequests",
            Self::DownloadLimitExceeded => "DownloadLimitExceeded",
            Self::SearchLimitReached => "SearchLimitReached",
            Self::ServiceUnavailable => "ServiceUnavailable",
            Self::ApiThrottled => "APIThrottled",
            Self::ParseResponseError => "ParseResponseError",
            Self::IpAddressBlocked => "IPAddressBlocked",
            Self::Authentication => "AuthenticationError",
            Self::Forbidden => "ForbiddenError",
            Self::Configuration => "ConfigurationError",
            Self::Timeout => "Timeout",
            Self::Connection => "ConnectionError",
            Self::SubtitleUnavailable => "SubtitleUnavailable",
            Self::Other => "ProviderError",
        }
    }
}

/// A failure of one provider, with its kind.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{provider}: {message}")]
pub struct ProviderError {
    pub provider: String,
    pub kind: ProviderErrorKind,
    pub message: String,
}

impl ProviderError {
    pub fn new(provider: &str, kind: ProviderErrorKind, message: impl std::fmt::Display) -> Self {
        Self { provider: provider.to_string(), kind, message: message.to_string() }
    }
}
