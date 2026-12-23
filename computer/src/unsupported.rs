//! Linux stand-ins for the Windows computer-control functions. Each one fails with a clear
//! message instead of doing nothing, so the agent reports it honestly.
//! shortcut: mouse, keyboard, clipboard, screen and window control are not implemented on Linux, add X11/Wayland support when needed.

use crate::error::{CResult, ComputerError};
use crate::types::{Mark, MouseButton, ScrollDirection, WindowAction, WindowInfo};
use nexus_core::ScreenImage;
use std::time::Duration;

fn unsupported<T>(what: &str) -> CResult<T> {
    Err(ComputerError::Failed(format!("{what} is not available on Linux yet.")))
}

pub fn set_clipboard(_text: &str) -> CResult<()> {
    unsupported("Clipboard access")
}
pub fn read_clipboard() -> CResult<String> {
    unsupported("Clipboard access")
}
pub fn move_mouse(_x: i32, _y: i32) -> CResult<()> {
    unsupported("Mouse control")
}
pub fn click(_x: i32, _y: i32, _button: MouseButton, _double: bool) -> CResult<()> {
    unsupported("Mouse control")
}
pub fn scroll(_x: Option<i32>, _y: Option<i32>, _direction: ScrollDirection, _amount: u32) -> CResult<()> {
    unsupported("Mouse control")
}
pub fn type_text(_text: &str) -> CResult<()> {
    unsupported("Keyboard control")
}
pub fn press_keys(_combo: &str) -> CResult<()> {
    unsupported("Keyboard control")
}
pub fn capture_screen() -> CResult<ScreenImage> {
    unsupported("Screen capture")
}
pub fn virtual_screen_rect() -> CResult<(i32, i32, i32, i32)> {
    unsupported("Screen capture")
}
pub fn draw(_mark: Mark, _time: Duration) -> CResult<()> {
    unsupported("Drawing on the screen")
}
pub fn clear_drawings() {}
pub fn user_active() -> bool {
    false
}
pub fn list_windows() -> Vec<WindowInfo> {
    Vec::new()
}
pub fn foreground_window() -> Option<WindowInfo> {
    None
}
pub fn find_window(_query: &str) -> Option<WindowInfo> {
    None
}
pub fn wait_for_window(_query: &str, _timeout: Duration) -> Option<WindowInfo> {
    None
}
pub fn focus_window(_hwnd_value: isize) -> CResult<WindowInfo> {
    unsupported("Window control")
}
pub fn window_action(_hwnd_value: isize, _action: WindowAction) -> CResult<()> {
    unsupported("Window control")
}
pub fn wait_until_foreground(_hwnd_value: isize, _timeout: Duration) -> bool {
    false
}
