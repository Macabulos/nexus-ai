//! Shared application state for the NEXUS desktop app.

use crate::approvals::UiApprovalHandler;
use crate::qwen::QwenServer;
use nexus_ai::{build_provider, ProviderSettings};
use nexus_browser::BrowserManager;
use nexus_core::{AgentEvent, EngineConfig, EventBus, TaskEngine};
use nexus_database::Database;
use nexus_memory::MemoryStore;
use nexus_security::{PathRoots, SecurityManager};
use nexus_vision::VisionService;
use nexus_voice::VoiceService;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

pub const KEY_PROVIDER: &str = "provider";
pub const KEY_APP_SETTINGS: &str = "app.settings";
pub const EVENT_CHANNEL: &str = "nexus://event";

/// User settings that are not part of the AI provider settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    /// Speak assistant replies aloud.
    pub voice_replies: bool,
    /// Speech rate from -10 (slow) to 10 (fast).
    pub voice_rate: i32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            voice_replies: false,
            voice_rate: 1,
        }
    }
}

impl AppSettings {
    pub fn normalized(mut self) -> Self {
        self.voice_rate = self.voice_rate.clamp(-10, 10);
        self
    }
}

pub fn load_provider_settings(db: &Database) -> ProviderSettings {
    db.get_setting(KEY_PROVIDER)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<ProviderSettings>(&raw).ok())
        .unwrap_or_default()
}

pub fn load_app_settings(db: &Database) -> AppSettings {
    db.get_setting(KEY_APP_SETTINGS)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<AppSettings>(&raw).ok())
        .unwrap_or_default()
        .normalized()
}

/// Every folder NEXUS uses. All of them are inside the app-data folder.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub workspace_dir: PathBuf,
    pub screenshots_dir: PathBuf,
    pub browser_profile_dir: PathBuf,
    pub exports_dir: PathBuf,
}

pub fn app_paths() -> AppPaths {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    // Linux: $XDG_DATA_HOME, else ~/.local/share
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))
        .unwrap_or_else(std::env::temp_dir);
    // NEXUS_DATA_DIR lets tests use a throw-away data folder.
    let data_dir = std::env::var_os("NEXUS_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| base.join("NEXUS AI"));
    AppPaths {
        db_path: data_dir.join("nexus.db"),
        workspace_dir: data_dir.join("workspace"),
        screenshots_dir: data_dir.join("screenshots"),
        browser_profile_dir: data_dir.join("browser-profile"),
        exports_dir: data_dir.join("exports"),
        data_dir,
    }
}

/// Turn a report into plain text that sounds natural when spoken.
pub fn strip_for_speech(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '✓' | '✗' | '•' | '⊘' | '■' | '…' | '*' | '`' | '#' | '_' | '>' | '"' => out.push(' '),
            '\n' | '\r' | '\t' => out.push_str(". "),
            c => out.push(c),
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    nexus_core::truncate_chars(&collapsed, 900)
}

pub struct AppState {
    pub db: Arc<Database>,
    pub memory: Arc<MemoryStore>,
    pub security: Arc<SecurityManager>,
    pub events: EventBus,
    pub engine: Arc<TaskEngine>,
    pub vision: Arc<VisionService>,
    pub browser: Arc<BrowserManager>,
    pub voice: Arc<VoiceService>,
    pub approvals: Arc<UiApprovalHandler>,
    pub paths: AppPaths,
    pub qwen: QwenServer,
    provider_error: Mutex<Option<String>>,
}

