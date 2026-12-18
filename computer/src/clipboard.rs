//! Clipboard read and write (text only) through the Win32 clipboard API.

use crate::error::{CResult, ComputerError};
use crate::init;
use std::thread::sleep;
use std::time::Duration;
use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HANDLE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

/// CF_UNICODETEXT clipboard format id (Win32 constant).
const CF_UNICODETEXT: u32 = 13;

fn open_with_retry() -> CResult<()> {
    for _ in 0..15 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return Ok(());
        }
        sleep(Duration::from_millis(25));
    }
    Err(ComputerError::Failed(
        "The clipboard is busy with another app. Try again in a moment.".to_string(),
    ))
}

/// Replace the clipboard text.
pub fn set_clipboard(text: &str) -> CResult<()> {
    init();
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    open_with_retry()?;
    unsafe {
        let _ = EmptyClipboard();
        let hmem = match GlobalAlloc(GMEM_MOVEABLE, bytes) {
            Ok(h) => h,
            Err(e) => {
                let _ = CloseClipboard();
                return Err(ComputerError::Failed(format!("Could not allocate clipboard memory: {e}")));
            }
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return Err(ComputerError::Failed("Could not lock clipboard memory.".to_string()));
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);
        let result = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hmem.0)));
        match result {
            Ok(_) => {}
            Err(e) => {
                let _ = GlobalFree(Some(hmem));
                let _ = CloseClipboard();
                return Err(ComputerError::Failed(format!("Could not set the clipboard: {e}")));
            }
        }
        let _ = CloseClipboard();
    }
    Ok(())
}

/// Read the clipboard text. Returns an empty string when there is no text.
pub fn read_clipboard() -> CResult<String> {
    init();
    open_with_retry()?;
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
            let _ = CloseClipboard();
            return Ok(String::new());
        }
        let handle = match GetClipboardData(CF_UNICODETEXT) {
            Ok(h) => h,
            Err(e) => {
                let _ = CloseClipboard();
                return Err(ComputerError::Failed(format!("Could not read the clipboard: {e}")));
            }
        };
        if handle.0.is_null() {
            let _ = CloseClipboard();
            return Ok(String::new());
        }
        let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return Err(ComputerError::Failed("Could not lock the clipboard data.".to_string()));
        }
        // Bound the scan so a damaged clipboard cannot hang NEXUS.
        let mut len = 0usize;
        while len < 1_000_000 && *ptr.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        let _ = GlobalUnlock(HGLOBAL(handle.0));
        let _ = CloseClipboard();
        Ok(text)
    }
}
