use thiserror::Error;

/// Errors returned by SQLite persistence and cache operations.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("blocking storage task failed: {0}")]
    Join(#[from] tokio::task::JoinError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid storage input: {0}")]
    InvalidInput(String),

    #[error("storage record not found: {0}")]
    NotFound(String),
}

pub type StorageResult<T> = Result<T, StorageError>;
