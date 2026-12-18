//! Offline speech recognition with Windows Speech Recognition
//! (System.Speech). One call listens for one phrase and returns its text.

use crate::ps::{recognize_script, spawn_powershell};
use crate::VoiceError;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Listen once for up to `timeout`. Returns:
/// - `Ok(Some(text))` when a phrase was recognized,
/// - `Ok(None)` when nothing was heard, or the `cancel` flag stopped it,
/// - `Err(..)` when speech recognition is not available.
///
/// This function blocks; call it from a worker thread.
pub fn recognize_once(timeout: Duration, cancel: Option<&AtomicBool>) -> Result<Option<String>, VoiceError> {
    let script = recognize_script(timeout.as_secs().clamp(3, 30));
    let mut child = spawn_powershell(&script)?;
    let mut stdout = child.stdout.take().ok_or_else(|| VoiceError::Failed("No output pipe.".to_string()))?;
    let mut stderr = child.stderr.take().ok_or_else(|| VoiceError::Failed("No error pipe.".to_string()))?;
    let out_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });

    let started = Instant::now();
    let limit = timeout + Duration::from_secs(6);
    let mut killed = false;
    let mut status = None;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                status = Some(st);
                break;
            }
            Ok(None) => {
                let stop = cancel.map(|c| c.load(Ordering::SeqCst)).unwrap_or(false);
                if stop || started.elapsed() > limit {
                    let _ = child.kill();
                    let _ = child.wait();
                    killed = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(VoiceError::Failed(format!("Speech recognition process failed: {e}"))),
        }
    }
    let stdout_text = out_reader.join().unwrap_or_default();
    let stderr_text = err_reader.join().unwrap_or_default();
    if killed {
        return Ok(None);
    }
    let status = status.expect("status is set unless killed");
    if !status.success() {
        let raw = format!("{stdout_text} {stderr_text}");
        let message = if raw.contains("NO_RECOGNIZER") {
            "Windows Speech Recognition has no recognizer installed. Add a speech language in Windows Settings > Time & language > Speech."
                .to_string()
        } else {
            let detail = raw.trim().chars().take(300).collect::<String>();
            format!(
                "Speech recognition failed. Check that a microphone is connected and allowed for desktop apps in Windows privacy settings. ({detail})"
            )
        };
        return Err(VoiceError::Failed(message));
    }
    let text = stdout_text.trim().to_string();
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}
