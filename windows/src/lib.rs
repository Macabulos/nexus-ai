//! Windows integration for NEXUS: app resolution, process list, file
//! explorer operations, notifications and system information.
//!
//! This crate does not enforce security policy by itself. Tools check the
//! allowlist and path policy in `nexus-security` before they call in here.

pub mod apps;
pub mod files;
pub mod notify;
pub mod processes;
pub mod system;

pub use apps::{browser_executable, is_known_app, resolve_app, AppTarget};
pub use notify::notify;
pub use processes::{launch_process, list_processes, process_running, ProcessInfo};
pub use system::{system_info, ScreenRect, SystemInfo};

#[derive(Debug, thiserror::Error)]
pub enum WinError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    NotAllowed(String),
    #[error("{0}")]
    Failed(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[cfg(windows)]
    #[error("Windows error: {0}")]
    Windows(#[from] windows::core::Error),
}

pub type WinResult<T> = Result<T, WinError>;
