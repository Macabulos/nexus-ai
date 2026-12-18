//! Computer control for NEXUS: mouse, keyboard, clipboard, screen capture and
//! window management through Win32 APIs.
//!
//! All coordinates are physical screen pixels in the virtual desktop (this
//! process enables per-monitor DPI awareness on first use). Actions are sent
//! with `SendInput`, the same path a real keyboard and mouse use.

pub mod clipboard;
pub mod error;
pub mod input;
pub mod screen;
pub mod window;

pub use clipboard::{read_clipboard, set_clipboard};
pub use error::{CResult, ComputerError};
pub use input::{click, move_mouse, press_keys, scroll, type_text, MouseButton, ScrollDirection};
pub use screen::capture_screen;
pub use window::{
    find_window, focus_window, foreground_window, list_windows, window_action, WindowAction, WindowInfo,
};

use std::sync::Once;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

static INIT: Once = Once::new();

/// Enable per-monitor DPI awareness once. Without this, coordinates would
/// differ from real screen pixels on scaled displays.
pub fn init() {
    INIT.call_once(|| unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    });
}
