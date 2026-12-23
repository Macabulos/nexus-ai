//! Global keys: Ctrl + Alt + Shift + X is the emergency stop, Ctrl + Shift + Space opens the
//! NEXUS bar, and Esc twice within a second stops the current task.
//!
//! A raw Win32 message loop on its own thread, so the keys work even when the NEXUS window is in
//! the background.

use crate::state::AppState;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_ESCAPE, VK_SPACE, VK_X,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, IsIconic, IsWindow, SetForegroundWindow, SetTimer, MSG,
    WM_HOTKEY, WM_TIMER,
};

const STOP_ID: i32 = 0x4E58; // "NX"
const BAR_ID: i32 = 0x4E42; // "NB"
const BAR_CHANNEL: &str = "nexus://bar";

/// The last window of another app that had the keyboard.
static OTHER_APP: AtomicIsize = AtomicIsize::new(0);

/// Give the keyboard back to the app the user worked in, so "type hello" does not land in NEXUS.
pub fn focus_other_app() {
    let hwnd = HWND(OTHER_APP.load(Ordering::Relaxed) as *mut _);
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() && !IsIconic(hwnd).as_bool() {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// Start the key thread. A combination that another app owns is reported as an event.
pub fn spawn_hotkeys(state: Arc<AppState>, app: AppHandle) {
    std::thread::Builder::new()
        .name("nexus-hotkey".to_string())
        .spawn(move || unsafe {
            for (id, modifiers, key, text) in [
                (STOP_ID, MOD_CONTROL | MOD_ALT | MOD_SHIFT, VK_X, "Ctrl+Alt+Shift+X is in use by another app. Use the STOP button in NEXUS instead."),
                (BAR_ID, MOD_CONTROL | MOD_SHIFT, VK_SPACE, "Ctrl+Shift+Space is in use by another app. Use the bar button in NEXUS instead."),
            ] {
                if RegisterHotKey(None, id, modifiers | MOD_NOREPEAT, key.0 as u32).is_err() {
                    state.events.emit(nexus_core::AgentEvent::Info { message: format!("The global hotkey {text}") });
                }
            }
            SetTimer(None, 0, 40, None);
            let mut escape = DoublePress::default();
            // The user's input is watched only while a task runs.
            let mut watch: Option<nexus_computer::UserWatch> = None;
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                match (msg.message, msg.wParam.0 as i32) {
                    (WM_HOTKEY, STOP_ID) => state.trigger_emergency_stop("Emergency hotkey Ctrl+Alt+Shift+X was pressed."),
                    (WM_HOTKEY, BAR_ID) => {
                        let _ = app.emit(BAR_CHANNEL, ());
                    }
                    (WM_TIMER, _) => {
                        let busy = state.engine.is_busy();
                        if busy != watch.is_some() {
                            watch = busy.then(nexus_computer::UserWatch::start);
                        }
                        let hwnd = GetForegroundWindow();
                        let mut pid = 0;
                        GetWindowThreadProcessId(hwnd, Some(&mut pid));
                        if pid != 0 && pid != std::process::id() {
                            OTHER_APP.store(hwnd.0 as isize, Ordering::Relaxed);
                        }
                        let down = GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0;
                        if escape.update(down, Instant::now()) && busy {
                            state.cancel_task();
                        }
                    }
                    _ => {}
                }
            }
        })
        .ok();
}

/// Recognizes a key that is pressed twice within a second.
#[derive(Default)]
struct DoublePress {
    down: bool,
    last: Option<Instant>,
}

impl DoublePress {
    fn update(&mut self, down: bool, now: Instant) -> bool {
        let pressed = down && !self.down;
        self.down = down;
        if !pressed {
            return false;
        }
        let double = self.last.is_some_and(|last| now - last <= Duration::from_secs(1));
        self.last = if double { None } else { Some(now) };
        double
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_presses_within_a_second_count() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut key = DoublePress::default();
        assert!(!key.update(true, at(0)));
        assert!(!key.update(true, at(400)), "holding the key is one press");
        assert!(!key.update(false, at(500)));
        assert!(!key.update(true, at(1500)), "too late");
        assert!(!key.update(false, at(1600)));
        assert!(key.update(true, at(1900)));
        assert!(!key.update(false, at(2000)));
        assert!(!key.update(true, at(2100)), "a third press starts again");
    }
}
