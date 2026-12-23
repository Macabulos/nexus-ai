//! Voice for NEXUS: offline text-to-speech and speech-to-text with the speech
//! engines built into Windows, plus a small state machine that reports
//! listening/speaking state through the event bus.

pub mod ps;
pub mod stt;
pub mod tts;

pub use tts::Speaker;

use nexus_core::{AgentEvent, EventBus};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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
    /// Speaker model and the saved voice of the user.
    voice_dir: PathBuf,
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

    /// True when NEXUS only reacts to the saved voice.
    pub fn only_my_voice(&self) -> bool {
        self.voice_dir.join(ps::PROFILE_FILE).is_file()
    }

    /// Delete the saved voice: NEXUS reacts to everybody again.
    pub fn forget_my_voice(&self) -> VResult<()> {
        match std::fs::remove_file(self.voice_dir.join(ps::PROFILE_FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(VoiceError::Failed(format!("Could not delete the saved voice: {e}")))
            }
            _ => Ok(()),
        }
    }

    /// Learn the user's voice from about 12 seconds of speech.
    pub fn learn_my_voice(self: &Arc<Self>) -> VResult<()> {
        if ps::VOICE_FILES.iter().any(|f| !self.voice_dir.join(f).is_file()) {
            return Err(VoiceError::Unavailable(
                "The voice model is not installed. Run scripts/setup-voice.ps1 from the NEXUS project first.".to_string(),
            ));
        }
        if !self.listen(true) {
            return Err(VoiceError::Failed("Turn the microphone off first.".to_string()));
        }
        Ok(())
    }

    /// Listen until `stop_listening`. The "listening" state is sent when the
    /// microphone is really open, and every phrase arrives as a `Transcript`
    /// event. Returns false when listening is already active.
    pub fn start_listening(self: &Arc<Self>) -> bool {
        self.listen(false)
    }

    fn listen(self: &Arc<Self>, enroll: bool) -> bool {
        if self.listening.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.stop_listen.store(false, Ordering::SeqCst);
        self.cancel_listen.store(false, Ordering::SeqCst);
        self.events.emit(AgentEvent::Info {
            message: if enroll {
                "Opening the microphone. Start reading when it says \"Listening\".".to_string()
            } else {
                "Opening the microphone. Speak when you see \"Listening\".".to_string()
            },
        });
        let this = self.clone();
        // Plain thread: Tauri sync commands run outside a Tokio runtime, so spawn_blocking would panic (and abort).
        std::thread::spawn(move || {
            let mut other_voice_reported = false;
            let result = stt::listen(
                &this.voice_dir,
                enroll,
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
                |heard| {
                    let message = match heard {
                        stt::Heard::Text(text) => {
                            this.events.emit(AgentEvent::Transcript { text, is_final: true });
                            return;
                        }
                        // Once per session: a TV would fill the screen with messages.
                        stt::Heard::OtherVoice if other_voice_reported => return,
                        stt::Heard::OtherVoice => {
                            other_voice_reported = true;
                            "Ignored a voice that does not sound like yours. If it was you, teach NEXUS your voice again in Settings.".to_string()
                        }
                        stt::Heard::Progress(percent) => format!("Learning your voice: {percent}%. Keep reading."),
                        stt::Heard::Enrolled => "Done. NEXUS now reacts only to your voice.".to_string(),
                    };
                    this.events.emit(AgentEvent::Info { message });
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
        let script = recognize_script("C:/x/it's stop", "C:/x/voice", true);
        // Windows limits a command line to 32767 characters.
        assert!(encode_script(&script).len() < 30_000, "{}", encode_script(&script).len());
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
            let dir = std::env::temp_dir().join("nexus-no-voice");
            let on_heard = |h| {
                if let stt::Heard::Text(t) = h {
                    heard.push(t);
                }
            };
            stt::listen(&dir, false, &stop, &cancel, || false, on_ready, on_heard).unwrap();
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
