use serde::{Deserialize, Serialize};

/// Every capability the agent can request. Nothing runs without a permission
/// check first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    ScreenCapture,
    InputControl,
    AppControl,
    SystemInfo,
    Clipboard,
    FileRead,
    FileWrite,
    FileDelete,
    BrowserControl,
    Notifications,
    MemoryWrite,
    Voice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Medium,
    High,
}

impl Risk {
    pub fn as_str(&self) -> &'static str {
        match self {
            Risk::Low => "low",
            Risk::Medium => "medium",
            Risk::High => "high",
        }
    }
}

impl Permission {
    pub const ALL: [Permission; 12] = [
        Permission::ScreenCapture,
        Permission::InputControl,
        Permission::AppControl,
        Permission::SystemInfo,
        Permission::Clipboard,
        Permission::FileRead,
        Permission::FileWrite,
        Permission::FileDelete,
        Permission::BrowserControl,
        Permission::Notifications,
        Permission::MemoryWrite,
        Permission::Voice,
    ];

    /// Stable identifier used in the database, the UI and the audit log.
    pub fn key(&self) -> &'static str {
        match self {
            Permission::ScreenCapture => "screen_capture",
            Permission::InputControl => "input_control",
            Permission::AppControl => "app_control",
            Permission::SystemInfo => "system_info",
            Permission::Clipboard => "clipboard",
            Permission::FileRead => "file_read",
            Permission::FileWrite => "file_write",
            Permission::FileDelete => "file_delete",
            Permission::BrowserControl => "browser_control",
            Permission::Notifications => "notifications",
            Permission::MemoryWrite => "memory_write",
            Permission::Voice => "voice",
        }
    }

    pub fn from_key(key: &str) -> Option<Permission> {
        Permission::ALL.iter().copied().find(|p| p.key() == key)
    }

    /// Short title shown in approval prompts and in Settings > Security.
    pub fn title(&self) -> &'static str {
        match self {
            Permission::ScreenCapture => "View your screen",
            Permission::InputControl => "Control apps and read app controls",
            Permission::AppControl => "Open, focus and close apps",
            Permission::SystemInfo => "Read system and window info",
            Permission::Clipboard => "Read and change the clipboard",
            Permission::FileRead => "Read files",
            Permission::FileWrite => "Create and change files",
            Permission::FileDelete => "Delete files",
            Permission::BrowserControl => "Control the browser",
            Permission::Notifications => "Show notifications",
            Permission::MemoryWrite => "Remember preferences",
            Permission::Voice => "Use the microphone and speakers",
        }
    }

    /// One-sentence description of what the permission covers.
    pub fn description(&self) -> &'static str {
        match self {
            Permission::ScreenCapture => "Take screenshots and read text on the screen.",
            Permission::InputControl => "Move the mouse, click, type, press keys and read app controls.",
            Permission::AppControl => "Start apps from the allowlist and change app windows.",
            Permission::SystemInfo => "List open windows, running processes and system details.",
            Permission::Clipboard => "Copy text to the clipboard and read it.",
            Permission::FileRead => "List folders and read text files.",
            Permission::FileWrite => "Create folders, write text files and save downloads.",
            Permission::FileDelete => "Delete files and folders. Each delete needs a new confirmation.",
            Permission::BrowserControl => "Open sites, search, read pages, click and fill forms in the NEXUS browser.",
            Permission::Notifications => "Show Windows notifications.",
            Permission::MemoryWrite => "Save notes you ask NEXUS to remember.",
            Permission::Voice => "Listen with the microphone and speak with the speakers.",
        }
    }

    pub fn risk(&self) -> Risk {
        match self {
            Permission::SystemInfo | Permission::Notifications | Permission::MemoryWrite => Risk::Low,
            Permission::ScreenCapture | Permission::Clipboard | Permission::FileRead | Permission::Voice => {
                Risk::Medium
            }
            _ => Risk::High,
        }
    }
}

/// How NEXUS treats a permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Ask the user each time.
    Ask,
    /// Allow without asking.
    Always,
    /// Never allow.
    Denied,
}

impl PermissionMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            PermissionMode::Ask => "ask",
            PermissionMode::Always => "always",
            PermissionMode::Denied => "denied",
        }
    }

    pub fn parse(s: &str) -> PermissionMode {
        match s {
            "always" => PermissionMode::Always,
            "denied" => PermissionMode::Denied,
            _ => PermissionMode::Ask,
        }
    }
}

/// Result of a permission check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    /// The action can run now.
    Allowed,
    /// The user must approve the action first.
    NeedsApproval,
    /// The action is blocked and must not run.
    Blocked(String),
}
