//! Mouse and keyboard input through `SendInput`.

use crate::error::{CResult, ComputerError};
use crate::init;
use std::mem::size_of;
use std::thread::sleep;
use std::time::Duration;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSEINPUT, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSE_EVENT_FLAGS,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDirection {
    Up,
    Down,
}

const VK_CONTROL: u16 = 0x11;
const VK_SHIFT: u16 = 0x10;
const VK_MENU: u16 = 0x12;

fn send_input(input: INPUT) -> bool {
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) == 1 }
}

fn send_vk(vk: u16, up: bool) {
    let mut input = INPUT::default();
    input.r#type = INPUT_KEYBOARD;
    let flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    input.Anonymous.ki = KEYBDINPUT {
        wVk: VIRTUAL_KEY(vk),
        wScan: 0,
        dwFlags: flags,
        time: 0,
        dwExtraInfo: 0,
    };
    send_input(input);
}

/// Tap a single virtual key down and up (used to unlock the foreground window).
pub(crate) fn tap_key(vk: u16) {
    send_vk(vk, false);
    sleep(Duration::from_millis(20));
    send_vk(vk, true);
}

fn mouse_event(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) {
    let mut input = INPUT::default();
    input.r#type = INPUT_MOUSE;
    input.Anonymous.mi = MOUSEINPUT {
        dx,
        dy,
        mouseData: data as u32,
        dwFlags: flags,
        time: 0,
        dwExtraInfo: 0,
    };
    send_input(input);
}

fn screen_bounds() -> CResult<(i32, i32, i32, i32)> {
    crate::screen::virtual_screen_rect()
}

fn check_point(x: i32, y: i32) -> CResult<()> {
    let (vx, vy, w, h) = screen_bounds()?;
    if x < vx || y < vy || x >= vx + w || y >= vy + h {
        return Err(ComputerError::Failed(format!(
            "The point ({x}, {y}) is outside the screen (screen area: {vx},{vy} {w}x{h})."
        )));
    }
    Ok(())
}

/// Move the mouse pointer to an absolute screen position.
pub fn move_mouse(x: i32, y: i32) -> CResult<()> {
    init();
    check_point(x, y)?;
    unsafe { SetCursorPos(x, y) }.map_err(|e| ComputerError::Failed(format!("Could not move the mouse: {e}")))
}

/// Move the pointer to `(x, y)`, then click. A double click sends two clicks.
pub fn click(x: i32, y: i32, button: MouseButton, double: bool) -> CResult<()> {
    move_mouse(x, y)?;
    sleep(Duration::from_millis(45));
    let (down, up) = match button {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    };
    let clicks = if double { 2 } else { 1 };
    for _ in 0..clicks {
        mouse_event(down, 0, 0, 0);
        sleep(Duration::from_millis(25));
        mouse_event(up, 0, 0, 0);
        sleep(Duration::from_millis(60));
    }
    Ok(())
}

/// Scroll the mouse wheel. Moves the pointer first when a position is given.
pub fn scroll(x: Option<i32>, y: Option<i32>, direction: ScrollDirection, amount: u32) -> CResult<()> {
    init();
    if let (Some(x), Some(y)) = (x, y) {
        move_mouse(x, y)?;
        sleep(Duration::from_millis(45));
    }
    let notches = amount.clamp(1, 50) as i32;
    let delta = match direction {
        ScrollDirection::Up => notches * 120,
        ScrollDirection::Down => -notches * 120,
    };
    mouse_event(MOUSEEVENTF_WHEEL, 0, 0, delta);
    Ok(())
}

/// Type text as Unicode key events. Works with any keyboard layout and with
/// characters that are not on the keyboard.
pub fn type_text(text: &str) -> CResult<()> {
    init();
    if text.is_empty() {
        return Ok(());
    }
    for unit in text.encode_utf16() {
        for up in [false, true] {
            let mut input = INPUT::default();
            input.r#type = INPUT_KEYBOARD;
            let mut flags = KEYEVENTF_UNICODE;
            if up {
                flags |= KEYEVENTF_KEYUP;
            }
            input.Anonymous.ki = KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            };
            if !send_input(input) {
                return Err(ComputerError::Failed(
                    "Windows refused a keyboard input event. The target window may be running as administrator."
                        .to_string(),
                ));
            }
        }
        // Pace the key events. Without a short pause, modern edit controls
        // (for example Windows 11 Notepad) coalesce queued Unicode events and
        // keep only the last character of a fast burst.
        sleep(Duration::from_millis(9));
    }
    Ok(())
}

fn modifier_vk(name: &str) -> Option<u16> {
    match name {
        "ctrl" | "control" => Some(VK_CONTROL),
        "shift" => Some(VK_SHIFT),
        "alt" => Some(VK_MENU),
        _ => None,
    }
}

