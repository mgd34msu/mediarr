//! Why a name could not be built.

/// A name could not be built from the formats (upstream's `NamingFormatException`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NamingError {
    /// The format the name needs is not set.
    #[error("the {0} cannot be empty")]
    EmptyFormat(&'static str),
    /// The name needs something the subject does not have.
    #[error("{0}")]
    MissingInput(String),
}
