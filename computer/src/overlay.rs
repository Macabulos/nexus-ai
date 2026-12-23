//! Draws circles, boxes, arrows and text above all windows. The window is see-through and every click
//! goes to the app below it.

use crate::error::{CResult, ComputerError};
use crate::screen::virtual_screen_rect;
use crate::types::{Mark, Shape};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, Ellipse, EndPaint, GetStockObject,
    InvalidateRect, LineTo, MoveToEx, Rectangle, RoundRect, SelectObject, SetBkMode, SetTextColor, BLACK_BRUSH,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_QUALITY, DT_CALCRECT, DT_CENTER, DT_NOPREFIX, DT_WORDBREAK, HBRUSH, HDC,
    HGDIOBJ, NULL_BRUSH, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW, RegisterClassW,
    SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, HWND_TOPMOST, LWA_COLORKEY, MSG, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SW_HIDE, WM_APP, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

/// Everything in this color is see-through.
const CLEAR: COLORREF = COLORREF(0);
const MINT: COLORREF = COLORREF(0x00D4_EA5E);
const INK: COLORREF = COLORREF(0x001C_120C);
const WHITE: COLORREF = COLORREF(0x00FB_F1E8);

static MARKS: Mutex<Vec<(Mark, Instant)>> = Mutex::new(Vec::new());
static WINDOW: OnceLock<Option<isize>> = OnceLock::new();

/// Show a mark for `time`.
pub fn draw(mark: Mark, time: Duration) -> CResult<()> {
    crate::init();
    let window = WINDOW
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new().name("nexus-overlay".to_string()).spawn(move || run(tx)).ok()?;
            rx.recv().ok()
        })
        .ok_or_else(|| ComputerError::Failed("Could not open the drawing layer.".to_string()))?;
    MARKS.lock().unwrap_or_else(|e| e.into_inner()).push((mark, Instant::now() + time));
    refresh(window)
}

pub fn clear_drawings() {
    MARKS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    if let Some(Some(window)) = WINDOW.get() {
        let _ = refresh(*window);
    }
}

fn refresh(window: isize) -> CResult<()> {
    unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_APP, WPARAM(0), LPARAM(0)) }
        .map_err(|e| ComputerError::Failed(format!("Could not draw on the screen: {e}")))
}

