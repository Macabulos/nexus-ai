//! Computer control for NEXUS: mouse, keyboard, clipboard, screen capture and
//! window management through Win32 APIs.
//!
//! All coordinates are physical screen pixels in the virtual desktop (this
//! process enables per-monitor DPI awareness on first use). Actions are sent
//! with `SendInput`, the same path a real keyboard and mouse use.

pub mod error;
pub mod types;

#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
pub mod input;
#[cfg(windows)]
pub mod overlay;
#[cfg(windows)]
pub mod screen;
#[cfg(windows)]
pub mod user;
#[cfg(windows)]
pub mod window;

// Linux: the same functions exist, but they report that computer control is not available there yet.
#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::*;

pub use error::{CResult, ComputerError};
pub use types::{Mark, MouseButton, ScrollDirection, Shape, WindowAction, WindowInfo};

#[cfg(windows)]
pub use clipboard::{read_clipboard, set_clipboard};
#[cfg(windows)]
pub use input::{click, move_mouse, press_keys, scroll, type_text};
#[cfg(windows)]
pub use overlay::{clear_drawings, draw};
#[cfg(windows)]
pub use screen::{capture_screen, virtual_screen_rect};
#[cfg(windows)]
pub use user::{user_active, UserWatch};
#[cfg(windows)]
pub use window::{find_window, focus_window, foreground_window, list_windows, window_action};

#[cfg(windows)]
use std::sync::Once;
#[cfg(windows)]
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

#[cfg(windows)]
static INIT: Once = Once::new();

/// Enable per-monitor DPI awareness once. Without this, coordinates would
/// differ from real screen pixels on scaled displays.
#[cfg(windows)]
pub fn init() {
    INIT.call_once(|| unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    });
}

/// No-op on Linux (there is no DPI setup to do).
#[cfg(not(windows))]
pub fn init() {}
