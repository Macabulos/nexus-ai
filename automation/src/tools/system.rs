//! System and window tools: apps, windows, processes, clipboard, folders,
//! notifications, waiting and memory.

use super::{invalid, opt_str, opt_u64, req_str, schema, short, spec};
use async_trait::async_trait;
use nexus_core::{ConfirmRequest, Tool, ToolContext, ToolOutcome, ToolSpec};
use nexus_security::{normalize_app_key, Permission};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn launch_failure(message: impl Into<String>) -> ToolOutcome {
    ToolOutcome::failure(message, false)
}

fn comp(e: impl std::fmt::Display) -> ToolOutcome {
    ToolOutcome::failure(e.to_string(), true)
}

// ---------------------------------------------------------------------------
// launch_app
// ---------------------------------------------------------------------------

pub struct LaunchAppTool;

#[async_trait]
impl Tool for LaunchAppTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "launch_app",
            "Start an app from the user's allowlist (for example chrome, msedge, notepad, calculator, explorer, settings, vscode). Verifies that a window appears.",
            schema(
                json!({
                    "app": {"type": "string", "description": "App name or absolute .exe path, e.g. \"chrome\" or \"notepad\"."}
                }),
                &["app"],
            ),
        )
    }

    fn permission(&self) -> Permission {
        Permission::AppControl
    }

    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let raw = match req_str(&args, "app") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        if normalize_app_key(&raw).is_err() {
            return invalid(format!("The app name \"{raw}\" has characters that are not allowed."));
        }
        let target = match nexus_windows::resolve_app(&raw) {
            Ok(t) => t,
            Err(e) => return launch_failure(format!("{e}")),
        };
        if !ctx.security.is_app_allowed(&target.key) {
            return launch_failure(format!(
                "\"{}\" is not on the app allowlist. Add it in Security > App allowlist first.",
                target.display_name
            ));
        }
        let launch_args = target.args.clone();
        if let Err(e) = ctx.security.validate_launch(&target.executable, &launch_args) {
            return launch_failure(format!("NEXUS blocked this launch: {e}"));
        }
        let pid = match nexus_windows::launch_process(&target.executable, &launch_args) {
            Ok(pid) => pid,
            Err(e) => return comp(format!("Could not start {}: {e}", target.display_name)),
        };

        // Verify: wait for a window of the process or with the app name.
        let exe_name = target
            .executable
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        let display_lower = target.display_name.to_lowercase();
        let started = Instant::now();
        let mut found = None;
        // Linux cannot list windows yet, so there is nothing to wait for there.
        while cfg!(windows) && started.elapsed() < Duration::from_secs(6) {
            if let Some(win) = nexus_computer::list_windows().into_iter().find(|w| {
                let proc_match = !exe_name.is_empty() && w.process_name.to_lowercase() == exe_name;
                let title_match = w.title.to_lowercase().contains(&display_lower)
                    || (target.key == "settings" && w.title.to_lowercase().contains("settings"));
                proc_match || title_match
            }) {
                found = Some(win);
                break;
            }
            if let Some(stop) = super::cancelled(ctx) {
                return stop;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }

        match found {
            Some(win) => ToolOutcome::verified(format!(
                "Opened {} (PID {pid}). Window: \"{}\".",
                target.display_name, win.title
            ))
            .with_data(json!({"pid": pid, "app": target.key, "window": win.title})),
            None if !cfg!(windows) => ToolOutcome::success(format!(
                "Started {} (PID {pid}). Window checks are not available on Linux, so it is not verified.",
                target.display_name
            ))
            .with_data(json!({"pid": pid, "app": target.key, "window": null})),
            None => ToolOutcome::success(format!(
                "Started {} (PID {pid}), but no window appeared within 6 seconds.",
                target.display_name
            ))
            .with_data(json!({"pid": pid, "app": target.key, "window": null})),
        }
    }
}

// ---------------------------------------------------------------------------
// list_windows
// ---------------------------------------------------------------------------

pub struct ListWindowsTool;

