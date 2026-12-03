use thiserror::Error;

/// Errors returned by stream resolution, P2P session management, and the local HTTP bridge.
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("stream resolution failed: {0}")]
    Resolution(String),

    #[error("P2P engine error: {0}")]
    P2p(String),

    #[error("stream session not found: {0}")]
    NotFound(String),

    #[error("HTTP bridge error: {0}")]
    Bridge(#[from] std::io::Error),
}

pub type EngineResult<T> = Result<T, EngineError>;
