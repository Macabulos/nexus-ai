//! Computer vision for NEXUS: UI Automation (accessibility tree), Windows
//! OCR, screenshot coordinate mapping and screen change detection.

pub mod coords;
pub mod diff;
pub mod error;
#[cfg(windows)]
pub mod ocr;
#[cfg(windows)]
pub mod uia;
// Linux: same functions, but they report that OCR and UI Automation are not available yet.
#[cfg(not(windows))]
#[path = "stub_ocr.rs"]
pub mod ocr;
#[cfg(not(windows))]
#[path = "stub_uia.rs"]
pub mod uia;

pub use diff::{compare, DiffRect, FrameDiff};
pub use error::{VResult, VisionError};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OcrLine {
    pub text: String,
    /// Bounding box in virtual-screen coordinates.
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct OcrResult {
    pub text: String,
    pub lines: Vec<OcrLine>,
}

pub use uia::{find_elements, focused_element, focused_value, set_element_value};

use nexus_core::ScreenImage;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// A control in an app window, located through UI Automation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiElement {
    /// button, edit, hyperlink, menuitem, tabitem, text, ...
    pub role: String,
    pub name: String,
    pub automation_id: String,
    pub class_name: String,
    /// Bounding box in virtual-screen coordinates.
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub center_x: i32,
    pub center_y: i32,
    pub enabled: bool,
    pub process_id: u32,
}

/// Search filter for [`VisionService::find_elements`].
#[derive(Debug, Clone, Default)]
pub struct ElementQuery {
    /// Part of the element name or automation id.
    pub name: Option<String>,
    /// Role such as "button" or "edit".
    pub role: Option<String>,
    /// Limit the search to one window (title or process name part).
    pub window_title: Option<String>,
    /// Also return static text elements.
    pub include_text: bool,
    /// Return every named element, not only interactive controls.
    pub all: bool,
    /// Maximum number of results (0 = default 30).
    pub limit: usize,
}

impl ElementQuery {
    pub fn by_name(name: &str) -> Self {
        Self {
            name: Some(name.to_string()),
            ..Default::default()
        }
    }
}

/// High-level vision service used by the tools.
#[derive(Debug, Clone, Default)]
pub struct VisionService;

fn capture() -> VResult<ScreenImage> {
    nexus_computer::capture_screen().map_err(|e| VisionError::Failed(e.to_string()))
}

impl VisionService {
    pub fn new() -> Self {
        Self
    }

    /// Find matching UI elements. With no name, returns interactive controls.
    pub async fn find(&self, query: ElementQuery) -> VResult<Vec<UiElement>> {
        uia::find_elements(query).await
    }

    /// Set the text of an edit field and verify it.
    pub async fn set_element_text(&self, query: ElementQuery, text: String) -> VResult<UiElement> {
        uia::set_element_value(query, text).await
    }

    /// Value of the focused edit field, if any.
    pub async fn focused_value(&self) -> Option<String> {
        uia::focused_value().await
    }

    pub fn ocr_available(&self) -> bool {
        ocr::available()
    }

    /// Take a screenshot and run Windows OCR on it.
    pub async fn screenshot_with_ocr(&self) -> VResult<(ScreenImage, OcrResult)> {
        let image = tokio::task::spawn_blocking(capture)
            .await
            .map_err(|e| VisionError::Failed(format!("Capture task failed: {e}")))??;
        let text = ocr::recognize(&image).await?;
        Ok((image, text))
    }

    /// Run OCR on an existing screenshot.
    pub async fn ocr(&self, image: ScreenImage) -> VResult<OcrResult> {
        ocr::recognize(&image).await
    }

    /// Watch the screen until at least `threshold` of its pixels change, or
    /// until `timeout` passes. Returns the comparison and the last screenshot.
    pub async fn wait_for_change(
        &self,
        timeout: Duration,
        threshold: f32,
        interval: Duration,
    ) -> VResult<(FrameDiff, ScreenImage)> {
        let before = tokio::task::spawn_blocking(capture)
            .await
            .map_err(|e| VisionError::Failed(format!("Capture task failed: {e}")))??;
        let started = Instant::now();
        loop {
            tokio::time::sleep(interval).await;
            let after = tokio::task::spawn_blocking(capture)
                .await
                .map_err(|e| VisionError::Failed(format!("Capture task failed: {e}")))??;
            let diff = compare(&before, &after, 24);
            if diff.changed(threshold) || started.elapsed() >= timeout {
                return Ok((diff, after));
            }
        }
    }
}
