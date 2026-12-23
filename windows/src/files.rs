//! Local file operations used by the file tools. Paths are checked by
//! `nexus-security` before they reach these functions.

use crate::{WinError, WinResult};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<String>,
}

pub fn list_dir(path: &Path, limit: usize) -> WinResult<Vec<FileEntry>> {
    if !path.is_dir() {
        return Err(WinError::NotFound(format!("This folder does not exist: {}", path.display())));
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(path)? {
        if out.len() >= limit {
            break;
        }
        let Ok(entry) = entry else { continue };
        let p = entry.path();
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let modified = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339());
        out.push(FileEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            path: p.to_string_lossy().to_string(),
            is_dir,
            size: meta.as_ref().map(|m| if is_dir { 0 } else { m.len() }).unwrap_or(0),
            modified,
        });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// Read a text file up to `max_bytes`. Returns `(text, truncated)`.
pub fn read_text(path: &Path, max_bytes: usize) -> WinResult<(String, bool)> {
    if !path.is_file() {
        return Err(WinError::NotFound(format!("This file does not exist: {}", path.display())));
    }
    let bytes = std::fs::read(path)?;
    let truncated = bytes.len() > max_bytes;
    let slice = if truncated { &bytes[..max_bytes] } else { &bytes[..] };
    let text = String::from_utf8_lossy(slice).to_string();
    Ok((text, truncated))
}

/// Write (or append) text, creating parent folders inside the allowed roots.
pub fn write_text(path: &Path, content: &str, append: bool) -> WinResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if append {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        file.write_all(content.as_bytes())?;
    } else {
        std::fs::write(path, content.as_bytes())?;
    }
    Ok(())
}

pub fn create_dir(path: &Path) -> WinResult<()> {
    std::fs::create_dir_all(path)?;
    Ok(())
}

pub fn delete_path(path: &Path) -> WinResult<()> {
    if !path.exists() {
        return Err(WinError::NotFound(format!("This path does not exist: {}", path.display())));
    }
    if path.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn search_walk(
    dir: &Path,
    pattern: &str,
    has_wildcard: bool,
    depth: usize,
    max_depth: usize,
    max_results: usize,
    out: &mut Vec<String>,
) {
    if depth > max_depth || out.len() >= max_results {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry in entries {
        if out.len() >= max_results {
            break;
        }
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let matched = if has_wildcard {
            wildcard_match(pattern, &name)
        } else {
            name.to_lowercase().contains(&pattern.to_lowercase())
        };
        if matched {
            out.push(path.to_string_lossy().to_string());
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir && !name.starts_with('.') {
            subdirs.push(path);
        }
    }
    for sub in subdirs {
        if out.len() >= max_results {
            break;
        }
        search_walk(&sub, pattern, has_wildcard, depth + 1, max_depth, max_results, out);
    }
}

/// Find files by name (substring, or wildcard with `*` and `?`).
pub fn search_files(
    root: &Path,
    pattern: &str,
    max_results: usize,
    max_depth: usize,
) -> WinResult<Vec<String>> {
    if pattern.trim().is_empty() {
        return Err(WinError::Failed("The search pattern is empty.".to_string()));
    }
    if !root.is_dir() {
        return Err(WinError::NotFound(format!("This folder does not exist: {}", root.display())));
    }
    let has_wildcard = pattern.contains('*') || pattern.contains('?');
    let mut out = Vec::new();
    search_walk(root, pattern.trim(), has_wildcard, 0, max_depth, max_results, &mut out);
    Ok(out)
}

/// Open a folder in File Explorer.
#[cfg(windows)]
pub fn open_folder(path: &Path) -> WinResult<()> {
    if !path.exists() {
        return Err(WinError::NotFound(format!("This folder does not exist: {}", path.display())));
    }
    let explorer = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("explorer.exe");
    std::process::Command::new(if explorer.is_file() { explorer } else { PathBuf::from("explorer.exe") })
        .arg(path)
        .spawn()?;
    Ok(())
}

/// Open a URL, file or folder with the default Windows handler.
#[cfg(windows)]
pub fn open_with_default(target: &str) -> WinResult<()> {
    // Not explorer.exe: it does not open links that contain "?" and "&".
    let rundll32 = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join(r"System32\rundll32.exe");
    std::process::Command::new(rundll32)
        .args(["url.dll,FileProtocolHandler", target])
        .spawn()?;
    Ok(())
}

/// Open a folder in the default file manager.
#[cfg(not(windows))]
pub fn open_folder(path: &Path) -> WinResult<()> {
    if !path.exists() {
        return Err(WinError::NotFound(format!("This folder does not exist: {}", path.display())));
    }
    xdg_open(path.as_os_str())
}

/// Open a URL, file or folder with the default handler (`xdg-open`).
#[cfg(not(windows))]
pub fn open_with_default(target: &str) -> WinResult<()> {
    xdg_open(std::ffi::OsStr::new(target))
}

#[cfg(not(windows))]
fn xdg_open(target: &std::ffi::OsStr) -> WinResult<()> {
    std::process::Command::new("xdg-open")
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| WinError::Failed(format!("Could not run xdg-open: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matching() {
        assert!(wildcard_match("*.txt", "notes.txt"));
        assert!(wildcard_match("note?.txt", "notes.txt"));
        assert!(!wildcard_match("*.txt", "notes.md"));
        assert!(wildcard_match("report*", "Report-2026.pdf"));
        assert!(wildcard_match("*", "anything"));
        assert!(wildcard_match("a*b*c", "aXXbYYc"));
    }

    #[test]
    fn list_read_write_delete_roundtrip() {
        let dir = std::env::temp_dir().join(format!("nexus-win-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("sub").join("note.txt");
        write_text(&file, "hello", false).unwrap();
        write_text(&file, " world", true).unwrap();
        let (text, truncated) = read_text(&file, 100).unwrap();
        assert_eq!(text, "hello world");
        assert!(!truncated);
        let (short, truncated) = read_text(&file, 5).unwrap();
        assert_eq!(short, "hello");
        assert!(truncated);

        let entries = list_dir(&dir, 50).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].name, "sub");

        let hits = search_files(&dir, "*.txt", 10, 3).unwrap();
        assert_eq!(hits.len(), 1);
        let hits = search_files(&dir, "NOTE", 10, 3).unwrap();
        assert_eq!(hits.len(), 1);

        delete_path(&file).unwrap();
        assert!(!file.exists());
        delete_path(&dir.join("sub")).unwrap();
        assert!(!dir.join("sub").exists());
        delete_path(&dir).unwrap();
        assert!(!dir.exists());
        assert!(delete_path(&file).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
