//! System information: OS version, memory, screens, uptime.

use crate::WinResult;
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::mem::size_of;
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CMONITORS, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemInfo {
    pub os_name: String,
    pub os_version: String,
    pub os_build: String,
    pub computer_name: String,
    pub user_name: String,
    pub cpu_count: usize,
    pub total_memory_mb: u64,
    pub free_memory_mb: u64,
    pub uptime_secs: u64,
    pub virtual_screen: ScreenRect,
    pub monitor_count: i32,
    pub local_time: String,
    pub time_zone: String,
}

#[cfg(windows)]
fn reg_string(path: &str, name: &str) -> Option<String> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(path).ok()?;
    key.get_value::<String, _>(name).ok()
}

#[cfg(windows)]
fn os_details() -> (String, String, String) {
    let path = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let product = reg_string(path, "ProductName").unwrap_or_else(|| "Windows".to_string());
    let build = reg_string(path, "CurrentBuildNumber").unwrap_or_default();
    let display = reg_string(path, "DisplayVersion")
        .or_else(|| reg_string(path, "ReleaseId"))
        .unwrap_or_default();
    let ubr = reg_string(path, "UBR").map(|u| format!(".{u}")).unwrap_or_default();
    let build_num: u32 = build.parse().unwrap_or(0);
    // Windows 11 keeps "Windows 10" in ProductName for compatibility.
    let name = if build_num >= 22000 {
        "Windows 11".to_string()
    } else if product.starts_with("Windows 10") {
        "Windows 10".to_string()
    } else {
        product
    };
    let version = if display.is_empty() { "unknown".to_string() } else { display };
    let build_full = if build.is_empty() { "unknown".to_string() } else { format!("{build}{ubr}") };
    (name, version, build_full)
}

/// Read system details for the system_info tool.
#[cfg(windows)]
pub fn system_info() -> WinResult<SystemInfo> {
    let (os_name, os_version, os_build) = os_details();
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut mem)? };
    let (virtual_screen, monitor_count) = unsafe {
        (
            ScreenRect {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            },
            GetSystemMetrics(SM_CMONITORS),
        )
    };
    let now = chrono::Local::now();
    Ok(SystemInfo {
        os_name,
        os_version,
        os_build,
        computer_name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown".to_string()),
        user_name: std::env::var("USERNAME").unwrap_or_else(|_| "unknown".to_string()),
        cpu_count: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        total_memory_mb: mem.ullTotalPhys / (1024 * 1024),
        free_memory_mb: mem.ullAvailPhys / (1024 * 1024),
        uptime_secs: unsafe { GetTickCount64() } / 1000,
        virtual_screen,
        monitor_count,
        local_time: now.format("%Y-%m-%d %H:%M:%S").to_string(),
        time_zone: now.format("%Z").to_string(),
    })
}

/// Value of `key` in a `KEY=value` / `Key:   value kB` style file.
#[cfg(not(windows))]
fn file_value(path: &str, key: &str, sep: char) -> Option<String> {
    std::fs::read_to_string(path).ok()?.lines().find_map(|line| {
        let (k, v) = line.split_once(sep)?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
    })
}

#[cfg(not(windows))]
fn meminfo_mb(key: &str) -> u64 {
    file_value("/proc/meminfo", key, ':')
        .and_then(|v| v.split_whitespace().next().and_then(|n| n.parse::<u64>().ok()))
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

/// Read system details for the system_info tool (Linux: /etc/os-release and /proc).
/// The screen size is not read on Linux and is reported as 0x0.
#[cfg(not(windows))]
pub fn system_info() -> WinResult<SystemInfo> {
    let now = chrono::Local::now();
    let uptime_secs = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .map(|v| v as u64)
        .unwrap_or(0);
    Ok(SystemInfo {
        os_name: file_value("/etc/os-release", "NAME", '=').unwrap_or_else(|| "Linux".to_string()),
        os_version: file_value("/etc/os-release", "VERSION_ID", '=').unwrap_or_else(|| "unknown".to_string()),
        os_build: std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "unknown".to_string()),
        computer_name: std::fs::read_to_string("/etc/hostname")
            .map(|s| s.trim().to_string())
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "unknown".to_string()),
        user_name: std::env::var("USER").unwrap_or_else(|_| "unknown".to_string()),
        cpu_count: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        total_memory_mb: meminfo_mb("MemTotal"),
        free_memory_mb: meminfo_mb("MemAvailable"),
        uptime_secs,
        virtual_screen: ScreenRect { x: 0, y: 0, width: 0, height: 0 },
        monitor_count: 0,
        local_time: now.format("%Y-%m-%d %H:%M:%S").to_string(),
        time_zone: now.format("%Z").to_string(),
    })
}

#[cfg(all(test, not(windows)))]
mod linux_tests {
    use super::*;

    #[test]
    fn reads_real_system_info_on_linux() {
        let info = system_info().unwrap();
        assert!(!info.os_name.is_empty());
        assert!(info.cpu_count >= 1);
        assert!(info.total_memory_mb > 100);
        assert!(!info.local_time.is_empty());
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn reads_real_system_info() {
        let info = system_info().unwrap();
        assert!(info.os_name.starts_with("Windows"), "{}", info.os_name);
        assert!(!info.os_build.is_empty());
        assert!(info.cpu_count >= 1);
        assert!(info.total_memory_mb > 100);
        assert!(info.virtual_screen.width > 0 && info.virtual_screen.height > 0);
        assert!(info.monitor_count >= 1);
        assert!(!info.local_time.is_empty());
    }
}