impl AppState {
    pub fn initialize() -> Result<Arc<Self>, String> {
        let paths = app_paths();
        for dir in [
            &paths.data_dir,
            &paths.workspace_dir,
            &paths.screenshots_dir,
            &paths.browser_profile_dir,
            &paths.exports_dir,
        ] {
            std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        }

        let db = Arc::new(Database::open(&paths.db_path).map_err(|e| format!("Could not open the local database: {e}"))?);
        let roots = PathRoots::for_current_user(&paths.data_dir);
        let security = Arc::new(SecurityManager::new(db.clone(), roots));
        let memory = Arc::new(MemoryStore::new(db.clone()));
        let events = EventBus::new();
        let approvals = Arc::new(UiApprovalHandler::new(events.clone()));
        let vision = Arc::new(VisionService::new());
        let browser = Arc::new(BrowserManager::new(paths.browser_profile_dir.clone()));
        let voice = VoiceService::new(events.clone(), paths.data_dir.join("voice"));
        let registry = nexus_automation::build_registry(vision.clone(), browser.clone());
        let mut config = EngineConfig::default();
        config.screenshot_dir = Some(paths.screenshots_dir.clone());
        let engine = Arc::new(TaskEngine::new(
            registry,
            security.clone(),
            memory.clone(),
            events.clone(),
            approvals.clone(),
            config,
        ));

        // Load the saved AI provider. A broken configuration must not stop the
        // app from starting: NEXUS then runs in offline mode and reports why.
        let saved = load_provider_settings(&db);
        let mut provider_error = None;
        match build_provider(&saved) {
            Ok(provider) => engine.set_provider(provider),
            Err(e) => provider_error = Some(e.message),
        }
        let qwen = QwenServer::default();
        if let Err(e) = qwen.sync(&saved.preset, &paths.data_dir) {
            provider_error = Some(e);
        }

        Ok(Arc::new(Self {
            db,
            memory,
            security,
            events,
            engine,
            vision,
            browser,
            voice,
            approvals,
            paths,
            qwen,
            provider_error: Mutex::new(provider_error),
        }))
    }

    pub fn set_provider_error(&self, message: Option<String>) {
        if let Ok(mut guard) = self.provider_error.lock() {
            *guard = message;
        }
    }

    pub fn provider_error(&self) -> Option<String> {
        self.provider_error.lock().ok().and_then(|g| g.clone())
    }

    pub fn app_settings(&self) -> AppSettings {
        load_app_settings(&self.db)
    }

    /// Speak an assistant reply when "Speak replies aloud" is on.
    pub fn speak_reply(&self, reply: &str) {
        let settings = self.app_settings();
        if !settings.voice_replies {
            return;
        }
        let text = strip_for_speech(reply);
        if text.is_empty() {
            return;
        }
        if let Err(e) = self.voice.speak(&text, settings.voice_rate) {
            self.events.emit(AgentEvent::Error {
                message: format!("Voice output failed: {e}"),
            });
        }
    }

    /// Emergency stop: cancel everything, deny pending approvals, stop voice,
    /// block all further actions and tell the UI.
    pub fn trigger_emergency_stop(&self, reason: &str) {
        nexus_computer::clear_drawings();
        let _ = self.engine.cancel_current();
        self.approvals.cancel_all();
        self.voice.stop_speaking();
        self.voice.cancel_listening();
        self.security.emergency_stop(reason);
        self.events.emit(AgentEvent::EmergencyStop {
            active: true,
            reason: Some(reason.to_string()),
        });
    }

    /// Stop the running task, or close an approval dialog that is still open.
    pub fn cancel_task(&self) -> bool {
        nexus_computer::clear_drawings();
        let cancelled = self.engine.cancel_current();
        if cancelled {
            self.security.audit("user", "task.cancel_requested", None, "ok", None);
            self.voice.stop_speaking();
            self.events.emit(AgentEvent::Status {
                phase: "cancelling".to_string(),
                message: "Stopping the current task…".to_string(),
            });
        } else {
            self.approvals.cancel_all();
        }
        cancelled
    }

    /// Forward every engine event to the web view on the `nexus://event` channel.
    pub fn spawn_event_forwarder(self: &Arc<Self>, app: AppHandle) {
        let mut rx = self.events.subscribe();
        tauri::async_runtime::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(event) => {
                        let _ = app.emit(EVENT_CHANNEL, &event);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Stop background work when the app exits.
    pub fn shutdown(&self) {
        self.voice.stop_speaking();
        self.voice.cancel_listening();
        let _ = self.engine.cancel_current();
        self.approvals.cancel_all();
        let _ = self.qwen.sync("offline", &self.paths.data_dir);
    }
}
