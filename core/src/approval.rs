//! Approval requests: the engine asks, a handler answers.
//!
//! The desktop app uses a UI handler that shows a dialog and waits for the
//! user. Tests use the automatic handlers below.

use async_trait::async_trait;
use nexus_security::Permission;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKind {
    /// A permission the user must grant.
    Permission,
    /// A final check before a sensitive action (delete, close, submit, save).
    Confirmation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub kind: ApprovalKind,
    pub permission: Option<Permission>,
    pub title: String,
    pub detail: String,
    pub tool: Option<String>,
    pub args_preview: Option<String>,
    /// True when "Always allow" is offered (permission requests only).
    pub can_remember: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    AllowOnce,
    AllowAlways,
    Deny,
    Timeout,
}

impl ApprovalDecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            ApprovalDecision::AllowOnce => "allow_once",
            ApprovalDecision::AllowAlways => "allow_always",
            ApprovalDecision::Deny => "deny",
            ApprovalDecision::Timeout => "timeout",
        }
    }
}

/// Answers approval requests. Implementations wait for the user.
#[async_trait]
pub trait ApprovalHandler: Send + Sync {
    async fn request(&self, request: &ApprovalRequest, cancel: &CancellationToken) -> ApprovalDecision;
}

/// Approves everything. Used for trusted demo runs and tests, never in the UI.
pub struct AutoApprove;

#[async_trait]
impl ApprovalHandler for AutoApprove {
    async fn request(&self, _request: &ApprovalRequest, _cancel: &CancellationToken) -> ApprovalDecision {
        ApprovalDecision::AllowOnce
    }
}

/// Denies everything. Used in security tests.
pub struct AutoDeny;

#[async_trait]
impl ApprovalHandler for AutoDeny {
    async fn request(&self, _request: &ApprovalRequest, _cancel: &CancellationToken) -> ApprovalDecision {
        ApprovalDecision::Deny
    }
}

/// Test handler that answers from a script and records every request.
pub struct ScriptedApprover {
    decisions: Mutex<VecDeque<ApprovalDecision>>,
    requests: Mutex<Vec<ApprovalRequest>>,
}

impl ScriptedApprover {
    pub fn new(decisions: impl IntoIterator<Item = ApprovalDecision>) -> Self {
        Self {
            decisions: Mutex::new(decisions.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
        }
    }

    /// Default decision when the script runs out.
    pub fn requests(&self) -> Vec<ApprovalRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait]
impl ApprovalHandler for ScriptedApprover {
    async fn request(&self, request: &ApprovalRequest, _cancel: &CancellationToken) -> ApprovalDecision {
        self.requests.lock().unwrap().push(request.clone());
        self.decisions
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(ApprovalDecision::Deny)
    }
}
