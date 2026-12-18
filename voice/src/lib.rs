//! Voice for NEXUS: offline text-to-speech and speech-to-text with the speech
//! engines built into Windows, plus a small state machine that reports
//! listening/speaking state through the event bus.

pub mod ps;
pub mod stt;
pub mod tts;

pub use stt::recognize_once;
pub use tts::Speaker;

use nexus_core::{AgentEvent, EventBus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    Failed(String),
}

type VResult<T> = Result<T, VoiceError>;

/// Coordinates listening and speaking and emits voice events.
pub struct VoiceService {
    events: EventBus,
    speaker: Speaker,
    listening: AtomicBool,
    cancel_listen: Arc<AtomicBool>,
}

impl VoiceService {
    pub fn new(events: EventBus) -> Arc<Self> {
        let ev = events.clone();
        let on_change: Arc<dyn Fn(bool) + Send + Sync> = Arc::new(move |speaking: bool| {
            ev.emit(AgentEvent::VoiceState {
                state: if speaking { "speaking".to_string() } else { "idle".to_string() },
            });
        });
        Arc::new(Self {
            events,
            speaker: Speaker::new(on_change),
            listening: AtomicBool::new(false),
            cancel_listen: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Speak text. New speech interrupts current speech.
    pub fn speak(&self, text: &str, rate: i32) -> VResult<()> {
        self.speaker.speak(text, rate)
    }

    /// Stop speaking immediately.
    pub fn stop_speaking(&self) {
        self.speaker.stop();
    }

    pub fn is_speaking(&self) -> bool {
        self.speaker.is_speaking()
    }

    pub fn is_listening(&self) -> bool {
        self.listening.load(Ordering::SeqCst)
    }

    /// Start listening for one phrase. The result arrives as a `Transcript`
    /// event. Returns false when listening is already active.
    pub fn start_listening(self: &Arc<Self>, timeout_secs: u64) -> bool {
        if self.listening.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.cancel_listen.store(false, Ordering::SeqCst);
        self.events.emit(AgentEvent::VoiceState {
            state: "listening".to_string(),
        });
        let this = self.clone();
        // Plain thread: Tauri sync commands run outside a Tokio runtime, so spawn_blocking would panic (and abort).
        std::thread::spawn(move || {
            let cancel = this.cancel_listen.clone();
            let result = stt::recognize_once(Duration::from_secs(timeout_secs.clamp(3, 30)), Some(&cancel));
            this.listening.store(false, Ordering::SeqCst);
            match result {
                Ok(Some(text)) => {
                    this.events.emit(AgentEvent::Transcript {
                        text,
                        is_final: true,
                    });
                }
                Ok(None) => {
                    this.events.emit(AgentEvent::Info {
                        message: "No speech was recognized. Try again and speak clearly.".to_string(),
                    });
                }
                Err(e) => {
                    this.events.emit(AgentEvent::Error {
                        message: e.to_string(),
                    });
                }
            }
            this.events.emit(AgentEvent::VoiceState {
                state: "idle".to_string(),
            });
        });
        true
    }

    /// Stop listening (cancels the current recognition).
    pub fn stop_listening(&self) {
        self.cancel_listen.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::ps::{encode_script, recognize_script, speak_script};
    use super::*;
    use base64::Engine as _;

    #[test]
    fn scripts_embed_text_safely() {
        let script = speak_script("Hello 'world'; Remove-Item x", 2);
        assert!(script.contains("$s.Rate = 2"));
        assert!(script.contains("FromBase64String("));
        // The raw text must not appear in the script.
        assert!(!script.contains("Remove-Item"));
        let b64_start = script.find("FromBase64String('").unwrap() + "FromBase64String('".len();
        let b64_end = script[b64_start..].find('\'').unwrap() + b64_start;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&script[b64_start..b64_end])
            .unwrap();
        assert_eq!(String::from_utf8(decoded).unwrap(), "Hello 'world'; Remove-Item x");

        // Rate is clamped.
        assert!(speak_script("x", 99).contains("$s.Rate = 10"));
        assert!(speak_script("x", -99).contains("$s.Rate = -10"));
    }

    #[test]
    fn recognize_script_uses_installed_recognizer() {
        let script = recognize_script(8);
        assert!(script.contains("InstalledRecognizers"));
        assert!(script.contains("DictationGrammar"));
        assert!(script.contains("FromSeconds(8)"));
        assert!(script.contains("NO_RECOGNIZER"));
    }

    #[test]
    fn encoded_command_is_utf16le_base64() {
        let encoded = encode_script("hi");
        let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).unwrap();
        assert_eq!(bytes, vec![b'h', 0, b'i', 0]);
    }

    #[test]
    fn service_reports_speaking_state_for_empty_text_as_noop() {
        let service = VoiceService::new(EventBus::new());
        service.speak("   ", 0).unwrap();
        assert!(!service.is_speaking());
        assert!(!service.is_listening());
        assert!(service.speak(&"x".repeat(5000), 0).is_err());
    }
}
