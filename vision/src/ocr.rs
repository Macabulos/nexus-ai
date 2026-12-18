//! OCR with the OCR engine built into Windows 10/11 (Windows.Media.Ocr).
//! It works offline with the OCR language packs installed on the PC.

use crate::error::{VResult, VisionError};
use nexus_core::ScreenImage;
use std::future::IntoFuture;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OcrLine {
    pub text: String,
    /// Bounding box in virtual-screen coordinates.
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct OcrResult {
    pub text: String,
    pub lines: Vec<OcrLine>,
}

/// True when Windows OCR is ready (a language with OCR support is installed).
pub fn available() -> bool {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
}

/// Poll a future to completion on the current thread. The WinRT async
/// adapter checks the operation status on every poll, so a simple sleep loop
/// with a no-op waker is enough and needs no executor.
fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Wake, Waker};
    struct Noop;
    impl Wake for Noop {
        fn wake(self: std::sync::Arc<Self>) {}
    }
    let waker = Waker::from(std::sync::Arc::new(Noop));
    let mut cx = Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(v) => return v,
            Poll::Pending => std::thread::sleep(std::time::Duration::from_millis(4)),
        }
    }
}

/// Recognise text in a screenshot. Bounding boxes are mapped to screen
/// coordinates using the image origin. The WinRT work runs on a blocking
/// thread because WinRT objects are not `Send`.
pub async fn recognize(image: &ScreenImage) -> VResult<OcrResult> {
    let image = image.clone();
    tokio::task::spawn_blocking(move || recognize_blocking(&image))
        .await
        .map_err(|e| VisionError::Failed(format!("OCR task failed: {e}")))?
}

fn recognize_blocking(image: &ScreenImage) -> VResult<OcrResult> {
    if !image.is_valid() {
        return Err(VisionError::Failed("The screenshot is empty or invalid.".to_string()));
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| {
        VisionError::OcrUnavailable(format!(
            "Windows OCR is not ready. Install a Windows language pack with OCR support. ({e})"
        ))
    })?;

    // Windows OCR reads BGRA8.
    let mut bgra = image.rgba.clone();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }
    let writer = DataWriter::new().map_err(|e| VisionError::Failed(format!("OCR buffer error: {e}")))?;
    writer
        .WriteBytes(&bgra)
        .map_err(|e| VisionError::Failed(format!("OCR buffer error: {e}")))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| VisionError::Failed(format!("OCR buffer error: {e}")))?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, image.width as i32, image.height as i32)
        .map_err(|e| VisionError::Failed(format!("OCR could not read the image: {e}")))?;
    let operation = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| VisionError::Failed(format!("OCR could not start: {e}")))?;
    let result = block_on(operation.into_future())
        .map_err(|e| VisionError::Failed(format!("OCR failed: {e}")))?;

    let text = result.Text().map(|h| h.to_string()).unwrap_or_default();
    let mut lines = Vec::new();
    if let Ok(ocr_lines) = result.Lines() {
        let count = ocr_lines.Size().unwrap_or(0);
        for i in 0..count {
            let Ok(line) = ocr_lines.GetAt(i) else { continue };
            let line_text = line.Text().map(|h| h.to_string()).unwrap_or_default();
            if line_text.trim().is_empty() {
                continue;
            }
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            if let Ok(words) = line.Words() {
                let wc = words.Size().unwrap_or(0);
                for j in 0..wc {
                    let Ok(word) = words.GetAt(j) else { continue };
                    if let Ok(r) = word.BoundingRect() {
                        min_x = min_x.min(r.X);
                        min_y = min_y.min(r.Y);
                        max_x = max_x.max(r.X + r.Width);
                        max_y = max_y.max(r.Y + r.Height);
                    }
                }
            }
            if max_x > min_x && max_y > min_y {
                lines.push(OcrLine {
                    text: line_text.trim().to_string(),
                    x: image.origin_x + min_x.round() as i32,
                    y: image.origin_y + min_y.round() as i32,
                    width: (max_x - min_x).round() as i32,
                    height: (max_y - min_y).round() as i32,
                });
            } else {
                lines.push(OcrLine {
                    text: line_text.trim().to_string(),
                    x: image.origin_x,
                    y: image.origin_y,
                    width: 0,
                    height: 0,
                });
            }
        }
    }
    Ok(OcrResult {
        text: text.trim().to_string(),
        lines,
    })
}
