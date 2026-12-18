//! Linux stand-in for Windows OCR.
//! shortcut: no OCR on Linux, add Tesseract when needed.

use crate::error::{VResult, VisionError};
use crate::OcrResult;
use nexus_core::ScreenImage;

pub fn available() -> bool {
    false
}

pub async fn recognize(_image: &ScreenImage) -> VResult<OcrResult> {
    Err(VisionError::OcrUnavailable("text recognition is not available on Linux yet.".to_string()))
}
