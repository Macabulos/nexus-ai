//! Events sent from the task engine to the desktop UI.

use crate::approval::ApprovalRequest;
use crate::plan::PlanStep;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TurnStarted {
        turn_id: String,
        conversation_id: String,
        instruction: String,
    },
    /// `phase`: understanding | planning | executing | verifying | recovering | reporting | idle | listening | speaking
    Status {
        phase: String,
        message: String,
    },
    PlanCreated {
        task_id: String,
        goal: String,
        steps: Vec<PlanStep>,
        source: String,
        notes: Vec<String>,
        reply: Option<String>,
    },
    StepUpdated {
        task_id: String,
        index: usize,
        step: PlanStep,
        status: String,
        summary: Option<String>,
        error: Option<String>,
        verified: Option<bool>,
        attempts: u32,
    },
    ApprovalRequested {
        request: ApprovalRequest,
    },
    ApprovalResolved {
        id: String,
        decision: String,
    },
    AssistantMessage {
        turn_id: String,
        conversation_id: String,
        message_id: i64,
        content: String,
        task_id: Option<String>,
        status: String,
        verified: Option<bool>,
    },
    TaskFinished {
        task_id: String,
        conversation_id: String,
        status: String,
        summary: String,
        verified: Option<bool>,
        steps_ok: usize,
        steps_failed: usize,
    },
    Screenshot {
        task_id: Option<String>,
        source: String,
        data_url: String,
        width: u32,
        height: u32,
        saved_path: Option<String>,
    },
    /// `state`: idle | listening | speaking
    VoiceState {
        state: String,
    },
    Transcript {
        text: String,
        #[serde(rename = "final")]
        is_final: bool,
    },
    Audit {
        action: String,
        target: Option<String>,
        outcome: String,
        detail: Option<String>,
    },
    EmergencyStop {
        active: bool,
        reason: Option<String>,
    },
    Info {
        message: String,
    },
    Error {
        message: String,
    },
}

/// Fan-out event bus. Subscribers that lag behind miss old events; the UI
/// reloads state from the database on start, so that is safe.
#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<AgentEvent>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(1024);
        Self { tx }
    }

    /// Send an event. Returns the number of receivers that got it.
    pub fn emit(&self, event: AgentEvent) -> usize {
        self.tx.send(event).unwrap_or(0)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AgentEvent> {
        self.tx.subscribe()
    }
}
