//! File access policy.
//!
//! NEXUS reads only inside the user's Desktop, Documents, Downloads, Pictures,
//! Videos, Music and its own workspace. It writes and deletes only inside the
//! workspace, Desktop, Documents and Downloads. It never writes executable
//! file types, and it never touches the Windows folder, Program Files,
//! ProgramData or its own app-data folder outside the workspace.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Folders that bound what NEXUS can read and write.
#[derive(Debug, Clone)]
pub struct PathRoots {
    pub home: PathBuf,
    pub desktop: PathBuf,
    pub documents: PathBuf,
    pub downloads: PathBuf,
    pub app_data: PathBuf,
    pub workspace: PathBuf,
}

fn known_folder(home: &Path, fallback: &str) -> PathBuf {
    let candidate = home.join(fallback);
    if candidate.exists() {
        candidate
    } else {
        // OneDrive often moves known folders. Fall back to the classic name;
        // the folder is created on first write if the parent allows it.
        candidate
    }
}

impl PathRoots {
    /// Build the roots for the current Windows user. `app_data` is the folder
    /// NEXUS owns (for example `%LOCALAPPDATA%\NEXUS AI`).
    pub fn for_current_user(app_data: &Path) -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "C:\\Users\\Public" } else { "/tmp" }));
        Self {
            desktop: known_folder(&home, "Desktop"),
            documents: known_folder(&home, "Documents"),
            downloads: known_folder(&home, "Downloads"),
            workspace: app_data.join("workspace"),
            app_data: app_data.to_path_buf(),
            home,
        }
    }

    /// Folders where NEXUS may create or change files.
    pub fn write_roots(&self) -> Vec<PathBuf> {
        vec![
            self.workspace.clone(),
            self.desktop.clone(),
            self.documents.clone(),
            self.downloads.clone(),
        ]
    }

    /// Folders where NEXUS may read files.
    pub fn read_roots(&self) -> Vec<PathBuf> {
        let mut roots = self.write_roots();
        for name in ["Pictures", "Videos", "Music"] {
            roots.push(self.home.join(name));
        }
        roots
    }
}

/// Expand `{desktop}`, `{documents}`, `{downloads}`, `{home}`, `{workspace}`
/// and a leading `~` in a user or planner supplied path.
pub fn expand_tokens(input: &str, roots: &PathRoots) -> PathBuf {
    let trimmed = input.trim().trim_matches('"');
    let lower = trimmed.to_lowercase();
    let tokens: [(&str, &Path); 5] = [
        ("{desktop}", &roots.desktop),
        ("{documents}", &roots.documents),
        ("{downloads}", &roots.downloads),
        ("{home}", &roots.home),
        ("{workspace}", &roots.workspace),
    ];
    for (token, path) in tokens {
        if let Some(rest) = lower.strip_prefix(token) {
            let tail = &trimmed[trimmed.len() - rest.len()..];
            let tail = tail.trim_start_matches(['/', '\\']);
            return if tail.is_empty() {
                path.to_path_buf()
            } else {
                path.join(tail)
            };
        }
    }
    if lower == "~" {
        return roots.home.clone();
    }
    if let Some(rest) = lower.strip_prefix("~/").or_else(|| lower.strip_prefix("~\\")) {
        let tail = &trimmed[trimmed.len() - rest.len()..];
        return roots.home.join(tail);
    }
    PathBuf::from(trimmed)
}

/// Executable file types NEXUS refuses to create or change.
pub const BLOCKED_WRITE_EXTENSIONS: &[&str] = &[
    "exe", "bat", "cmd", "com", "scr", "pif", "msi", "msp", "dll", "sys", "cpl", "lnk", "reg", "vbs",
    "vbe", "wsf", "wsh", "hta", "ps1", "psd1", "psm1", "jar", "js", "jse", "gadget", "appref-ms",
    "application", "msc", "inf", "url",
];

fn prepare(raw: &str, roots: &PathRoots) -> Result<PathBuf, String> {
    if raw.trim().is_empty() {
        return Err("The path is empty.".to_string());
    }
    if raw.contains('\0') {
        return Err("The path contains an invalid character.".to_string());
    }
    let expanded = expand_tokens(raw, roots);
    let mut out = PathBuf::new();
    for comp in expanded.components() {
        match comp {
            Component::ParentDir => return Err("Paths with '..' are not allowed.".to_string()),
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        return Err("The path is empty.".to_string());
    }
    // Relative paths are resolved inside the NEXUS workspace.
    if !out.is_absolute() {
        out = roots.workspace.join(out);
    }
    Ok(out)
}

fn canon(path: &Path) -> Option<PathBuf> {
    dunce::canonicalize(path).ok()
}

fn protected_roots(roots: &PathRoots) -> Vec<PathBuf> {
    let mut out = Vec::new();
    // Linux system folders (they do not exist on Windows, so canonicalizing them is skipped there).
    #[cfg(not(windows))]
    for dir in [
        "/etc", "/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/boot", "/sys", "/proc", "/dev", "/var",
        "/opt", "/root", "/run", "/snap", "/srv",
    ] {
        if let Some(c) = canon(Path::new(dir)) {
            out.push(c);
        }
    }
    #[cfg(windows)]
    for (var, fallback) in [
        ("WINDIR", "C:\\Windows"),
        ("ProgramFiles", "C:\\Program Files"),
        ("ProgramFiles(x86)", "C:\\Program Files (x86)"),
        ("ProgramData", "C:\\ProgramData"),
    ] {
        let p = std::env::var_os(var)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(fallback));
        if let Some(c) = canon(&p) {
            out.push(c);
        }
    }
    if let Some(c) = canon(&roots.app_data) {
        out.push(c);
    }
    out
}

