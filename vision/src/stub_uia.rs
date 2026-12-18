//! Linux stand-in for Windows UI Automation.
//! shortcut: no accessibility-tree access on Linux, add AT-SPI when needed.

use crate::error::{VResult, VisionError};
use crate::{ElementQuery, UiElement};

fn unsupported<T>() -> VResult<T> {
    Err(VisionError::UiAutomation("UI Automation is not available on Linux yet.".to_string()))
}

pub async fn find_elements(_query: ElementQuery) -> VResult<Vec<UiElement>> {
    unsupported()
}

pub async fn set_element_value(_query: ElementQuery, _text: String) -> VResult<UiElement> {
    unsupported()
}

pub async fn focused_value() -> Option<String> {
    None
}

pub async fn focused_element() -> Option<UiElement> {
    None
}