#[async_trait]
impl Tool for ListWindowsTool {
    fn spec(&self) -> ToolSpec {
        spec("list_windows", "List the open windows that have a title.", schema(json!({}), &[]))
    }
    fn permission(&self) -> Permission {
        Permission::SystemInfo
    }
    async fn execute(&self, _args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let windows = nexus_computer::list_windows();
        if windows.is_empty() {
            return ToolOutcome::verified("No open windows with a title were found.").with_data(json!({"windows": []}));
        }
        let names: Vec<String> = windows
            .iter()
            .take(10)
            .map(|w| {
                format!(
                    "\"{}\" ({}{})",
                    short(&w.title, 60),
                    if w.process_name.is_empty() { "unknown app" } else { &w.process_name },
                    if w.minimized { ", minimized" } else { "" }
                )
            })
            .collect();
        let summary = if windows.len() > 10 {
            format!("{} open windows, including: {}.", windows.len(), names.join("; "))
        } else {
            format!("{} open window(s): {}.", windows.len(), names.join("; "))
        };
        ToolOutcome::verified(summary).with_data(json!({"windows": windows}))
    }
}

// ---------------------------------------------------------------------------
// focus_window
// ---------------------------------------------------------------------------

pub struct FocusWindowTool;

#[async_trait]
impl Tool for FocusWindowTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "focus_window",
            "Bring an open window to the front. `title` is part of the window title or the app name (e.g. \"Notepad\"). Verifies the window is in front.",
            schema(json!({"title": {"type": "string"}}), &["title"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::AppControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let title = match req_str(&args, "title") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let Some(win) = nexus_computer::find_window(&title) else {
            return ToolOutcome::failure(format!("No open window matches \"{title}\"."), true);
        };
        if win.is_foreground {
            return ToolOutcome::verified(format!("The window \"{}\" is already in front.", win.title))
                .with_data(json!({"window": win}));
        }
        let hwnd = win.hwnd;
        let result = tokio::task::spawn_blocking(move || nexus_computer::focus_window(hwnd)).await;
        if let Some(stop) = super::cancelled(ctx) {
            return stop;
        }
        match result {
            Ok(Ok(info)) => ToolOutcome::verified(format!(
                "Focused \"{}\" ({}).",
                short(&info.title, 70),
                if info.process_name.is_empty() { "unknown app" } else { &info.process_name }
            ))
            .with_data(json!({"window": info})),
            Ok(Err(e)) => ToolOutcome::failure(e.to_string(), true),
            Err(e) => comp(e),
        }
    }
}

// ---------------------------------------------------------------------------
// window_action
// ---------------------------------------------------------------------------

pub struct WindowActionTool;

const CLOSE_CONFIRM_DETAIL: &str =
    "NEXUS will send a close request to this window. Unsaved work may be lost. This needs your confirmation every time.";

