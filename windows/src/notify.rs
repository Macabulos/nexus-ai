//! Windows toast notifications.
//!
//! Windows 10/11 do not need a registered app for toasts: PowerShell can show
//! one with the built-in ToastNotificationManager. The script is passed with
//! `-EncodedCommand` and all text is XML-escaped, so user text cannot inject
//! script.

use crate::{WinError, WinResult};
#[cfg(windows)]
use base64::Engine as _;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn xml_escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&apos;".to_string(),
            other => other.to_string(),
        })
        .collect()
}

/// Show a system notification. Returns an error when the toast could not be shown.
#[cfg(windows)]
pub fn notify(title: &str, body: &str) -> WinResult<()> {
    let title = xml_escape(title.trim().chars().take(64).collect::<String>().as_str());
    let body = xml_escape(body.trim().chars().take(200).collect::<String>().as_str());

    // Encode the PowerShell script as UTF-16LE base64 for -EncodedCommand.
    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; \
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument; \
$xml.LoadXml('<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>{body}</text></binding></visual></toast>'); \
$toast = New-Object Windows.UI.Notifications.ToastNotification $xml; \
$appId = '{{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}}\\WindowsPowerShell\\v1.0\\powershell.exe'; \
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($appId).Show($toast);"
    );
    let mut utf16 = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);

    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-EncodedCommand", &encoded])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| WinError::Failed(format!("Could not start PowerShell for the notification: {e}")))?;

    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                return Err(WinError::Failed(
                    "Windows did not show the notification. Check that notifications are enabled for PowerShell."
                        .to_string(),
                ));
            }
            Ok(None) => {
                if started.elapsed() > Duration::from_secs(8) {
                    let _ = child.kill();
                    return Err(WinError::Failed("The notification timed out.".to_string()));
                }
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(e) => return Err(WinError::Failed(format!("Notification failed: {e}"))),
        }
    }
}

/// Show a desktop notification through `notify-send` (arguments are passed directly, never via a shell).
#[cfg(not(windows))]
pub fn notify(title: &str, body: &str) -> WinResult<()> {
    let title: String = title.trim().chars().take(64).collect();
    let body: String = body.trim().chars().take(200).collect();
    let status = Command::new("notify-send")
        .arg("--app-name=NEXUS AI")
        .arg("--")
        .arg(&title)
        .arg(&body)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| WinError::Failed(format!("Could not run notify-send (install libnotify-bin): {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(WinError::Failed("The desktop did not show the notification.".to_string()))
    }
}