/// True when `target` is inside a protected system folder. The NEXUS
/// workspace lives inside app-data, so it is checked before this rule.
fn in_system_folder(target: &Path, roots: &PathRoots) -> bool {
    let Some(workspace) = canon(&roots.workspace) else {
        return false;
    };
    if target.starts_with(&workspace) {
        return false;
    }
    protected_roots(roots).iter().any(|p| target.starts_with(p))
}

/// Resolve a target that may not exist yet: canonicalize the deepest existing
/// ancestor, then append the remaining names.
fn resolve_for_creation(path: &Path) -> Result<PathBuf, String> {
    if path.exists() {
        let c = canon(path).ok_or_else(|| format!("Cannot resolve {}.", path.display()))?;
        return Ok(c);
    }
    let mut tail: Vec<OsString> = Vec::new();
    let mut cur = path.to_path_buf();
    loop {
        let Some(name) = cur.file_name().map(|n| n.to_os_string()) else {
            return Err(format!("Cannot resolve {}.", path.display()));
        };
        tail.push(name);
        if !cur.pop() {
            return Err(format!("Cannot resolve {}.", path.display()));
        }
        if cur.exists() {
            let mut base = canon(&cur).ok_or_else(|| format!("Cannot resolve {}.", cur.display()))?;
            if !base.is_dir() {
                return Err(format!("Not a folder: {}", base.display()));
            }
            for name in tail.iter().rev() {
                base.push(name);
            }
            return Ok(base);
        }
    }
}

fn is_inside_any(target: &Path, folders: &[PathBuf]) -> bool {
    folders
        .iter()
        .filter_map(|p| canon(p))
        .any(|root| target.starts_with(&root))
}

/// Validate a path for reading. Returns the canonical path.
pub fn validate_read(raw: &str, roots: &PathRoots) -> Result<PathBuf, String> {
    let path = prepare(raw, roots)?;
    if !path.exists() {
        return Err(format!("This path does not exist: {}", path.display()));
    }
    let target = canon(&path).ok_or_else(|| format!("Cannot resolve {}.", path.display()))?;
    if !is_inside_any(&target, &roots.read_roots()) {
        return Err(format!(
            "NEXUS can read only inside Desktop, Documents, Downloads, Pictures, Videos, Music and its workspace. Blocked: {}",
            target.display()
        ));
    }
    Ok(target)
}

/// Validate a path for creating or changing a file. Returns the resolved
/// target path (parents may not exist yet; the caller creates them).
pub fn validate_write(raw: &str, roots: &PathRoots) -> Result<PathBuf, String> {
    let path = prepare(raw, roots)?;
    let target = resolve_for_creation(&path)?;
    if target.is_dir() {
        return Err(format!("This path is a folder, not a file: {}", target.display()));
    }
    // Windows drops trailing dots/spaces and treats ':' as a stream, so "run.exe." would create run.exe.
    let name = target.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    if cfg!(windows) && (name.ends_with(['.', ' ']) || name.contains(':')) {
        return Err(format!("This file name is not allowed on Windows: {name}"));
    }
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    if BLOCKED_WRITE_EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!(
            "NEXUS does not create or change executable files (.{ext}). Use a text file type instead."
        ));
    }
    if in_system_folder(&target, roots) {
        return Err(format!("This is a protected system location: {}", target.display()));
    }
    if !is_inside_any(&target, &roots.write_roots()) {
        return Err(format!(
            "NEXUS can write only inside Desktop, Documents, Downloads and its workspace. Blocked: {}",
            target.display()
        ));
    }
    Ok(target)
}

/// Validate a path for deletion. Deleting always also needs an explicit user
/// confirmation; this check enforces the location rules.
pub fn validate_delete(raw: &str, roots: &PathRoots) -> Result<PathBuf, String> {
    let path = prepare(raw, roots)?;
    if !path.exists() {
        return Err(format!("This path does not exist: {}", path.display()));
    }
    let target = canon(&path).ok_or_else(|| format!("Cannot resolve {}.", path.display()))?;
    if in_system_folder(&target, roots) {
        return Err(format!("This is a protected system location: {}", target.display()));
    }
    let write_roots: Vec<PathBuf> = roots.write_roots().iter().filter_map(|p| canon(p)).collect();
    if write_roots.iter().any(|r| r == &target) {
        return Err(
            "NEXUS will not delete a top-level folder such as Desktop, Documents, Downloads or its workspace."
                .to_string(),
        );
    }
    if !write_roots.iter().any(|r| target.starts_with(r)) {
        return Err(format!(
            "NEXUS can delete only inside Desktop, Documents, Downloads and its workspace. Blocked: {}",
            target.display()
        ));
    }
    Ok(target)
}
