//! Voice for NEXUS: offline text-to-speech and speech-to-text with the speech
//! engines built into Windows, plus a small state machine that reports
//! listening/speaking state through the event bus.

mod commands;
pub mod ps;
mod setup;
pub mod stt;
pub mod tts;

pub use tts::Speaker;

use nexus_core::{AgentEvent, EventBus};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    Failed(String),
}

type VResult<T> = Result<T, VoiceError>;

/// The optional better speech recognition.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct VoiceSetup {
    pub installed: bool,
    /// Set while it is downloading.
    pub percent: Option<u8>,
    pub error: Option<String>,
}

/// Coordinates listening and speaking and emits voice events.
pub struct VoiceService {
    events: EventBus,
    speaker: Speaker,
    /// Holds the model that tells speech from other sounds.
    voice_dir: PathBuf,
    setup: Mutex<VoiceSetup>,
    listening: AtomicBool,
    /// True while the microphone is really open.
    mic_open: Arc<AtomicBool>,
    stop_listen: AtomicBool,
    cancel_listen: AtomicBool,
}

impl VoiceService {
    pub fn new(events: EventBus, voice_dir: PathBuf) -> Arc<Self> {
        let ev = events.clone();
        let mic_open = Arc::new(AtomicBool::new(false));
        let mic = mic_open.clone();
        let on_change: Arc<dyn Fn(bool) + Send + Sync> = Arc::new(move |speaking: bool| {
            ev.emit(AgentEvent::VoiceState {
                state: if speaking {
                    "speaking"
                } else if mic.load(Ordering::SeqCst) {
                    "listening"
                } else {
                    "idle"
                }
                .to_string(),
            });
        });
        Arc::new(Self {
            events,
            speaker: Speaker::new(on_change),
            voice_dir,
            setup: Mutex::default(),
            listening: AtomicBool::new(false),
            mic_open,
            stop_listen: AtomicBool::new(false),
            cancel_listen: AtomicBool::new(false),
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

    pub fn setup_status(&self) -> VoiceSetup {
        let status = self.setup.lock().unwrap_or_else(|e| e.into_inner()).clone();
        VoiceSetup { installed: status.percent.is_none() && setup::is_installed(&self.voice_dir), ..status }
    }

    /// Download the better speech recognition. The work ends early when it is already running.
    pub async fn install_models(&self) {
        let update = |percent, error| {
            *self.setup.lock().unwrap_or_else(|e| e.into_inner()) = VoiceSetup { installed: false, percent, error };
        };
        {
            let mut status = self.setup.lock().unwrap_or_else(|e| e.into_inner());
            if status.percent.is_some() {
                return;
            }
            status.percent = Some(0);
        }
        let result = setup::install(&self.voice_dir, |percent| update(Some(percent), None)).await;
        update(None, result.err().map(|e| e.to_string()));
    }

    /// Listen until `stop_listening`. The "listening" state is sent when the
    /// microphone is really open, and every phrase arrives as a `Transcript`
    /// event. Returns false when listening is already active.
    pub fn start_listening(self: &Arc<Self>) -> bool {
        if self.listening.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.stop_listen.store(false, Ordering::SeqCst);
        self.cancel_listen.store(false, Ordering::SeqCst);
        self.events.emit(AgentEvent::Info {
            message: "Opening the microphone. Speak when you see \"Listening\".".to_string(),
        });
        let this = self.clone();
        // Plain thread: Tauri sync commands run outside a Tokio runtime, so spawn_blocking would panic (and abort).
        std::thread::spawn(move || {
            let result = stt::listen(
                &this.voice_dir,
                &this.stop_listen,
                &this.cancel_listen,
                // NEXUS must not take its own spoken replies as commands.
                || this.is_speaking(),
                || {
                    this.mic_open.store(true, Ordering::SeqCst);
                    this.events.emit(AgentEvent::VoiceState {
                        state: "listening".to_string(),
                    });
                },
                |text| {
                    this.events.emit(AgentEvent::Transcript { text: commands::correct(text), is_final: true });
                },
            );
            this.mic_open.store(false, Ordering::SeqCst);
            this.listening.store(false, Ordering::SeqCst);
            if let Err(e) = result {
                this.events.emit(AgentEvent::Error {
                    message: e.to_string(),
                });
            }
            this.events.emit(AgentEvent::VoiceState {
                state: "idle".to_string(),
            });
        });
        true
    }

    /// Close the microphone after the phrase being spoken.
    pub fn stop_listening(&self) {
        self.stop_listen.store(true, Ordering::SeqCst);
    }

    /// Stop listening and throw away what was said (emergency stop, exit).
    pub fn cancel_listening(&self) {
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
        let script = recognize_script("C:/x/it's stop", "C:/x/voice");
        // Windows limits a command line to 32767 characters.
        assert!(encode_script(&script).len() < 30_000);
        assert!(script.contains("InstalledRecognizers"));
        assert!(script.contains("DictationGrammar"));
        assert!(script.contains(&format!("GetProcessById({})", std::process::id())));
        assert!(script.contains("NO_RECOGNIZER"));
        assert!(!script.contains("it's stop"), "the path must be encoded");
    }

    /// Needs a microphone: `cargo test -p nexus-voice -- --ignored --nocapture`, then speak.
    #[test]
    #[ignore = "listens to the real microphone"]
    fn microphone_hears_phrases_without_a_button() {
        let (stop, cancel) = (AtomicBool::new(false), AtomicBool::new(false));
        let mut heard = Vec::new();
        std::thread::scope(|s| {
            let on_ready = || {
                println!("LISTENING");
                s.spawn(|| {
                    std::thread::sleep(std::time::Duration::from_secs(15));
                    stop.store(true, Ordering::SeqCst);
                });
            };
            stt::listen(&std::env::temp_dir().join("nexus-no-voice"), &stop, &cancel, || false, on_ready, |t| heard.push(t)).unwrap();
        });
        println!("heard: {heard:?}");
        assert!(!heard.is_empty());
    }

    #[test]
    fn encoded_command_is_utf16le_base64() {
        let encoded = encode_script("hi");
        let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).unwrap();
        assert_eq!(bytes, vec![b'h', 0, b'i', 0]);
    }

    #[test]
    fn service_reports_speaking_state_for_empty_text_as_noop() {
        let service = VoiceService::new(EventBus::new(), PathBuf::new());
        service.speak("   ", 0).unwrap();
        assert!(!service.is_speaking());
        assert!(!service.is_listening());
        assert!(service.speak(&"x".repeat(5000), 0).is_err());
    }
}
