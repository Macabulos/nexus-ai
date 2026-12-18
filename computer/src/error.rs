#[derive(Debug, thiserror::Error)]
pub enum ComputerError {
    #[error("{0}")]
    Failed(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    NotAllowed(String),
    #[cfg(windows)]
    #[error("Windows error: {0}")]
    Windows(#[from] windows::core::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type CResult<T> = Result<T, ComputerError>;
