//! Process listing and launching through the Win32 tool-help API.

use crate::WinResult;
use serde::{Deserialize, Serialize};
use std::path::Path;
#[cfg(windows)]
use std::mem::size_of;
#[cfg(windows)]
use windows::Win32::Foundation::CloseHandle;
#[cfg(windows)]
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
}

#[cfg(windows)]
fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// List running processes (name, pid, parent pid).
#[cfg(windows)]
pub fn list_processes() -> WinResult<Vec<ProcessInfo>> {
    let mut out = Vec::new();
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)? };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    while more {
        out.push(ProcessInfo {
            pid: entry.th32ProcessID,
            parent_pid: entry.th32ParentProcessID,
            name: wide_to_string(&entry.szExeFile),
        });
        more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }
    let _ = unsafe { CloseHandle(snapshot) };
    Ok(out)
}

/// List running processes from `/proc` (name, pid, parent pid).
#[cfg(not(windows))]
pub fn list_processes() -> WinResult<Vec<ProcessInfo>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir("/proc")?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        // /proc/<pid>/stat is "pid (comm) state ppid ..."; comm may contain spaces and parentheses.
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else {
            continue;
        };
        let parent_pid = stat[close + 1..].split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
        out.push(ProcessInfo { pid, parent_pid, name: stat[open + 1..close].to_string() });
    }
    Ok(out)
}

/// True when a process with this image name (for example "notepad.exe") is running.
pub fn process_running(exe_name: &str) -> bool {
    let wanted = exe_name.to_lowercase();
    list_processes()
        .map(|list| list.iter().any(|p| p.name.to_lowercase() == wanted))
        .unwrap_or(false)
}

/// Start a program with an argument list. Arguments are passed directly to
/// `CreateProcess` (never through a shell).
pub fn launch_process(exe: &Path, args: &[String]) -> WinResult<u32> {
    let mut command = std::process::Command::new(exe);
    command.args(args).stdin(std::process::Stdio::null());
    let child = command.spawn()?;
    Ok(child.id())
}
