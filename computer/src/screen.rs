//! Screen capture with GDI BitBlt into an RGBA [`ScreenImage`].

use crate::error::{CResult, ComputerError};
use crate::init;
use nexus_core::ScreenImage;
use std::mem::size_of;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

/// Capture the whole virtual desktop (all monitors). The returned image
/// records the screen origin in `origin_x` / `origin_y`.
pub fn capture_screen() -> CResult<ScreenImage> {
    init();
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if width <= 0 || height <= 0 {
            return Err(ComputerError::Failed("Windows reported no screen size.".to_string()));
        }

        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err(ComputerError::Failed("Could not get the screen device context.".to_string()));
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
        let old = SelectObject(mem_dc, HGDIOBJ(bitmap.0));

        let blt = BitBlt(mem_dc, 0, 0, width, height, Some(screen_dc), vx, vy, SRCCOPY);
        if blt.is_err() {
            SelectObject(mem_dc, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(mem_dc);
            ReleaseDC(None, screen_dc);
            return Err(ComputerError::Failed("BitBlt could not copy the screen.".to_string()));
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative height asks for a top-down bitmap.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; width as usize * height as usize * 4];
        let lines = GetDIBits(
            mem_dc,
            bitmap,
            0,
            height as u32,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(mem_dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);

        if lines == 0 {
            return Err(ComputerError::Failed("GetDIBits could not read the screen pixels.".to_string()));
        }

        // GDI gives BGRA with an unused alpha byte. Convert to opaque RGBA.
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        Ok(ScreenImage::new(width as u32, height as u32, vx, vy, buf))
    }
}

/// The virtual desktop rectangle as `(x, y, width, height)`.
pub fn virtual_screen_rect() -> CResult<(i32, i32, i32, i32)> {
    unsafe {
        let rect = (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        if rect.2 <= 0 || rect.3 <= 0 {
            return Err(ComputerError::Failed("Windows reported no screen size.".to_string()));
        }
        Ok(rect)
    }
}

#[allow(dead_code)]
fn _assert_hwnd_type(_: HWND) {}