#[async_trait]
impl Tool for WindowActionTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "window_action",
            "Minimize, maximize, restore or close an open window. Closing always asks the user first.",
            schema(
                json!({
                    "title": {"type": "string", "description": "Part of the window title or the app name."},
                    "action": {"type": "string", "enum": ["minimize", "maximize", "restore", "close"]}
                }),
                &["title", "action"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::AppControl
    }
    fn confirm(&self, args: &Value) -> Option<ConfirmRequest> {
        let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
        if action == "close" {
            let title = args.get("title").and_then(|v| v.as_str()).unwrap_or("window");
            Some(ConfirmRequest {
                title: format!("Close the \"{}\" window?", short(title, 60)),
                detail: format!("NEXUS will close the window that matches \"{}\". {CLOSE_CONFIRM_DETAIL}", short(title, 60)),
            })
        } else {
            None
        }
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let title = match req_str(&args, "title") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let action_raw = match req_str(&args, "action") {
            Ok(v) => v.to_lowercase(),
            Err(e) => return invalid(e),
        };
        let action = match action_raw.as_str() {
            "minimize" => nexus_computer::WindowAction::Minimize,
            "maximize" => nexus_computer::WindowAction::Maximize,
            "restore" => nexus_computer::WindowAction::Restore,
            "close" => nexus_computer::WindowAction::Close,
            other => return invalid(format!("Unknown window action \"{other}\". Use minimize, maximize, restore or close.")),
        };
        let Some(win) = nexus_computer::find_window(&title) else {
            return ToolOutcome::failure(format!("No open window matches \"{title}\"."), true);
        };
        let hwnd = win.hwnd;
        let win_title = win.title.clone();
        if let Err(e) = nexus_computer::window_action(hwnd, action) {
            return ToolOutcome::failure(e.to_string(), true);
        }
        let started = Instant::now();
        match action {
            nexus_computer::WindowAction::Close => {
                while started.elapsed() < Duration::from_secs(4) {
                    if let Some(stop) = super::cancelled(ctx) {
                        return stop;
                    }
                    if !nexus_computer::list_windows().iter().any(|w| w.hwnd == hwnd) {
                        return ToolOutcome::verified(format!("Closed \"{}\".", short(&win_title, 70)))
                            .with_data(json!({"window": win_title}));
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                ToolOutcome::failure(
                    format!(
                        "\"{}\" is still open. The app may be asking to save changes.",
                        short(&win_title, 70)
                    ),
                    false,
                )
            }
            nexus_computer::WindowAction::Minimize => {
                tokio::time::sleep(Duration::from_millis(350)).await;
                let now = nexus_computer::list_windows().into_iter().find(|w| w.hwnd == hwnd);
                match now {
                    Some(w) if w.minimized || w.is_foreground == false => ToolOutcome::verified(format!(
                        "Minimized \"{}\".",
                        short(&win_title, 70)
                    ))
                    .with_data(json!({"window": win_title})),
                    _ => ToolOutcome::success(format!("Sent the minimize command to \"{}\".", short(&win_title, 70)))
                        .with_data(json!({"window": win_title})),
                }
            }
            nexus_computer::WindowAction::Maximize | nexus_computer::WindowAction::Restore => {
                tokio::time::sleep(Duration::from_millis(350)).await;
                let now = nexus_computer::list_windows().into_iter().find(|w| w.hwnd == hwnd);
                match now {
                    Some(w) if !w.minimized => ToolOutcome::verified(format!(
                        "{} \"{}\" ({}x{}).",
                        if matches!(action, nexus_computer::WindowAction::Maximize) { "Maximized" } else { "Restored" },
                        short(&win_title, 70),
                        w.width,
                        w.height
                    ))
                    .with_data(json!({"window": w})),
                    _ => ToolOutcome::success(format!(
                        "Sent the {} command to \"{}\".",
                        if matches!(action, nexus_computer::WindowAction::Maximize) { "maximize" } else { "restore" },
                        short(&win_title, 70)
                    )),
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// list_processes
// ---------------------------------------------------------------------------

pub struct ListProcessesTool;

#[async_trait]
impl Tool for ListProcessesTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "list_processes",
            "List running processes, optionally filtered by a name part.",
            schema(json!({"filter": {"type": "string"}}), &[]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::SystemInfo
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let filter = opt_str(&args, "filter").map(|s| s.to_lowercase());
        let mut list = match nexus_windows::list_processes() {
            Ok(l) => l,
            Err(e) => return comp(format!("Could not list processes: {e}")),
        };
        if let Some(f) = &filter {
            list.retain(|p| p.name.to_lowercase().contains(f));
        }
        let total = list.len();
        let mut names: Vec<String> = list.iter().map(|p| format!("{} ({})", p.name, p.pid)).collect();
        names.sort();
        names.dedup_by(|a, b| a.split(" (").next() == b.split(" (").next());
        let shown: Vec<String> = names.iter().take(12).cloned().collect();
        let summary = format!(
            "{total} process(es){}{}",
            filter.as_ref().map(|f| format!(" matching \"{f}\"")).unwrap_or_default(),
            if shown.is_empty() {
                String::new()
            } else if names.len() > shown.len() {
                format!(", including {} and {} more.", shown.join(", "), names.len() - shown.len())
            } else {
                format!(": {}.", shown.join(", "))
            }
        );
        list.truncate(150);
        ToolOutcome::verified(summary).with_data(json!({"processes": list, "total": total}))
    }
}

// ---------------------------------------------------------------------------
// system_info
// ---------------------------------------------------------------------------

pub struct SystemInfoTool;

#[async_trait]
impl Tool for SystemInfoTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "system_info",
            "Read system details: Windows version, memory, CPU count, screens, local time and uptime.",
            schema(json!({}), &[]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::SystemInfo
    }
    async fn execute(&self, _args: Value, _ctx: &ToolContext) -> ToolOutcome {
        match nexus_windows::system_info() {
            Ok(info) => {
                let summary = format!(
                    "{} {} (build {}), {} logical CPUs, {} MB RAM ({} MB free), {} monitor(s), screen {}x{} at ({},{}), local time {}, uptime {} h {} min, user {} on {}.",
                    info.os_name,
                    info.os_version,
                    info.os_build,
                    info.cpu_count,
                    info.total_memory_mb,
                    info.free_memory_mb,
                    info.monitor_count,
                    info.virtual_screen.width,
                    info.virtual_screen.height,
                    info.virtual_screen.x,
                    info.virtual_screen.y,
                    info.local_time,
                    info.uptime_secs / 3600,
                    (info.uptime_secs % 3600) / 60,
                    info.user_name,
                    info.computer_name
                );
                ToolOutcome::verified(summary).with_data(json!(info))
            }
            Err(e) => comp(format!("Could not read system info: {e}")),
        }
    }
}

// ---------------------------------------------------------------------------
// clipboard
// ---------------------------------------------------------------------------

pub struct ClipboardTool;

#[async_trait]
impl Tool for ClipboardTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "clipboard",
            "Copy text to the clipboard or read the clipboard text. Use action \"write\" with text, or action \"read\".",
            schema(
                json!({
                    "action": {"type": "string", "enum": ["read", "write"]},
                    "text": {"type": "string", "description": "Text to copy (for action \"write\")."}
                }),
                &["action"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::Clipboard
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let action = match req_str(&args, "action") {
            Ok(v) => v.to_lowercase(),
            Err(e) => return invalid(e),
        };
        match action.as_str() {
            "write" => {
                let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if text.len() > 200_000 {
                    return invalid("The text is too long for the clipboard (200000 characters at most).");
                }
                let expected = text.clone();
                let res = tokio::task::spawn_blocking(move || -> Result<String, String> {
                    nexus_computer::set_clipboard(&expected).map_err(|e| e.to_string())?;
                    nexus_computer::read_clipboard().map_err(|e| e.to_string())
                })
                .await;
                match res {
                    Ok(Ok(read_back)) if read_back == text => ToolOutcome::verified(format!(
                        "Copied {} characters to the clipboard.",
                        text.chars().count()
                    ))
                    .with_data(json!({"characters": text.chars().count()})),
                    Ok(Ok(_)) => ToolOutcome::failure("The clipboard did not keep the text.", true),
                    Ok(Err(e)) => ToolOutcome::failure(e, true),
                    Err(e) => comp(e),
                }
            }
            "read" => {
                let res = tokio::task::spawn_blocking(nexus_computer::read_clipboard).await;
                match res {
                    Ok(Ok(text)) if text.trim().is_empty() => {
                        ToolOutcome::verified("The clipboard has no text.").with_data(json!({"text": ""}))
                    }
                    Ok(Ok(text)) => ToolOutcome::verified(format!(
                        "The clipboard contains: \"{}\"",
                        short(&text.replace(['\r', '\n'], " "), 800)
                    ))
                    .with_data(json!({"text": text})),
                    Ok(Err(e)) => ToolOutcome::failure(e.to_string(), true),
                    Err(e) => comp(e),
                }
            }
            other => invalid(format!("Unknown clipboard action \"{other}\". Use \"read\" or \"write\".")),
        }
    }
}

// ---------------------------------------------------------------------------
// open_folder
// ---------------------------------------------------------------------------

pub struct OpenFolderTool;

#[async_trait]
impl Tool for OpenFolderTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "open_folder",
            "Open a folder in File Explorer. Paths may use {desktop}, {documents}, {downloads}, {home} or {workspace}.",
            schema(json!({"path": {"type": "string"}}), &["path"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::AppControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let raw = match req_str(&args, "path") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let target = match ctx.security.validate_read(&raw) {
            Ok(p) => p,
            Err(e) => return launch_failure(e),
        };
        let folder = if target.is_dir() {
            target.clone()
        } else {
            target.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| target.clone())
        };
        let folder_name = folder
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        if let Err(e) = nexus_windows::files::open_folder(&folder) {
            return comp(format!("Could not open the folder: {e}"));
        }
        let started = Instant::now();
        let mut opened = false;
        while started.elapsed() < Duration::from_secs(4) {
            if nexus_computer::list_windows().iter().any(|w| {
                let is_explorer = w.process_name.eq_ignore_ascii_case("explorer.exe");
                let title = w.title.to_lowercase();
                is_explorer && (title.contains(&folder_name) || w.is_foreground)
            }) {
                opened = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let summary = format!("Opened the folder {} in File Explorer.", folder.display());
        if opened {
            ToolOutcome::verified(summary).with_data(json!({"path": folder.to_string_lossy()}))
        } else {
            ToolOutcome::success(summary).with_data(json!({"path": folder.to_string_lossy()}))
        }
    }
}

// ---------------------------------------------------------------------------
// open_url
// ---------------------------------------------------------------------------

pub struct OpenUrlTool;

#[async_trait]
impl Tool for OpenUrlTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "open_url",
            "Open a website in the user's default browser (not the NEXUS browser).",
            schema(json!({"url": {"type": "string"}}), &["url"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::AppControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let raw = match req_str(&args, "url") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let url = match ctx.security.check_url(&raw) {
            Ok(u) => u,
            Err(e) => return launch_failure(e),
        };
        match nexus_windows::files::open_with_default(&url) {
            Ok(()) => ToolOutcome::success(format!(
                "Asked Windows to open {url} in your default browser."
            ))
            .with_data(json!({"url": url})),
            Err(e) => comp(format!("Could not open the link: {e}")),
        }
    }
}

// ---------------------------------------------------------------------------
// notify
// ---------------------------------------------------------------------------

pub struct NotifyTool;

#[async_trait]
impl Tool for NotifyTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "notify",
            "Show a Windows notification with a title and a short message.",
            schema(
                json!({"title": {"type": "string"}, "body": {"type": "string"}}),
                &["title", "body"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::Notifications
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let title = match req_str(&args, "title") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let body = match req_str(&args, "body") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let res = tokio::task::spawn_blocking(move || nexus_windows::notify(&title, &body)).await;
        match res {
            Ok(Ok(())) => ToolOutcome::verified("Showed the notification."),
            Ok(Err(e)) => ToolOutcome::failure(e.to_string(), false),
            Err(e) => comp(e),
        }
    }
}

// ---------------------------------------------------------------------------
// wait
// ---------------------------------------------------------------------------

pub struct WaitTool;

#[async_trait]
impl Tool for WaitTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "wait",
            "Wait for a number of seconds (0.1 to 120). Useful between steps that need time.",
            schema(json!({"seconds": {"type": "number"}}), &["seconds"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::SystemInfo
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let seconds = super::opt_f64(&args, "seconds", 1.0, 0.1, 120.0);
        tokio::select! {
            _ = async {
                // Stop promptly on either the cancel token or an emergency stop.
                while !ctx.is_cancelled() {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            } => ToolOutcome::failure("Stopped before the step finished.", false),
            _ = tokio::time::sleep(Duration::from_secs_f64(seconds)) => {
                let shown = if seconds.fract() == 0.0 { format!("{}", seconds as u64) } else { format!("{seconds:.1}") };
                ToolOutcome::verified(format!("Waited {shown} second(s)."))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// remember / recall
// ---------------------------------------------------------------------------

pub struct RememberTool;

#[async_trait]
impl Tool for RememberTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "remember",
            "Save a preference or note the user asked NEXUS to remember. The user confirms every save.",
            schema(json!({"text": {"type": "string"}}), &["text"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::MemoryWrite
    }
    fn confirm(&self, args: &Value) -> Option<ConfirmRequest> {
        let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
        Some(ConfirmRequest {
            title: "Save this preference?".to_string(),
            detail: format!("NEXUS will remember: \"{}\"", short(text, 200)),
        })
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let text = match req_str(&args, "text") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        if text.chars().count() > 500 {
            return invalid("The note is too long (500 characters at most).");
        }
        match ctx.memory.remember(&text) {
            Ok(pref) => ToolOutcome::verified(format!("Saved. NEXUS will remember: \"{}\"", short(&pref.value, 120)))
                .with_data(json!({"key": pref.key, "value": pref.value})),
            Err(e) => comp(format!("Could not save the note: {e}")),
        }
    }
}

pub struct RecallTool;

#[async_trait]
impl Tool for RecallTool {
    fn spec(&self) -> ToolSpec {
        spec("recall", "List the preferences and notes the user approved.", schema(json!({}), &[]))
    }
    fn permission(&self) -> Permission {
        Permission::MemoryWrite
    }
    async fn execute(&self, _args: Value, ctx: &ToolContext) -> ToolOutcome {
        match ctx.memory.preferences() {
            Ok(prefs) if prefs.is_empty() => {
                ToolOutcome::verified("No saved preferences yet.").with_data(json!({"preferences": []}))
            }
            Ok(prefs) => {
                let lines: Vec<String> = prefs
                    .iter()
                    .take(12)
                    .map(|p| format!("- {} ({})", short(&p.value, 120), p.key))
                    .collect();
                ToolOutcome::verified(format!("{} saved preference(s):\n{}", prefs.len(), lines.join("\n")))
                    .with_data(json!({"preferences": prefs}))
            }
            Err(e) => comp(format!("Could not read saved preferences: {e}")),
        }
    }
}

/// Used by the UI to show the allowlist key for an app name (same logic as launch).
pub fn resolve_allowlist_key(name: &str) -> Option<(String, String, Option<String>)> {
    nexus_windows::resolve_app(name)
        .ok()
        .map(|t| (t.key, t.display_name, Some(t.executable.to_string_lossy().to_string())))
}

#[allow(dead_code)]
fn _unused(args: &Value) -> bool {
    opt_u64(args, "x", 0, 0, 1) == 99
}
