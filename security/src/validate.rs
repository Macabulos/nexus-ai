//! Validation helpers for apps, URLs and process launches.

use std::path::Path;
use url::Url;

/// Executables that can run scripts or arbitrary code. NEXUS never starts
/// these on its own.
pub const BLOCKED_EXECUTABLES: &[&str] = &[
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "wscript.exe",
    "cscript.exe",
    "mshta.exe",
    "rundll32.exe",
    "regsvr32.exe",
    "reg.exe",
    "regedit.exe",
    "schtasks.exe",
    "wmic.exe",
    "certutil.exe",
    "bitsadmin.exe",
    "msiexec.exe",
    "installutil.exe",
    "msbuild.exe",
    "sc.exe",
    "net.exe",
    "net1.exe",
    "at.exe",
    "taskkill.exe",
    "shutdown.exe",
    "bcdedit.exe",
    "diskpart.exe",
];

/// Linux programs that can run scripts or arbitrary code, or change the system. NEXUS never starts these.
pub const BLOCKED_EXECUTABLES_LINUX: &[&str] = &[
    "sh", "bash", "dash", "zsh", "fish", "ksh", "csh", "tcsh", "ash", "busybox", "sudo", "su", "doas", "pkexec",
    "env", "xargs", "nohup", "perl", "ruby", "node", "nodejs", "php", "lua", "awk", "gawk", "nc", "ncat", "netcat",
    "socat", "telnet", "ssh", "curl", "wget", "dd", "mkfs", "mount", "umount", "chmod", "chown", "rm", "kill",
    "killall", "pkill", "shutdown", "reboot", "poweroff", "halt", "systemctl", "crontab", "at",
];

/// Normalize an allowlist key: lowercase, single spaces, safe characters.
/// Returns an error when the key is empty or has unsafe characters.
pub fn normalize_app_key(name: &str) -> Result<String, String> {
    let cleaned: String = name.trim().to_lowercase().chars().filter(|c| *c != '\0').collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return Err("The app name is empty.".to_string());
    }
    if collapsed.len() > 60 {
        return Err("The app name is too long (60 characters at most).".to_string());
    }
    if !collapsed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '+'))
    {
        return Err("The app name has characters that are not allowed.".to_string());
    }
    Ok(collapsed)
}

/// True when a string has characters a command shell would interpret.
pub fn contains_shell_metachars(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '&' | '|' | ';' | '>' | '<' | '^' | '%' | '`' | '\n' | '\r' | '\0' | '(' | ')'))
}

/// Normalize a URL string. Only http and https are accepted.
pub fn sanitize_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim().trim_matches(['"', '\'', '<', '>']);
    if trimmed.is_empty() {
        return Err("The URL is empty.".to_string());
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let url = Url::parse(&with_scheme).map_err(|_| format!("This is not a valid URL: {trimmed}"))?;
    match url.scheme() {
        "http" | "https" => {}
        other => return Err(format!("Only http and https links are allowed (got {other}).")),
    }
    let Some(host) = url.host_str() else {
        return Err("The URL has no host name.".to_string());
    };
    if host.is_empty() || host.contains(' ') {
        return Err("The URL has no valid host name.".to_string());
    }
    Ok(url)
}

/// Validate a process launch requested by a tool. NEXUS passes arguments as a
/// list (never through a shell), but still blocks script hosts and checks all
/// arguments.
pub fn validate_process_launch(exe: &Path, args: &[String]) -> Result<(), String> {
    if !exe.is_absolute() {
        return Err("The program path must be an absolute path.".to_string());
    }
    if !exe.exists() {
        return Err(format!("The program does not exist: {}", exe.display()));
    }
    #[cfg(windows)]
    {
        let ext = exe
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();
        if ext != "exe" {
            return Err(format!("Only .exe programs can be started (got .{ext})."));
        }
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        if !exe.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false) {
            return Err(format!("Only executable program files can be started: {}", exe.display()));
        }
    }
    let base = exe
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_lowercase())
        .unwrap_or_default();
    // Linux names have no ".exe", and interpreters carry version suffixes (python3.12).
    if BLOCKED_EXECUTABLES.contains(&base.as_str())
        || BLOCKED_EXECUTABLES_LINUX.contains(&base.as_str())
        || base.starts_with("python")
    {
        return Err(format!("NEXUS does not start script hosts or system tools such as {base}."));
    }
    if args.len() > 32 {
        return Err("Too many arguments (32 at most).".to_string());
    }
    for arg in args {
        if arg.len() > 2000 {
            return Err("An argument is too long.".to_string());
        }
        if arg.contains('\0') || arg.contains('\n') || arg.contains('\r') {
            return Err("An argument has an invalid character.".to_string());
        }
    }
    Ok(())
}
