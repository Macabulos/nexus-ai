//! Text-to-speech with the Windows speech synthesizer. Speech is interruptible:
//! `speak` stops any current sentence and `stop` cancels it immediately.

use crate::ps::{spawn_powershell, speak_script};
use crate::VoiceError;
use std::process::Child;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::Duration;

type ChangeCallback = Arc<dyn Fn(bool) + Send + Sync>;

pub struct Speaker {
    slot: Arc<Mutex<Option<(u64, Child)>>>,
    next_id: AtomicU64,
    on_change: ChangeCallback,
}

impl Speaker {
    pub fn new(on_change: ChangeCallback) -> Self {
        Self {
            slot: Arc::new(Mutex::new(None)),
            next_id: AtomicU64::new(0),
            on_change,
        }
    }

    /// True while speech is playing.
    pub fn is_speaking(&self) -> bool {
        match self.slot.lock() {
            Ok(mut guard) => match guard.as_mut() {
                Some((_, child)) => matches!(child.try_wait(), Ok(None)),
                None => false,
            },
            Err(_) => false,
        }
    }

    /// Start speaking `text`. Any current speech is interrupted first.
    /// `rate` is -10 (slow) to 10 (fast); 0 is normal.
    pub fn speak(&self, text: &str, rate: i32) -> Result<(), VoiceError> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        if text.chars().count() > 4000 {
            return Err(VoiceError::Failed("The text is too long to speak (4000 characters at most).".to_string()));
        }
        // Stop current speech without a duplicate idle event.
        let previous = self.slot.lock().ok().and_then(|mut g| g.take());
        if let Some((_, mut child)) = previous {
            let _ = child.kill();
            let _ = child.wait();
        }

        let script = speak_script(text, rate);
        let child = spawn_powershell(&script)?;
        let generation = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut guard) = self.slot.lock() {
            *guard = Some((generation, child));
        }
        (self.on_change)(true);

        let slot = self.slot.clone();
        let on_change = self.on_change.clone();
        std::thread::spawn(move || loop {
            sleep(Duration::from_millis(100));
            let finished = {
                let mut guard = match slot.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                match guard.as_mut() {
                    Some((g, child)) if *g == generation => match child.try_wait() {
                        Ok(Some(_)) | Err(_) => {
                            *guard = None;
                            true
                        }
                        Ok(None) => false,
                    },
                    _ => return,
                }
            };
            if finished {
                on_change(false);
                return;
            }
        });
        Ok(())
    }

    /// Stop speaking now.
    pub fn stop(&self) {
        let previous = self.slot.lock().ok().and_then(|mut g| g.take());
        if let Some((_, mut child)) = previous {
            let _ = child.kill();
            let _ = child.wait();
            (self.on_change)(false);
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        let previous = self.slot.lock().ok().and_then(|mut g| g.take());
        if let Some((_, mut child)) = previous {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
