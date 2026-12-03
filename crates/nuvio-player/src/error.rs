use thiserror::Error;

/// Errors returned by the media player controller.
#[derive(Debug, Error)]
pub enum PlayerError {
    #[error("player backend unavailable: {0}")]
    BackendUnavailable(String),

    #[error("invalid playback command: {0}")]
    InvalidCommand(String),
}

pub type PlayerResult<T> = Result<T, PlayerError>;