fn key_vk(name: &str) -> Option<u16> {
    let lower = name.to_lowercase();
    let named = match lower.as_str() {
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "space" | "spacebar" => 0x20,
        "backspace" | "back" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "printscreen" | "prtsc" => 0x2C,
        "capslock" => 0x14,
        "pause" => 0x13,
        "minus" | "-" => 0xBD,
        "plus" | "+" => 0xBB,
        "comma" | "," => 0xBC,
        "period" | "." => 0xBE,
        _ => {
            let chars: Vec<char> = lower.chars().collect();
            if chars.len() == 1 && chars[0].is_ascii_lowercase() {
                return Some(chars[0] as u16 - b'a' as u16 + 0x41);
            }
            if chars.len() == 1 && chars[0].is_ascii_digit() {
                return Some(chars[0] as u16 - b'0' as u16 + 0x30);
            }
            if let Some(rest) = lower.strip_prefix('f') {
                if let Ok(n) = rest.parse::<u16>() {
                    if (1..=24).contains(&n) && rest.len() <= 2 {
                        return Some(0x70 + n - 1);
                    }
                }
            }
            return None;
        }
    };
    Some(named)
}

/// Parse "ctrl+shift+s" or "enter" into virtual-key codes to press in order.
fn parse_combo(combo: &str) -> CResult<Vec<u16>> {
    let lower = combo.trim().to_lowercase();
    if lower.is_empty() {
        return Err(ComputerError::Failed("The key combination is empty.".to_string()));
    }
    let parts: Vec<&str> = lower.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err(ComputerError::Failed("The key combination is empty.".to_string()));
    }
    if parts.iter().any(|p| *p == "win" || *p == "windows" || *p == "meta") {
        return Err(ComputerError::NotAllowed(
            "The Windows key is not allowed in key combinations.".to_string(),
        ));
    }
    if parts.len() > 4 {
        return Err(ComputerError::Failed("Use at most three modifier keys plus one key.".to_string()));
    }
    let mut vks = Vec::with_capacity(parts.len());
    let last = parts.len() - 1;
    for (i, part) in parts.iter().enumerate() {
        if i < last {
            match modifier_vk(part) {
                Some(vk) => vks.push(vk),
                None => {
                    return Err(ComputerError::Failed(format!(
                        "\"{part}\" is not a modifier. Use ctrl, alt or shift before the key."
                    )))
                }
            }
        } else {
            match key_vk(part) {
                Some(vk) => vks.push(vk),
                None if modifier_vk(part).is_some() => {
                    return Err(ComputerError::Failed(
                        "The shortcut must end with a normal key, for example ctrl+s.".to_string(),
                    ))
                }
                None => return Err(ComputerError::Failed(format!("Unknown key \"{part}\"."))),
            }
        }
    }
    Ok(vks)
}

/// Press a key combination such as "ctrl+s", "ctrl+shift+t" or "enter".
/// The Windows key is rejected on purpose.
pub fn press_keys(combo: &str) -> CResult<()> {
    init();
    let vks = parse_combo(combo)?;
    for vk in &vks {
        send_vk(*vk, false);
        sleep(Duration::from_millis(18));
    }
    sleep(Duration::from_millis(30));
    for vk in vks.iter().rev() {
        send_vk(*vk, true);
        sleep(Duration::from_millis(18));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_combinations() {
        assert_eq!(parse_combo("ctrl+s").unwrap(), vec![VK_CONTROL, 0x53]);
        assert_eq!(parse_combo("Ctrl + Shift + T").unwrap(), vec![VK_CONTROL, VK_SHIFT, 0x54]);
        assert_eq!(parse_combo("enter").unwrap(), vec![0x0D]);
        assert_eq!(parse_combo("f5").unwrap(), vec![0x74]);
        assert_eq!(parse_combo("alt+tab").unwrap(), vec![VK_MENU, 0x09]);
        assert_eq!(parse_combo("a").unwrap(), vec![0x41]);
    }

    #[test]
    fn rejects_bad_key_combinations() {
        assert!(parse_combo("").is_err());
        assert!(parse_combo("win+r").is_err());
        assert!(parse_combo("windows+e").is_err());
        assert!(parse_combo("ctrl").is_err());
        assert!(parse_combo("ctrl+shift").is_err());
        assert!(parse_combo("s+ctrl").is_err());
        assert!(parse_combo("ctrl+nope").is_err());
        assert!(parse_combo("banana").is_err());
        let err = parse_combo("win+r").err().unwrap();
        assert!(err.to_string().contains("Windows key"), "{err}");
    }
}
