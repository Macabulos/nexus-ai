//! Offline speech recognition with Windows Speech Recognition
//! (System.Speech). One call listens until it is stopped.

use crate::ps::{recognize_script, spawn_powershell};
use crate::VoiceError;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Keep listening and call `on_text` after every phrase, until `stop` (finishes
/// the current phrase) or `cancel` (drops it) is set. `on_ready` runs when the
/// microphone is open. Phrases heard while `muted` is true, or just after, are dropped.
///
/// This function blocks; call it from a worker thread.
pub fn listen(
    voice_dir: &Path,
    stop: &AtomicBool,
    cancel: &AtomicBool,
    muted: impl Fn() -> bool,
    on_ready: impl FnOnce(),
    on_text: impl FnMut(String),
) -> Result<(), VoiceError> {
    let stop_file = std::env::temp_dir().join(format!("nexus-mic-stop-{}", std::process::id()));
    let _ = std::fs::remove_file(&stop_file);
    let script = recognize_script(&stop_file.to_string_lossy(), &voice_dir.to_string_lossy());
    let result = run(&script, stop, cancel, muted, on_ready, on_text, &stop_file);
    let _ = std::fs::remove_file(&stop_file);
    result
}

fn run(
    script: &str,
    stop: &AtomicBool,
    cancel: &AtomicBool,
    muted: impl Fn() -> bool,
    on_ready: impl FnOnce(),
    mut on_text: impl FnMut(String),
    stop_file: &Path,
) -> Result<(), VoiceError> {
    let mut child = spawn_powershell(script)?;
    let stdout = child.stdout.take().ok_or_else(|| VoiceError::Failed("No output pipe.".to_string()))?;
    let mut stderr = child.stderr.take().ok_or_else(|| VoiceError::Failed("No error pipe.".to_string()))?;
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });

    // Opening the microphone can take several seconds on a slow PC.
    let mut deadline = Some(Instant::now() + Duration::from_secs(60));
    let mut on_ready = Some(on_ready);
    let mut last_muted = None;
    // How long ago the phrase began. Windows does not say; phrases take about a second.
    let mut age = Duration::from_secs(1);
    let mut other_output = String::new();
    loop {
        if muted() {
            last_muted = Some(Instant::now());
        }
        match lines.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                if line == "READY" {
                    deadline = None;
                    if let Some(f) = on_ready.take() {
                        f();
                    }
                } else if let Some(ms) = line.strip_prefix("AGE:") {
                    age = Duration::from_millis(ms.parse().unwrap_or(1000));
                } else if let Some(text) = line.strip_prefix("TEXT:") {
                    // Drops what NEXUS itself said, with half a second for the echo.
                    let own_voice = last_muted.is_some_and(|m: Instant| m.elapsed() < age + Duration::from_millis(500));
                    if !own_voice && !cancel.load(Ordering::SeqCst) {
                        on_text(text.trim().to_string());
                    }
                } else {
                    other_output.push_str(&line);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        let timed_out = deadline.is_some_and(|d| Instant::now() > d);
        let mut kill = cancel.load(Ordering::SeqCst) || timed_out;
        if stop.load(Ordering::SeqCst) && !stop_file.exists() {
            // Stopped before the microphone opened: there is nothing to finish.
            kill |= on_ready.is_some() || std::fs::write(stop_file, "").is_err();
        }
        if kill {
            let _ = child.kill();
            let _ = child.wait();
            if timed_out {
                return Err(VoiceError::Failed("The microphone did not open within 60 seconds.".to_string()));
            }
            return Ok(());
        }
    }
    let stdout_text = other_output;
    let stderr_text = err_reader.join().unwrap_or_default();
    let status = child
        .wait()
        .map_err(|e| VoiceError::Failed(format!("Speech recognition process failed: {e}")))?;
    if !status.success() {
        let raw = format!("{stdout_text} {stderr_text}");
        let message = if raw.contains("NO_RECOGNIZER") {
            "Windows Speech Recognition has no recognizer installed. Add a speech language in Windows Settings > Time & language > Speech."
                .to_string()
        } else if raw.contains("MIC_SILENT") {
            "The microphone sent no sound. Check that it is not muted and that the right one is the default input in Windows Settings > System > Sound."
                .to_string()
        } else {
            let detail = raw.trim().chars().take(300).collect::<String>();
            format!(
                "Speech recognition failed. Check that a microphone is connected and allowed for desktop apps in Windows privacy settings. ({detail})"
            )
        };
        return Err(VoiceError::Failed(message));
    }
    if !stop.load(Ordering::SeqCst) {
        return Err(VoiceError::Failed("The microphone was disconnected. Click it to listen again.".to_string()));
    }
    Ok(())
}
