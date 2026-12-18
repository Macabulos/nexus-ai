//! Security layer for NEXUS.
//!
//! Everything the agent can do is gated by a [`Permission`]. The
//! [`SecurityManager`] answers three questions for the task engine:
//! "is this allowed, does the user need to approve it, or is it blocked?".
//! It also owns the path policy, the app allowlist, the domain policy,
//! the audit log and the emergency stop flag.

pub mod manager;
pub mod paths;
pub mod permissions;
pub mod validate;

pub use manager::{SecurityManager, DEFAULT_APPS};
pub use paths::{expand_tokens, validate_delete, validate_read, validate_write, PathRoots};
pub use permissions::{Gate, Permission, PermissionMode, Risk};
pub use validate::{
    contains_shell_metachars, normalize_app_key, sanitize_url, validate_process_launch, BLOCKED_EXECUTABLES,
};
