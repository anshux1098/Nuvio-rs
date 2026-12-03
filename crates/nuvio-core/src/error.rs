use thiserror::Error;

/// Errors returned by core addon, metadata, and sync operations.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid addon URL: {0}")]
    InvalidUrl(#[from] url::ParseError),

    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("HTTP status error {status} from {url}")]
    HttpStatus { status: u16, url: String },

    #[error("JSON serialization/deserialization failed: {0}")]
    Json(#[from] serde_json::Error),

    #[error("addon protocol error: {0}")]
    Protocol(String),
}

pub type CoreResult<T> = Result<T, CoreError>;
