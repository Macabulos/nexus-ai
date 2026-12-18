//! Window listing, search, focus and control.

use crate::error::{CResult, ComputerError};
use crate::init;
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::mem::size_of;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowPlacement, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW,
    SetForegroundWindow, ShowWindow, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWMINIMIZED, WM_CLOSE,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub class_name: String,
    pub process_id: u32,
    pub process_name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub minimized: bool,
    pub is_foreground: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn process_name_for_pid(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let name = if QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size)
            .is_ok()
        {
            let path = String::from_utf16_lossy(&buf[..size as usize]);
            path.rsplit(['\\', '/']).next().unwrap_or("").to_string()
        } else {
            String::new()
        };
        let _ = CloseHandle(handle);
        name
    }
}

fn window_info(hwnd: HWND, foreground: HWND) -> Option<WindowInfo> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        // Skip cloaked UWP background windows.
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return None;
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, &mut buf);
        if n <= 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]).trim().to_string();
        if title.is_empty() {
            return None;
        }
        let mut class_buf = [0u16; 256];
        let cn = GetClassNameW(hwnd, &mut class_buf).max(0) as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..cn]);
        if matches!(class_name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut rect = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rect);
        let mut placement = windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT {
            length: size_of::<windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let _ = GetWindowPlacement(hwnd, &mut placement);
        let minimized = placement.showCmd == SW_SHOWMINIMIZED.0 as u32;
        Some(WindowInfo {
            hwnd: hwnd.0 as isize,
            title,
            class_name,
            process_id: pid,
            process_name: process_name_for_pid(pid),
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
            minimized,
            is_foreground: hwnd == foreground,
        })
    }
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<WindowInfo>);
    if let Some(info) = window_info(hwnd, GetForegroundWindow()) {
        out.push(info);
    }
    BOOL(1)
}

/// List visible top-level windows that have a title. The foreground window comes first.
pub fn list_windows() -> Vec<WindowInfo> {
    init();
    let mut out: Vec<WindowInfo> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut out as *mut Vec<WindowInfo> as isize));
    }
    out.sort_by(|a, b| {
        b.is_foreground
            .cmp(&a.is_foreground)
            .then_with(|| a.minimized.cmp(&b.minimized))
            .then_with(|| a.process_name.to_lowercase().cmp(&b.process_name.to_lowercase()))
    });
    out
}

/// Information about the foreground window, if it has a title.
pub fn foreground_window() -> Option<WindowInfo> {
    init();
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        window_info(hwnd, hwnd).or_else(|| {
            // The foreground window may hide its title (rare). Report it anyway.
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            Some(WindowInfo {
                hwnd: hwnd.0 as isize,
                title: String::new(),
                class_name: String::new(),
                process_id: pid,
                process_name: process_name_for_pid(pid),
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                minimized: false,
                is_foreground: true,
            })
        })
    }
}

fn score_window(win: &WindowInfo, query: &str) -> i32 {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return 0;
    }
    let title = win.title.to_lowercase();
    let stem = win
        .process_name
        .to_lowercase()
        .trim_end_matches(".exe")
        .to_string();
    let mut score = 0;
    if title == q {
        score += 100;
    } else if title.starts_with(&q) {
        score += 80;
    } else if title.contains(&q) {
        score += 60;
    }
    if !stem.is_empty() {
        if stem == q {
            score += 85;
        } else if stem.starts_with(&q) {
            score += 55;
        } else if stem.contains(&q) {
            score += 40;
        }
    }
    if score > 0 {
        if win.is_foreground {
            score += 10;
        }
        if win.minimized {
            score -= 5;
        }
        if win.width <= 0 || win.height <= 0 {
            score -= 20;
        }
    }
    score
}

/// Find the best window whose title or process name matches `query`.
pub fn find_window(query: &str) -> Option<WindowInfo> {
    let wins = list_windows();
    best_match(&wins, query)
}

fn best_match(wins: &[WindowInfo], query: &str) -> Option<WindowInfo> {
    let mut best: Option<(i32, &WindowInfo)> = None;
    for win in wins {
        let score = score_window(win, query);
        if score > 0 && best.map(|(s, _)| score > s).unwrap_or(true) {
            best = Some((score, win));
        }
    }
    best.map(|(_, w)| w.clone())
}

/// Wait until a window that matches `query` appears.
pub fn wait_for_window(query: &str, timeout: Duration) -> Option<WindowInfo> {
    let started = Instant::now();
    loop {
        if let Some(win) = find_window(query) {
            return Some(win);
        }
        if started.elapsed() >= timeout {
            return None;
        }
        sleep(Duration::from_millis(200));
    }
}

fn restore_if_minimized(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            sleep(Duration::from_millis(150));
        }
    }
}

/// Bring a window to the foreground and verify it really is in front.
pub fn focus_window(hwnd_value: isize) -> CResult<WindowInfo> {
    init();
    let hwnd = HWND(hwnd_value as *mut c_void);
    unsafe {
        if !windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)).as_bool() {
            return Err(ComputerError::NotFound("That window no longer exists.".to_string()));
        }
        restore_if_minimized(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let fg = GetForegroundWindow();
        let target_tid = GetWindowThreadProcessId(hwnd, None);
        let fg_tid = GetWindowThreadProcessId(fg, None);
        let cur_tid = GetCurrentThreadId();
        let _ = AttachThreadInput(cur_tid, fg_tid, true);
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = AttachThreadInput(cur_tid, fg_tid, false);
        sleep(Duration::from_millis(120));

        if GetForegroundWindow() != hwnd {
            // Windows blocks SetForegroundWindow from background apps. A
            // synthetic Alt tap lifts the lock for this attempt.
            let _ = target_tid;
            crate::input::tap_key(VK_MENU.0);
            sleep(Duration::from_millis(60));
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            sleep(Duration::from_millis(150));
        }

        let current = GetForegroundWindow();
        let info = window_info(hwnd, current).ok_or_else(|| {
            ComputerError::Failed("The window has no title or is hidden, so NEXUS cannot confirm focus.".to_string())
        })?;
        if current == hwnd {
            Ok(info)
        } else {
            Err(ComputerError::Failed(format!(
                "Windows did not bring \"{}\" to the front. Click it once, then ask NEXUS again.",
                info.title
            )))
        }
    }
}

/// Minimize, maximize, restore or close a window.
pub fn window_action(hwnd_value: isize, action: WindowAction) -> CResult<()> {
    init();
    let hwnd = HWND(hwnd_value as *mut c_void);
    unsafe {
        match action {
            WindowAction::Minimize => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            WindowAction::Maximize => {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
            WindowAction::Restore => {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            WindowAction::Close => {
                PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                    .map_err(|e| ComputerError::Failed(format!("Could not close the window: {e}")))?;
            }
        }
    }
    Ok(())
}

/// A small tolerance: `focus_window` verifies the foreground window, and this
/// helper waits briefly until `hwnd` is really in front (some apps finish
/// activating a moment after SetForegroundWindow).
pub fn wait_until_foreground(hwnd_value: isize, timeout: Duration) -> bool {
    let target = HWND(hwnd_value as *mut c_void);
    let started = Instant::now();
    loop {
        unsafe {
            if GetForegroundWindow() == target {
                return true;
            }
        }
        if started.elapsed() >= timeout {
            return false;
        }
        sleep(Duration::from_millis(80));
    }
}
