//! Global emergency-stop hotkey: Ctrl + Alt + Shift + X.
//!
//! A raw Win32 `RegisterHotKey` message loop on its own thread. Pressing the
//! combo works even when the NEXUS window is in the background.

use crate::state::AppState;
use std::sync::Arc;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

const HOTKEY_ID: i32 = 0x4E58; // "NX"
const VK_X: u32 = 0x58;

/// Start the hotkey thread. Failure (for example when another app owns the
/// combo) is reported as an event; the in-app STOP button still works.
pub fn spawn_emergency_hotkey(state: Arc<AppState>) {
    std::thread::Builder::new()
        .name("nexus-hotkey".to_string())
        .spawn(move || unsafe {
            let registered = RegisterHotKey(
                None,
                HOTKEY_ID,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                VK_X,
            );
            if registered.is_err() {
                state.events.emit(nexus_core::AgentEvent::Info {
                    message: "The global hotkey Ctrl+Alt+Shift+X is in use by another app. Use the STOP button in NEXUS instead.".to_string(),
                });
                return;
            }
            let mut msg = MSG::default();
            loop {
                let result = GetMessageW(&mut msg, None, 0, 0);
                if result.0 <= 0 {
                    break;
                }
                if msg.message == WM_HOTKEY && msg.wParam.0 == HOTKEY_ID as usize {
                    state.trigger_emergency_stop("Emergency hotkey Ctrl+Alt+Shift+X was pressed.");
                }
            }
            let _ = UnregisterHotKey(None, HOTKEY_ID);
        })
        .ok();
}