fn run(ready: mpsc::Sender<isize>) {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            lpszClassName: w!("NexusOverlay"),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let Ok(window) =
            CreateWindowExW(style, class.lpszClassName, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, None, None)
        else {
            return;
        };
        if SetLayeredWindowAttributes(window, CLEAR, 0, LWA_COLORKEY).is_err() {
            return;
        }
        let _ = ready.send(window.0 as isize);
        SetTimer(Some(window), 1, 100, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_APP | WM_TIMER => {
            let mut marks = MARKS.lock().unwrap_or_else(|e| e.into_inner());
            let before = marks.len();
            marks.retain(|(_, until)| *until > Instant::now());
            if message == WM_APP || marks.len() != before {
                let empty = marks.is_empty();
                drop(marks);
                if empty {
                    let _ = ShowWindow(window, SW_HIDE);
                } else if let Ok((x, y, width, height)) = virtual_screen_rect() {
                    let _ = SetWindowPos(window, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    let _ = InvalidateRect(Some(window), None, true);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut info = PAINTSTRUCT::default();
            let hdc = BeginPaint(window, &mut info);
            let screen = virtual_screen_rect().unwrap_or_default();
            for (mark, _) in MARKS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                paint(hdc, mark, screen);
            }
            let _ = EndPaint(window, &info);
            LRESULT(0)
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}

/// Paint one mark; `screen` is the area (x, y, width, height) that the drawing covers.
unsafe fn paint(hdc: HDC, mark: &Mark, screen: (i32, i32, i32, i32)) {
    let (width, height) = (screen.2, screen.3);
    let (left, top) = (mark.x - screen.0, mark.y - screen.1);
    let (right, bottom) = (left + mark.width, top + mark.height);
    let pen = CreatePen(PS_SOLID, 5, MINT);
    let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
    let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
    // Where the text goes: its center, and its edge that is next to the mark.
    let above = top > 90;
    let mut label = ((left + right) / 2, if above { top - 18 } else { bottom + 18 });
    match mark.shape {
        // An ellipse needs more room than a box to go around the corners.
        Shape::Circle => {
            let _ = Ellipse(hdc, left - mark.width / 5 - 8, top - mark.height / 4 - 8, right + mark.width / 5 + 8, bottom + mark.height / 4 + 8);
            label.1 += if above { -mark.height / 4 } else { mark.height / 4 };
        }
        Shape::Box => {
            let _ = Rectangle(hdc, left - 6, top - 6, right + 6, bottom + 6);
        }
        Shape::Arrow => {
            let side = if above { -1 } else { 1 };
            let tip = ((left + right) / 2, if above { top - 6 } else { bottom + 6 });
            let tail = (tip.0, tip.1 + side * 64);
            for (from, to) in [(tail, tip), ((tip.0 - 15, tip.1 + side * 18), tip), ((tip.0 + 15, tip.1 + side * 18), tip)] {
                let _ = MoveToEx(hdc, from.0, from.1, None);
                let _ = LineTo(hdc, to.0, to.1);
            }
            label = (tail.0, tail.1 + side * 8);
        }
        Shape::Text => label = (width / 2, height / 3),
    }
    if !mark.text.is_empty() {
        let size = if mark.shape == Shape::Text { 40 } else { 22 };
        let font = CreateFontW(
            -size, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, DEFAULT_QUALITY, 0,
            w!("Segoe UI"),
        );
        let old_font = SelectObject(hdc, HGDIOBJ(font.0));
        let mut text: Vec<u16> = mark.text.encode_utf16().collect();
        let format = DT_CENTER | DT_WORDBREAK | DT_NOPREFIX;
        let mut area = RECT { left: 0, top: 0, right: width * 3 / 5, bottom: 0 };
        DrawTextW(hdc, &mut text, &mut area, format | DT_CALCRECT);
        let (w, h) = (area.right, area.bottom);
        let x = (label.0 - w / 2).clamp(16, (width - w - 16).max(16));
        let y = if above || mark.shape == Shape::Text { label.1 - h } else { label.1 }.clamp(10, (height - h - 10).max(10));
        let brush = CreateSolidBrush(INK);
        let thin = CreatePen(PS_SOLID, 2, MINT);
        SelectObject(hdc, HGDIOBJ(brush.0));
        SelectObject(hdc, HGDIOBJ(thin.0));
        let _ = RoundRect(hdc, x - 14, y - 7, x + w + 14, y + h + 9, 16, 16);
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, WHITE);
        let mut area = RECT { left: x, top: y, right: x + w, bottom: y + h };
        DrawTextW(hdc, &mut text, &mut area, format);
        SelectObject(hdc, old_font);
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
        for object in [HGDIOBJ(font.0), HGDIOBJ(brush.0), HGDIOBJ(thin.0)] {
            let _ = DeleteObject(object);
        }
    }
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, GetDC, GetPixel, ReleaseDC};

    #[test]
    fn a_circle_goes_around_its_target_and_leaves_it_visible() {
        unsafe {
            let screen = GetDC(None);
            let hdc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, 600, 400);
            let old = SelectObject(hdc, HGDIOBJ(bitmap.0));
            // The screen area starts at -1000, like a second monitor on the left.
            let mark = Mark { shape: Shape::Circle, x: -800, y: 200, width: 100, height: 40, text: "Save".to_string() };
            paint(hdc, &mark, (-1000, 0, 600, 400));
            assert_eq!(GetPixel(hdc, 250, 182), MINT, "the ring above the target");
            assert_eq!(GetPixel(hdc, 250, 220), CLEAR, "the target itself");
            assert_eq!(GetPixel(hdc, 20, 20), CLEAR, "the rest of the screen");
            let label = (100..182).any(|y| (200..300).any(|x| GetPixel(hdc, x, y) == INK));
            assert!(label, "the text above the ring");
            SelectObject(hdc, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(hdc);
            ReleaseDC(None, screen);
        }
    }
}
