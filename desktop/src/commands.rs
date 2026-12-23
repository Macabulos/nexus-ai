//! Tauri commands: the whole API the NEXUS user interface can call.
//!
//! Everything here goes through the same security layer the agent uses:
//! permission changes, allowlists, memory wipe, provider changes and voice
//! actions are all written to the audit log.

use crate::state::{load_provider_settings, AppSettings, AppState, KEY_APP_SETTINGS, KEY_PROVIDER};
use nexus_ai::ProviderSettings;
use nexus_browser::BrowserStatus;
use nexus_core::ApprovalDecision;
use nexus_database::{
    AppAllowlistRecord, AuditRecord, ConversationRecord, DbStats, MessageRecord, PreferenceRecord, TaskDetail,
    TaskRunRecord,
};
use nexus_security::{Permission, PermissionMode, SecurityManager};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use tauri::{LogicalSize, PhysicalPosition, PhysicalSize, State};
use uuid::Uuid;

// ---------------------------------------------------------------------------
// View types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct EmergencyView {
    pub active: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VoiceView {
    pub listening: bool,
    pub speaking: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PermissionView {
    pub key: String,
    pub title: String,
    pub description: String,
    pub risk: String,
    pub mode: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetView {
    pub id: String,
    pub label: String,
    pub description: String,
    pub base_url: String,
    pub default_model: String,
    pub needs_key: bool,
    pub local: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderView {
    pub preset: String,
    pub base_url: String,
    pub model: String,
    pub resolved_base_url: String,
    pub resolved_model: String,
    pub api_key_masked: String,
    pub has_key: bool,
    pub json_mode: bool,
    pub timeout_secs: u64,
    pub active_name: Option<String>,
    pub active_local: Option<bool>,
    pub offline: bool,
    pub error: Option<String>,
    pub presets: Vec<PresetView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderTestView {
    pub ok: bool,
    pub message: String,
    pub latency_ms: u64,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DomainPolicyView {
    pub restricted: bool,
    pub domains: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PathsView {
    pub desktop: String,
    pub documents: String,
    pub downloads: String,
    pub home: String,
    pub workspace: String,
    pub data_dir: String,
    pub screenshots_dir: String,
    pub exports_dir: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Bootstrap {
    pub app_name: &'static str,
    pub app_version: &'static str,
    pub description: &'static str,
    pub dpi: &'static str,
    pub data_dir: String,
    pub db_path: String,
    pub conversations: Vec<ConversationRecord>,
    pub provider: ProviderView,
    pub permissions: Vec<PermissionView>,
    pub app_allowlist: Vec<AppAllowlistRecord>,
    pub domain_allowlist: Vec<String>,
    pub domain_restricted: bool,
    pub preferences: Vec<PreferenceRecord>,
    pub app_settings: AppSettings,
    pub emergency: EmergencyView,
    pub voice: VoiceView,
    pub browser: BrowserStatus,
    pub ocr_available: bool,
    pub recent_tasks: Vec<TaskRunRecord>,
    pub audit: Vec<AuditRecord>,
    pub stats: DbStats,
    pub paths: PathsView,
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SendResult {
    pub conversation_id: String,
    pub turn_id: String,
    pub task_id: Option<String>,
    pub status: String,
    pub reply: String,
    pub verified: Option<bool>,
    pub steps_ok: usize,
    pub steps_failed: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProviderInput {
    pub preset: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_key: bool,
    #[serde(default)]
    pub json_mode: bool,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn permission_views(security: &SecurityManager) -> Vec<PermissionView> {
    Permission::ALL
        .iter()
        .map(|p| PermissionView {
            key: p.key().to_string(),
            title: p.title().to_string(),
            description: p.description().to_string(),
            risk: p.risk().as_str().to_string(),
            mode: security.permission_mode(*p).as_str().to_string(),
        })
        .collect()
}

fn emergency_view(st: &AppState) -> EmergencyView {
    EmergencyView {
        active: st.security.is_emergency_stopped(),
        reason: st.security.emergency_reason(),
    }
}

fn voice_view(st: &AppState) -> VoiceView {
    VoiceView {
        listening: st.voice.is_listening(),
        speaking: st.voice.is_speaking(),
    }
}

fn domain_policy(st: &AppState) -> DomainPolicyView {
    DomainPolicyView {
        restricted: st.security.domain_restricted(),
        domains: st.security.domains(),
    }
}

fn provider_view(st: &AppState) -> ProviderView {
    let saved = load_provider_settings(&st.db);
    let resolved = saved.resolved();
    let provider = st.engine.provider();
    let (active_name, active_local) = match &provider {
        Some(p) => (Some(p.name()), Some(p.is_local())),
        None => (None, None),
    };
    ProviderView {
        preset: saved.preset.clone(),
        base_url: saved.base_url.clone(),
        model: saved.model.clone(),
        resolved_base_url: resolved.base_url,
        resolved_model: resolved.model,
        api_key_masked: nexus_ai::mask_key(saved.api_key.as_deref().unwrap_or("")),
        has_key: saved.api_key.as_deref().map(|k| !k.trim().is_empty()).unwrap_or(false),
        json_mode: saved.json_mode,
        timeout_secs: saved.timeout_secs,
        offline: provider.is_none(),
        active_name,
        active_local,
        error: st.provider_error(),
        presets: nexus_ai::presets()
            .iter()
            .map(|p| PresetView {
                id: p.id.to_string(),
                label: p.label.to_string(),
                description: p.description.to_string(),
                base_url: p.base_url.to_string(),
                default_model: p.default_model.to_string(),
                needs_key: p.needs_key,
                local: p.local,
            })
            .collect(),
    }
}

fn allowed_paths(st: &AppState) -> Vec<String> {
    let roots = st.security.roots();
    let mut out = vec![
        format!("{}", roots.workspace.display()),
        format!("{}", roots.desktop.display()),
        format!("{}", roots.documents.display()),
        format!("{}", roots.downloads.display()),
    ];
    for name in ["Pictures", "Videos", "Music"] {
        out.push(format!("{}", roots.home.join(name).display()));
    }
    out
}

// ---------------------------------------------------------------------------
// Startup and chat
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn app_bootstrap(state: State<'_, Arc<AppState>>) -> Result<Bootstrap, String> {
    let st = state.inner().clone();
    let roots = st.security.roots();
    let tools = st.engine.registry().names();
    let browser = st.browser.status().await;
    Ok(Bootstrap {
        app_name: "NEXUS AI",
        app_version: env!("CARGO_PKG_VERSION"),
        description: "Your Personal AI Computer Assistant",
        dpi: "Per-monitor DPI aware",
        data_dir: st.paths.data_dir.to_string_lossy().to_string(),
        db_path: st.paths.db_path.to_string_lossy().to_string(),
        conversations: st.memory.conversations().map_err(|e| e.to_string())?,
        provider: provider_view(&st),
        permissions: permission_views(&st.security),
        app_allowlist: st.security.app_allowlist(),
        domain_allowlist: st.security.domains(),
        domain_restricted: st.security.domain_restricted(),
        preferences: st.memory.preferences().map_err(|e| e.to_string())?,
        app_settings: st.app_settings(),
        emergency: emergency_view(&st),
        voice: voice_view(&st),
        browser,
        ocr_available: st.vision.ocr_available(),
        recent_tasks: st.memory.task_runs(60).map_err(|e| e.to_string())?,
        audit: st.security.recent_audit(80),
        stats: st.memory.stats().map_err(|e| e.to_string())?,
        paths: PathsView {
            desktop: roots.desktop.to_string_lossy().to_string(),
            documents: roots.documents.to_string_lossy().to_string(),
            downloads: roots.downloads.to_string_lossy().to_string(),
            home: roots.home.to_string_lossy().to_string(),
            workspace: roots.workspace.to_string_lossy().to_string(),
            data_dir: st.paths.data_dir.to_string_lossy().to_string(),
            screenshots_dir: st.paths.screenshots_dir.to_string_lossy().to_string(),
            exports_dir: st.paths.exports_dir.to_string_lossy().to_string(),
        },
        tools,
    })
}

#[tauri::command]
pub async fn send_message(
    state: State<'_, Arc<AppState>>,
    conversation_id: Option<String>,
    text: String,
) -> Result<SendResult, String> {
    let st = state.inner().clone();
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Type an instruction first.".to_string());
    }
    if st.security.is_emergency_stopped() {
        return Err("Emergency stop is active. Press Resume before you send a new request.".to_string());
    }
    let cid = conversation_id
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    st.security.audit(
        "user",
        "message.sent",
        Some(&cid),
        "ok",
        Some(&nexus_core::truncate_chars(&text, 160)),
    );
    leave_keyboard_to_other_app();
    let result = st.engine.run_turn(&cid, &text, None).await;
    if !result.reply.trim().is_empty() {
        st.speak_reply(&result.reply);
    }
    Ok(SendResult {
        conversation_id: result.conversation_id,
        turn_id: result.turn_id,
        task_id: result.task_id,
        status: result.status.as_str().to_string(),
        reply: result.reply,
        verified: result.verified,
        steps_ok: result.steps_ok,
        steps_failed: result.steps_failed,
    })
}

#[tauri::command]
pub fn cancel_task(state: State<'_, Arc<AppState>>) -> bool {
    state.cancel_task()
}

#[tauri::command]
pub fn emergency_stop(state: State<'_, Arc<AppState>>, reason: Option<String>) -> EmergencyView {
    let st = state.inner();
    let reason = reason
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "Emergency stop pressed in NEXUS.".to_string());
    st.trigger_emergency_stop(&reason);
    emergency_view(st)
}

#[tauri::command]
pub fn clear_emergency_stop(state: State<'_, Arc<AppState>>) -> EmergencyView {
    let st = state.inner();
    st.security.clear_emergency_stop();
    st.events.emit(nexus_core::AgentEvent::EmergencyStop {
        active: false,
        reason: None,
    });
    emergency_view(st)
}

#[tauri::command]
pub fn respond_approval(state: State<'_, Arc<AppState>>, id: String, decision: ApprovalDecision) -> bool {
    let st = state.inner();
    if matches!(decision, ApprovalDecision::Timeout) {
        return false;
    }
    leave_keyboard_to_other_app();
    let answered = st.approvals.respond(&id, decision);
    if answered {
        st.security.audit("user", "approval.responded", Some(&id), decision.as_str(), None);
        st.events.emit(nexus_core::AgentEvent::ApprovalResolved {
            id,
            decision: decision.as_str().to_string(),
        });
    }
    answered
}

// ---------------------------------------------------------------------------
// Conversations and history
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_conversations(state: State<'_, Arc<AppState>>) -> Result<Vec<ConversationRecord>, String> {
    state.memory.conversations().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_messages(
    state: State<'_, Arc<AppState>>,
    conversation_id: String,
    limit: Option<usize>,
) -> Result<Vec<MessageRecord>, String> {
    state
        .memory
        .messages(&conversation_id, limit.unwrap_or(500).clamp(1, 2000))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_conversation(state: State<'_, Arc<AppState>>) -> Result<ConversationRecord, String> {
    let st = state.inner();
    let id = Uuid::new_v4().to_string();
    st.memory.ensure_conversation(&id, "New conversation").map_err(|e| e.to_string())?;
    st.memory
        .conversation(&id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "The conversation could not be created.".to_string())
}

#[tauri::command]
pub fn rename_conversation(state: State<'_, Arc<AppState>>, id: String, title: String) -> Result<(), String> {
    state.memory.rename_conversation(&id, &title).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_conversation(state: State<'_, Arc<AppState>>, id: String) -> Result<bool, String> {
    let st = state.inner();
    let deleted = st.memory.delete_conversation(&id).map_err(|e| e.to_string())?;
    if deleted {
        st.security.audit("user", "conversation.deleted", Some(&id), "ok", None);
    }
    Ok(deleted)
}

#[tauri::command]
pub fn list_tasks(state: State<'_, Arc<AppState>>, limit: Option<usize>) -> Result<Vec<TaskRunRecord>, String> {
    state
        .memory
        .task_runs(limit.unwrap_or(100).clamp(1, 500))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_task_detail(state: State<'_, Arc<AppState>>, id: String) -> Result<Option<TaskDetail>, String> {
    state.memory.task_detail(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_audit(state: State<'_, Arc<AppState>>, limit: Option<usize>) -> Result<Vec<AuditRecord>, String> {
    Ok(state.security.recent_audit(limit.unwrap_or(150).clamp(1, 1000)))
}

// ---------------------------------------------------------------------------
// Security: permissions, allowlists, browser domains
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_permissions(state: State<'_, Arc<AppState>>) -> Vec<PermissionView> {
    permission_views(&state.security)
}

#[tauri::command]
pub fn set_permission(state: State<'_, Arc<AppState>>, key: String, mode: String) -> Result<Vec<PermissionView>, String> {
    let permission = Permission::from_key(&key).ok_or_else(|| format!("\"{key}\" is not a NEXUS permission."))?;
    let parsed = match mode.as_str() {
        "ask" => PermissionMode::Ask,
        "always" => PermissionMode::Always,
        "denied" => PermissionMode::Denied,
        other => return Err(format!("Unknown permission mode \"{other}\". Use ask, always or denied.")),
    };
    state.security.set_mode(permission, parsed)?;
    Ok(permission_views(&state.security))
}

#[tauri::command]
pub fn add_app_allowlist(state: State<'_, Arc<AppState>>, app: String) -> Result<Vec<AppAllowlistRecord>, String> {
    let st = state.inner();
    let name = app.trim();
    if name.is_empty() {
        return Err("Enter an app name.".to_string());
    }
    let (key, display, exe) = nexus_automation::resolve_allowlist_key(name).ok_or_else(|| {
        format!(
            "NEXUS could not find an app named \"{}\". Use a known app (for example chrome, notepad, calculator, vscode) or the full path of the program file.",
            nexus_core::truncate_chars(name, 60)
        )
    })?;
    st.security.add_app(&key, &display, exe.as_deref())?;
    Ok(st.security.app_allowlist())
}

#[tauri::command]
pub fn remove_app_allowlist(state: State<'_, Arc<AppState>>, key: String) -> Vec<AppAllowlistRecord> {
    let st = state.inner();
    st.security.remove_app(&key);
    st.security.app_allowlist()
}

#[tauri::command]
pub fn set_domain_policy(state: State<'_, Arc<AppState>>, restricted: bool) -> DomainPolicyView {
    let st = state.inner();
    st.security.set_domain_restricted(restricted);
    domain_policy(st)
}

#[tauri::command]
pub fn add_domain(state: State<'_, Arc<AppState>>, domain: String) -> Result<DomainPolicyView, String> {
    let st = state.inner();
    st.security.add_domain(&domain)?;
    Ok(domain_policy(st))
}

#[tauri::command]
pub fn remove_domain(state: State<'_, Arc<AppState>>, domain: String) -> DomainPolicyView {
    let st = state.inner();
    st.security.remove_domain(&domain);
    domain_policy(st)
}

// ---------------------------------------------------------------------------
// AI provider
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_provider_config(state: State<'_, Arc<AppState>>) -> ProviderView {
    provider_view(state.inner())
}

#[tauri::command]
pub fn save_provider_config(state: State<'_, Arc<AppState>>, input: ProviderInput) -> Result<ProviderView, String> {
    let st = state.inner();
    let existing = load_provider_settings(&st.db);
    let preset_id = input.preset.trim();
    let Some(preset) = nexus_ai::preset(preset_id) else {
        return Err(format!("Unknown AI provider \"{preset_id}\"."));
    };

    let mut settings = ProviderSettings {
        preset: preset.id.to_string(),
        base_url: input.base_url.trim().to_string(),
        model: input.model.trim().to_string(),
        api_key: None,
        json_mode: input.json_mode,
        timeout_secs: input.timeout_secs.unwrap_or(existing.timeout_secs).clamp(5, 600),
    };
    if preset.id == "offline" {
        settings.base_url.clear();
        settings.model.clear();
        settings.timeout_secs = existing.timeout_secs.max(10);
    } else {
        let typed_key = input
            .api_key
            .as_deref()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty());
        settings.api_key = if input.clear_key {
            None
        } else if let Some(key) = typed_key {
            Some(key)
        } else if existing.preset == preset.id {
            // Keep the stored key while the user edits other fields.
            existing.api_key.clone()
        } else {
            None
        };
    }

    // Validate by building the provider before anything is saved.
    let provider = nexus_ai::build_provider(&settings).map_err(|e| e.message)?;
    st.qwen.sync(preset.id, &st.paths.data_dir)?;
    let raw = serde_json::to_string(&settings).map_err(|e| e.to_string())?;
    st.db.set_setting(KEY_PROVIDER, &raw).map_err(|e| e.to_string())?;
    st.engine.set_provider(provider.clone());
    st.set_provider_error(None);
    let outcome = match &provider {
        Some(p) => format!("active: {}", p.name()),
        None => "offline planner".to_string(),
    };
    st.security.audit("user", "provider.changed", Some(preset.id), "ok", Some(&outcome));
    Ok(provider_view(st))
}

#[tauri::command]
pub async fn test_provider(state: State<'_, Arc<AppState>>) -> Result<ProviderTestView, String> {
    let st = state.inner().clone();
    let settings = load_provider_settings(&st.db);
    let provider = nexus_ai::build_provider(&settings).map_err(|e| e.message)?;
    let Some(p) = provider else {
        return Err("Offline mode is active. Choose a model provider and save it first.".to_string());
    };
    let started = std::time::Instant::now();
    match p.health().await {
        Ok(reply) => {
            let ms = started.elapsed().as_millis() as u64;
            let message = format!(
                "{} answered: \"{}\"",
                p.name(),
                nexus_core::truncate_chars(reply.trim(), 80)
            );
            st.security
                .audit("user", "provider.test", Some(&settings.preset), "ok", Some(&format!("{ms} ms")));
            Ok(ProviderTestView {
                ok: true,
                message,
                latency_ms: ms,
                model: Some(p.name()),
            })
        }
        Err(e) => {
            st.security.audit(
                "user",
                "provider.test",
                Some(&settings.preset),
                "failed",
                Some(&nexus_core::truncate_chars(&e.message, 200)),
            );
            Err(format!("The provider did not answer: {}", e.message))
        }
    }
}

#[tauri::command]
pub fn memory_stats(state: State<'_, Arc<AppState>>) -> Result<DbStats, String> {
    state.memory.stats().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// App settings and voice
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_app_settings(state: State<'_, Arc<AppState>>) -> AppSettings {
    state.app_settings()
}

#[tauri::command]
pub fn save_app_settings(state: State<'_, Arc<AppState>>, settings: AppSettings) -> Result<AppSettings, String> {
    let st = state.inner();
    let normalized = settings.normalized();
    let raw = serde_json::to_string(&normalized).map_err(|e| e.to_string())?;
    st.db.set_setting(KEY_APP_SETTINGS, &raw).map_err(|e| e.to_string())?;
    st.security.audit(
        "user",
        "settings.changed",
        Some("app"),
        "ok",
        Some(&format!(
            "speak replies: {}, rate: {}",
            normalized.voice_replies, normalized.voice_rate
        )),
    );
    Ok(normalized)
}

#[tauri::command]
pub fn voice_status(state: State<'_, Arc<AppState>>) -> VoiceView {
    voice_view(state.inner())
}

#[tauri::command]
pub fn voice_setup_status(state: State<'_, Arc<AppState>>) -> nexus_voice::VoiceSetup {
    state.voice.setup_status()
}

/// Returns when the download is finished; the screen follows it with `voice_setup_status`.
#[tauri::command]
pub async fn install_voice(state: State<'_, Arc<AppState>>) -> Result<nexus_voice::VoiceSetup, String> {
    let st = state.inner();
    st.voice.install_models().await;
    let status = st.voice.setup_status();
    st.security.audit("user", "voice.install", None, if status.installed { "ok" } else { "error" }, status.error.as_deref());
    Ok(status)
}

#[tauri::command]
pub fn start_listening(state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let st = state.inner();
    if st.security.permission_mode(Permission::Voice) == PermissionMode::Denied {
        return Err("Voice is denied in Security settings.".to_string());
    }
    st.security.audit("user", "voice.listen", None, "ok", Some("microphone turned on"));
    Ok(st.voice.start_listening())
}

#[tauri::command]
pub fn stop_listening(state: State<'_, Arc<AppState>>) {
    state.voice.stop_listening();
}

#[tauri::command]
pub fn test_voice(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let st = state.inner();
    if st.security.permission_mode(Permission::Voice) == PermissionMode::Denied {
        return Err("Voice is denied in Security settings.".to_string());
    }
    let settings = st.app_settings();
    st.voice
        .speak("Hello. I am NEXUS, your personal AI computer assistant.", settings.voice_rate)
        .map_err(|e| e.to_string())?;
    st.security.audit("user", "voice.test", None, "ok", None);
    Ok(())
}

#[tauri::command]
pub fn stop_speaking(state: State<'_, Arc<AppState>>) {
    state.voice.stop_speaking();
}

// ---------------------------------------------------------------------------
// Memory: preferences, export, wipe
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_preferences(state: State<'_, Arc<AppState>>) -> Result<Vec<PreferenceRecord>, String> {
    state.memory.preferences().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_preference(
    state: State<'_, Arc<AppState>>,
    key: String,
    value: String,
) -> Result<Vec<PreferenceRecord>, String> {
    let st = state.inner();
    let key = key.trim().to_lowercase();
    if key.is_empty() || key.len() > 40 || !key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return Err("The key must be 1 to 40 characters: letters, digits, dots, dashes or underscores.".to_string());
    }
    let value = value.trim();
    if value.is_empty() {
        return Err("The preference text is empty.".to_string());
    }
    if value.chars().count() > 500 {
        return Err("The preference text is too long (500 characters at most).".to_string());
    }
    st.memory
        .set_preference(&key, value, Some("Added in Memory settings by the user."))
        .map_err(|e| e.to_string())?;
    st.security.audit("user", "preference.saved", Some(&key), "ok", None);
    st.memory.preferences().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_preference(state: State<'_, Arc<AppState>>, key: String) -> Result<bool, String> {
    let st = state.inner();
    let deleted = st.memory.delete_preference(&key).map_err(|e| e.to_string())?;
    if deleted {
        st.security.audit("user", "preference.deleted", Some(&key), "ok", None);
    }
    Ok(deleted)
}

#[tauri::command]
pub fn export_memory(state: State<'_, Arc<AppState>>) -> Result<String, String> {
    let st = state.inner();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let path = st.paths.exports_dir.join(format!("nexus-memory-{stamp}.json"));
    st.memory.export_to_file(&path).map_err(|e| e.to_string())?;
    let shown = path.to_string_lossy().to_string();
    st.security.audit("user", "memory.exported", Some(&shown), "ok", None);
    Ok(shown)
}

#[tauri::command]
pub fn wipe_memory(state: State<'_, Arc<AppState>>) -> Result<DbStats, String> {
    let st = state.inner();
    st.memory.wipe_memory().map_err(|e| e.to_string())?;
    st.security.audit(
        "user",
        "memory.wiped",
        None,
        "ok",
        Some("Conversations, preferences and task history were deleted."),
    );
    st.memory.stats().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn wipe_all(state: State<'_, Arc<AppState>>) -> Result<DbStats, String> {
    let st = state.inner();
    st.memory.wipe_all().map_err(|e| e.to_string())?;
    // Put the app back into a clean, working default state.
    st.engine.set_provider(None);
    let _ = st.qwen.sync("offline", &st.paths.data_dir);
    st.set_provider_error(None);
    st.security.set_domain_restricted(false);
    for (key, display) in nexus_security::DEFAULT_APPS {
        let _ = st.db.add_app_allowlist(key, display, None);
    }
    let _ = st.db.set_setting("security.allowlist_seeded", "1");
    st.security.audit(
        "user",
        "memory.wipe_all",
        None,
        "ok",
        Some("All local NEXUS data was deleted and defaults were restored."),
    );
    st.events.emit(nexus_core::AgentEvent::Info {
        message: "All local NEXUS data was deleted. Settings are back to defaults.".to_string(),
    });
    st.memory.stats().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Browser and window controls
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn browser_status(state: State<'_, Arc<AppState>>) -> Result<BrowserStatus, String> {
    Ok(state.browser.status().await)
}

#[tauri::command]
pub async fn close_browser(state: State<'_, Arc<AppState>>) -> Result<BrowserStatus, String> {
    let st = state.inner().clone();
    if st.browser.status().await.active {
        st.browser.close().await.map_err(|e| e.to_string())?;
    }
    Ok(st.browser.status().await)
}

#[tauri::command]
pub fn window_minimize(window: tauri::WebviewWindow) -> Result<(), String> {
    window.minimize().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn window_toggle_maximize(window: tauri::WebviewWindow) -> Result<bool, String> {
    let maximized = window.is_maximized().map_err(|e| e.to_string())?;
    if maximized {
        window.unmaximize().map_err(|e| e.to_string())?;
    } else {
        window.maximize().map_err(|e| e.to_string())?;
    }
    Ok(!maximized)
}

#[tauri::command]
pub fn window_close(window: tauri::WebviewWindow) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

/// Position, size and maximized state of the normal window while it is the bar.
static BEFORE_BAR: Mutex<Option<(PhysicalPosition<i32>, PhysicalSize<u32>, bool)>> = Mutex::new(None);

/// Shrink the window to a bar that stays above the other apps (`height` in logical pixels), or
/// bring the normal window back.
#[tauri::command]
pub fn window_bar(window: tauri::WebviewWindow, height: Option<f64>, focus: bool) -> Result<(), String> {
    resize_to_bar(&window, height).map_err(|e| e.to_string())?;
    if focus {
        window.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn resize_to_bar(window: &tauri::WebviewWindow, height: Option<f64>) -> tauri::Result<()> {
    window.unminimize()?;
    let mut before = BEFORE_BAR.lock().unwrap_or_else(|e| e.into_inner());
    let Some(height) = height else {
        if let Some((position, size, maximized)) = before.take() {
            window.set_always_on_top(false)?;
            window.set_size(size)?;
            window.set_position(position)?;
            window.set_min_size(Some(LogicalSize::new(1040.0, 680.0)))?;
            if maximized {
                window.maximize()?;
            }
        }
        return Ok(());
    };
    let Some(monitor) = window.current_monitor()? else { return Ok(()) };
    let area = monitor.work_area();
    let size: PhysicalSize<u32> = LogicalSize::new(680.0, height).to_physical(monitor.scale_factor());
    let position = if before.is_none() {
        let maximized = window.is_maximized()?;
        if maximized {
            window.unmaximize()?;
        }
        *before = Some((window.outer_position()?, window.inner_size()?, maximized));
        window.set_min_size(None::<LogicalSize<f64>>)?;
        window.set_always_on_top(true)?;
        PhysicalPosition::new(
            area.position.x + (area.size.width as i32 - size.width as i32) / 2,
            area.position.y + area.size.height as i32 - size.height as i32 - 16,
        )
    } else {
        // Grow and shrink upwards from where the user put the bar.
        let now = window.outer_position()?;
        let bottom = now.y + window.inner_size()?.height as i32;
        PhysicalPosition::new(now.x, (bottom - size.height as i32).max(area.position.y))
    };
    window.set_size(size)?;
    window.set_position(position)
}

/// In bar mode the user works in another app: it gets the keyboard back before NEXUS acts.
fn leave_keyboard_to_other_app() {
    #[cfg(windows)]
    if BEFORE_BAR.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        crate::hotkey::focus_other_app();
    }
}

#[tauri::command]
pub fn open_data_folder(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    nexus_windows::files::open_folder(&state.paths.data_dir).map_err(|e| e.to_string())
}

/// Information shown on the Security page about what NEXUS may touch.
#[derive(Debug, Clone, Serialize)]
pub struct PolicyView {
    pub allowed_roots: Vec<String>,
    pub emergency: EmergencyView,
    pub domain: DomainPolicyView,
    pub tools: Vec<String>,
}

#[tauri::command]
pub fn get_policy(state: State<'_, Arc<AppState>>) -> PolicyView {
    let st = state.inner();
    PolicyView {
        allowed_roots: allowed_paths(st),
        emergency: emergency_view(st),
        domain: domain_policy(st),
        tools: st.engine.registry().names(),
    }
}
