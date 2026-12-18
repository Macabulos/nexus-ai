#[derive(Debug, thiserror::Error)]
pub enum VisionError {
    #[error("UI Automation error: {0}")]
    UiAutomation(String),
    #[error("OCR is not available: {0}")]
    OcrUnavailable(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Failed(String),
}

pub type VResult<T> = Result<T, VisionError>;
