use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Ai,
    Tool,
    InvalidInput,
    Permission,
    Cancelled,
    Timeout,
    Unsupported,
    Internal,
}

/// Error type shared by the NEXUS core, the AI layer and the tools.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusError {
    pub kind: ErrorKind,
    pub message: String,
}

impl NexusError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
    pub fn ai(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Ai, message)
    }
    pub fn tool(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Tool, message)
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidInput, message)
    }
    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "The task was cancelled.")
    }
    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Timeout, message)
    }
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unsupported, message)
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }
}

impl std::fmt::Display for NexusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NexusError {}

impl From<nexus_database::DbError> for NexusError {
    fn from(value: nexus_database::DbError) -> Self {
        NexusError::internal(value.to_string())
    }
}

pub type Result<T> = std::result::Result<T, NexusError>;
