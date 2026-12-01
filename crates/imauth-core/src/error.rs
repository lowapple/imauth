use thiserror::Error;

#[derive(Error, Debug)]
pub enum ImauthError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Config error: {0}")]
    Config(String),

    #[error("Database error: {0}")]
    Database(String),

    #[error("Encryption error: {0}")]
    Encryption(String),

    #[error("Browser error: {0}")]
    Browser(String),

    #[error("Platform error: {0}")]
    Platform(String),

    #[error("Provider request error: {0}")]
    Provider(String),

    #[error("Not found: {0}")]
    NotFound(String),

    /// A browser fetch was asked for a URL its platform does not allow.
    #[error("Not allowed: {0}")]
    NotAllowed(String),

    /// A fetched page or file exceeded its size limit.
    #[error("Too large: {0}")]
    TooLarge(String),

    /// A fetch could not finish: a bot check stayed unsolved, or an
    /// attachment link answered with a page instead of a file.
    #[error("Fetch failed: {0}")]
    FetchFailed(String),

    #[error("Timed out: {0}")]
    Timeout(String),

    /// Too many requests are already waiting.
    #[error("Busy: {0}")]
    Busy(String),
}

impl From<sqlx::Error> for ImauthError {
    fn from(e: sqlx::Error) -> Self {
        ImauthError::Database(e.to_string())
    }
}

impl From<aes_gcm::Error> for ImauthError {
    fn from(e: aes_gcm::Error) -> Self {
        ImauthError::Encryption(e.to_string())
    }
}

impl From<base64::DecodeError> for ImauthError {
    fn from(e: base64::DecodeError) -> Self {
        ImauthError::Encryption(format!("Invalid base64: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, ImauthError>;
