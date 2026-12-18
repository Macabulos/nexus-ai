//! Resolve friendly app names ("chrome", "notepad", "settings") to installed
//! executables. Resolution checks the registry "App Paths" keys and the
//! standard install folders.

use crate::{WinError, WinResult};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AppTarget {
    /// Allowlist key, for example "chrome".
    pub key: String,
    pub display_name: String,
    pub executable: PathBuf,
    pub args: Vec<String>,
}

/// Known app keys and their display names.
const KNOWN_APPS: &[(&str, &str)] = &[
    ("chrome", "Google Chrome"),
    ("msedge", "Microsoft Edge"),
    ("firefox", "Mozilla Firefox"),
    ("brave", "Brave"),
    ("notepad", "Notepad"),
    ("calculator", "Calculator"),
    ("mspaint", "Paint"),
    ("explorer", "File Explorer"),
    ("settings", "Settings"),
    ("vscode", "Visual Studio Code"),
    ("winword", "Microsoft Word"),
    ("excel", "Microsoft Excel"),
    ("powerpnt", "Microsoft PowerPoint"),
    ("outlook", "Microsoft Outlook"),
    ("wordpad", "WordPad"),
    ("snippingtool", "Snipping Tool"),
];

fn canonical_key(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    let collapsed = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    match collapsed.as_str() {
        "google chrome" | "google-chrome" | "googlechrome" => "chrome",
        "edge" | "microsoft edge" | "msedge" => "msedge",
        "mozilla firefox" | "mozilla-firefox" => "firefox",
        "brave browser" => "brave",
        "note pad" => "notepad",
        "calc" => "calculator",
        "paint" | "microsoft paint" => "mspaint",
        "file explorer" | "files" | "windows explorer" => "explorer",
        "windows settings" => "settings",
        "vs code" | "vs-code" | "visual studio code" | "code" => "vscode",
        "word" | "microsoft word" => "winword",
        "microsoft excel" => "excel",
        "powerpoint" | "microsoft powerpoint" => "powerpnt",
        "microsoft outlook" => "outlook",
        "snipping tool" | "snip" => "snippingtool",
        other => other,
    }
    .to_string()
}

/// True when `name` maps to a built-in app key.
pub fn is_known_app(name: &str) -> bool {
    let key = canonical_key(name);
    KNOWN_APPS.iter().any(|(k, _)| *k == key)
}

fn display_for(key: &str) -> String {
    KNOWN_APPS
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, d)| d.to_string())
        .unwrap_or_else(|| key.to_string())
}

#[cfg(windows)]
fn env_path(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(fallback))
}

/// Read the default value of a registry "App Paths" key, if present.
#[cfg(windows)]
fn app_paths_registry(exe_name: &str) -> Option<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;
    let subkeys = [
        format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe_name}"),
        format!(r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths\{exe_name}"),
    ];
    for root in [RegKey::predef(HKEY_CURRENT_USER), RegKey::predef(HKEY_LOCAL_MACHINE)] {
        for sub in &subkeys {
            if let Ok(key) = root.open_subkey(sub) {
                if let Ok(value) = key.get_value::<String, _>("") {
                    let path = PathBuf::from(value.trim().trim_matches('"'));
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
    }
    None
}

/// Linux: program names to look for on `PATH` for each app key.
#[cfg(not(windows))]
fn linux_program_names(key: &str) -> Vec<String> {
    let names: &[&str] = match key {
        "chrome" => &["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"],
        "msedge" => &["microsoft-edge", "microsoft-edge-stable"],
        "firefox" => &["firefox"],
        "brave" => &["brave-browser", "brave"],
        "notepad" => &["gnome-text-editor", "gedit", "kate", "mousepad", "xed"],
        "calculator" => &["gnome-calculator", "kcalc", "galculator"],
        "mspaint" => &["kolourpaint", "pinta"],
        "explorer" => &["nautilus", "dolphin", "thunar", "nemo"],
        "vscode" => &["code"],
        "snippingtool" => &["gnome-screenshot", "flameshot", "spectacle"],
        "settings" | "winword" | "excel" | "powerpnt" | "outlook" | "wordpad" => &[],
        // Unknown name: look it up on PATH as typed (plain program names only).
        other if !other.is_empty() && other.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+')) => {
            return vec![other.to_string()]
        }
        _ => &[],
    };
    names.iter().map(|n| n.to_string()).collect()
}

/// First executable file called `name` on `PATH`.
#[cfg(not(windows))]
fn find_in_path(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|p| p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false))
}

