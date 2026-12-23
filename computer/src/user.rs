//! Notices when the user takes the mouse or keyboard while NEXUS works.
//!
//! Windows marks the input that programs send, so NEXUS never mistakes its own for the user's.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetAncestor, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, SetWindowsHookExW,
    UnhookWindowsHookEx, WindowFromPoint, GA_ROOT, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED,
    MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_MOUSEMOVE,
};

/// NEXUS continues after the user has paused this long.
const PAUSE: Duration = Duration::from_millis(1500);
/// Pixels within a moment that count as taking over; a bumped table moves the mouse less.
const TAKE_OVER_PIXELS: i32 = 25;

static LAST_INPUT: Mutex<Option<Instant>> = Mutex::new(None);
static MOVED: Mutex<(i32, Option<Instant>)> = Mutex::new((0, None));

/// True while the user is using the mouse or keyboard in another app.
pub fn user_active() -> bool {
    LAST_INPUT.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|at| at.elapsed() < PAUSE)
}

/// Watches the user's input until it is dropped. The calling thread needs a message loop.
pub struct UserWatch([Option<HHOOK>; 2]);

impl UserWatch {
    pub fn start() -> Self {
        *LAST_INPUT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        unsafe {
            Self([
                SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0).ok(),
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0).ok(),
            ])
        }
    }
}

impl Drop for UserWatch {
    fn drop(&mut self) {
        for hook in self.0.iter().flatten() {
            let _ = unsafe { UnhookWindowsHookEx(*hook) };
        }
    }
}

/// Clicking in NEXUS itself (an approval, the bar) is not taking over.
unsafe fn is_nexus(window: HWND) -> bool {
    let mut pid = 0;
    GetWindowThreadProcessId(GetAncestor(window, GA_ROOT), Some(&mut pid));
    pid == std::process::id()
}

fn user_did_something() {
    *LAST_INPUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

/// Adds up small movements that follow each other closely.
fn moved_enough(state: &mut (i32, Option<Instant>), pixels: i32, now: Instant) -> bool {
    if state.1.is_none_or(|last| now - last > Duration::from_millis(300)) {
        state.0 = 0;
    }
    *state = (state.0.saturating_add(pixels), Some(now));
    state.0 >= TAKE_OVER_PIXELS
}

unsafe extern "system" fn on_mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 {
        let event = &*(data.0 as *const MSLLHOOKSTRUCT);
        if event.flags & LLMHF_INJECTED == 0 && !is_nexus(WindowFromPoint(event.pt)) {
            let mut before = POINT::default();
            let _ = GetCursorPos(&mut before);
            let pixels = (event.pt.x - before.x).abs() + (event.pt.y - before.y).abs();
            if message.0 as u32 != WM_MOUSEMOVE
                || moved_enough(&mut MOVED.lock().unwrap_or_else(|e| e.into_inner()), pixels, Instant::now())
            {
                user_did_something();
            }
        }
    }
    CallNextHookEx(None, code, message, data)
}

unsafe extern "system" fn on_key(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 {
        let event = &*(data.0 as *const KBDLLHOOKSTRUCT);
        // Only the fact that a key was pressed is kept, never which one. Esc twice is the stop key.
        if !event.flags.contains(LLKHF_INJECTED) && event.vkCode != VK_ESCAPE.0 as u32 && !is_nexus(GetForegroundWindow()) {
            user_did_something();
        }
    }
    CallNextHookEx(None, code, message, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nudge_is_not_a_take_over() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut state = (0, None);
        assert!(!moved_enough(&mut state, 10, at(0)));
        assert!(!moved_enough(&mut state, 10, at(1000)), "separate nudges do not add up");
        assert!(!moved_enough(&mut state, 10, at(1050)));
        assert!(moved_enough(&mut state, 10, at(1100)), "a continued movement does");
    }
}
