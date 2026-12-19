use thiserror::Error;

fn format_http_body_suffix(body: &Option<String>) -> String {
    match body.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(snippet) => format!(": {snippet}"),
        None => String::new(),
    }
}

/// Errors returned by core addon, metadata, and sync operations.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid addon URL: {0}")]
    InvalidUrl(#[from] url::ParseError),

    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("HTTP status error {status} from {url}{}", format_http_body_suffix(body))]
    HttpStatus {
        status: u16,
        url: String,
        body: Option<String>,
    },

    #[error("JSON serialization/deserialization failed: {0}")]
    Json(#[from] serde_json::Error),

    #[error("addon protocol error: {0}")]
    Protocol(String),
}

pub type CoreResult<T> = Result<T, CoreError>;