#[cfg(not(windows))]
fn candidate_paths(key: &str) -> Vec<PathBuf> {
    linux_program_names(key).iter().filter_map(|n| find_in_path(n)).collect()
}

#[cfg(windows)]
fn candidate_paths(key: &str) -> Vec<PathBuf> {
    let pf = env_path("ProgramFiles", r"C:\Program Files");
    let pf86 = env_path("ProgramFiles(x86)", r"C:\Program Files (x86)");
    let local = env_path("LOCALAPPDATA", r"C:\Users\Public\AppData\Local");
    let windir = env_path("WINDIR", r"C:\Windows");
    let office = [
        pf.join(r"Microsoft Office\root\Office16"),
        pf86.join(r"Microsoft Office\root\Office16"),
        pf.join(r"Microsoft Office\Office16"),
    ];
    let mut out: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| out.push(p);
    match key {
        "chrome" => {
            if let Some(p) = app_paths_registry("chrome.exe") {
                add(p);
            }
            add(pf.join(r"Google\Chrome\Application\chrome.exe"));
            add(pf86.join(r"Google\Chrome\Application\chrome.exe"));
            add(local.join(r"Google\Chrome\Application\chrome.exe"));
        }
        "msedge" => {
            if let Some(p) = app_paths_registry("msedge.exe") {
                add(p);
            }
            add(pf86.join(r"Microsoft\Edge\Application\msedge.exe"));
            add(pf.join(r"Microsoft\Edge\Application\msedge.exe"));
        }
        "firefox" => {
            if let Some(p) = app_paths_registry("firefox.exe") {
                add(p);
            }
            add(pf.join(r"Mozilla Firefox\firefox.exe"));
            add(pf86.join(r"Mozilla Firefox\firefox.exe"));
        }
        "brave" => {
            if let Some(p) = app_paths_registry("brave.exe") {
                add(p);
            }
            add(pf.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
            add(pf86.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
            add(local.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
        }
        "notepad" => {
            if let Some(p) = app_paths_registry("notepad.exe") {
                add(p);
            }
            add(windir.join(r"System32\notepad.exe"));
            add(windir.join("notepad.exe"));
        }
        "calculator" => {
            if let Some(p) = app_paths_registry("calc.exe") {
                add(p);
            }
            add(windir.join(r"System32\calc.exe"));
        }
        "mspaint" => {
            if let Some(p) = app_paths_registry("mspaint.exe") {
                add(p);
            }
            add(windir.join(r"System32\mspaint.exe"));
        }
        "explorer" => {
            add(windir.join("explorer.exe"));
        }
        "vscode" => {
            if let Some(p) = app_paths_registry("code.exe") {
                add(p);
            }
            add(local.join(r"Programs\Microsoft VS Code\Code.exe"));
            add(pf.join(r"Microsoft VS Code\Code.exe"));
        }
        "winword" => {
            if let Some(p) = app_paths_registry("winword.exe") {
                add(p);
            }
            for dir in &office {
                add(dir.join("WINWORD.EXE"));
            }
        }
        "excel" => {
            if let Some(p) = app_paths_registry("excel.exe") {
                add(p);
            }
            for dir in &office {
                add(dir.join("EXCEL.EXE"));
            }
        }
        "powerpnt" => {
            if let Some(p) = app_paths_registry("powerpnt.exe") {
                add(p);
            }
            for dir in &office {
                add(dir.join("POWERPNT.EXE"));
            }
        }
        "outlook" => {
            if let Some(p) = app_paths_registry("outlook.exe") {
                add(p);
            }
            for dir in &office {
                add(dir.join("OUTLOOK.EXE"));
            }
        }
        "wordpad" => {
            add(pf.join(r"Windows NT\Accessories\wordpad.exe"));
            add(pf86.join(r"Windows NT\Accessories\wordpad.exe"));
        }
        "snippingtool" => {
            if let Some(p) = app_paths_registry("SnippingTool.exe") {
                add(p);
            }
            add(windir.join(r"System32\SnippingTool.exe"));
        }
        other => {
            // Unknown name: try the registry with "<name>.exe".
            if let Some(p) = app_paths_registry(&format!("{other}.exe")) {
                add(p);
            }
        }
    }
    out
}

fn resolve_known(key: &str) -> WinResult<Option<AppTarget>> {
    let display = display_for(key);
    if key == "settings" {
        #[cfg(windows)]
        let exe = env_path("WINDIR", r"C:\Windows").join("explorer.exe");
        #[cfg(not(windows))]
        let exe = PathBuf::new(); // no "Settings" shortcut on Linux
        if exe.is_file() {
            return Ok(Some(AppTarget {
                key: key.to_string(),
                display_name: display,
                executable: exe,
                args: vec!["ms-settings:".to_string()],
            }));
        }
        return Ok(None);
    }
    for candidate in candidate_paths(key) {
        if candidate.is_file() {
            return Ok(Some(AppTarget {
                key: key.to_string(),
                display_name: display,
                executable: candidate,
                args: Vec::new(),
            }));
        }
    }
    Ok(None)
}

/// Resolve an app name or an absolute `.exe` path.
pub fn resolve_app(name: &str) -> WinResult<AppTarget> {
    let raw = name.trim().trim_matches('"');
    if raw.is_empty() {
        return Err(WinError::NotFound("The app name is empty.".to_string()));
    }
    let lower = raw.to_lowercase();
    let looks_like_path = raw.contains('/') || raw.contains('\\') || Path::new(raw).is_absolute();
    if looks_like_path {
        let path = PathBuf::from(raw);
        if !path.is_file() {
            return Err(WinError::NotFound(format!("The program \"{raw}\" does not exist.")));
        }
        #[cfg(windows)]
        if path.extension().and_then(|e| e.to_str()).map(|e| !e.eq_ignore_ascii_case("exe")).unwrap_or(true) {
            return Err(WinError::NotAllowed(format!("\"{raw}\" is not an .exe program.")));
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            if path.metadata().map(|m| m.permissions().mode() & 0o111 == 0).unwrap_or(true) {
                return Err(WinError::NotAllowed(format!("\"{raw}\" is not an executable program.")));
            }
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("app")
            .to_string();
        let key = if is_known_app(&stem) {
            canonical_key(&stem)
        } else {
            crate_key(&stem)
        };
        return Ok(AppTarget {
            key,
            display_name: stem,
            executable: path,
            args: Vec::new(),
        });
    }
    // "notepad.exe" is accepted as the app "notepad".
    let name_without_exe = lower.strip_suffix(".exe").unwrap_or(&lower);
    if is_known_app(name_without_exe) {
        let key = canonical_key(name_without_exe);
        return resolve_known(&key)?.ok_or_else(|| {
            WinError::NotFound(format!(
                "NEXUS could not find {} on this PC. Is it installed?",
                display_for(&key)
            ))
        });
    }
    let key = canonical_key(raw);
    if let Some(target) = resolve_known(&key)? {
        return Ok(target);
    }
    if candidate_paths(&key).is_empty() {
        return Err(WinError::NotFound(format!(
            "NEXUS does not know the app \"{raw}\". Add its .exe path to the app allowlist first."
        )));
    }
    Err(WinError::NotFound(format!(
        "NEXUS could not find the app \"{raw}\" on this PC."
    )))
}

/// Normalize an app key the same way `nexus-security` does.
fn crate_key(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '+') { c } else { ' ' })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Find an installed browser executable for the browser automation module.
/// `kind` is "chrome", "msedge", "firefox" or "brave".
pub fn browser_executable(kind: &str) -> WinResult<PathBuf> {
    let key = canonical_key(kind);
    resolve_known(&key)?
        .map(|t| t.executable)
        .ok_or_else(|| WinError::NotFound(format!("{} is not installed on this PC.", display_for(&key))))
}
