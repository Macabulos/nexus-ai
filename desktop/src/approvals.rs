//! Turns engine approval requests into UI dialogs.
//!
//! The engine calls `ApprovalHandler::request` and waits. This handler emits
//! `ApprovalRequested` to the UI and waits on a oneshot channel until the
//! `respond_approval` command (or a cancel / emergency stop) answers it.

use async_trait::async_trait;
use nexus_core::{AgentEvent, ApprovalDecision, ApprovalHandler, ApprovalRequest, EventBus};
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub struct UiApprovalHandler {
    events: EventBus,
    waiters: Mutex<HashMap<String, oneshot::Sender<ApprovalDecision>>>,
}

impl UiApprovalHandler {
    pub fn new(events: EventBus) -> Self {
        Self {
            events,
            waiters: Mutex::new(HashMap::new()),
        }
    }

    /// Answer a pending request. Returns false when it was already answered.
    pub fn respond(&self, id: &str, decision: ApprovalDecision) -> bool {
        let sender = self.waiters.lock().ok().and_then(|mut map| map.remove(id));
        match sender {
            Some(tx) => {
                let _ = tx.send(decision);
                true
            }
            None => false,
        }
    }

    /// Deny every pending request (used by task cancel and emergency stop).
    pub fn cancel_all(&self) {
        let drained: Vec<(String, oneshot::Sender<ApprovalDecision>)> = match self.waiters.lock() {
            Ok(mut map) => map.drain().collect(),
            Err(poisoned) => poisoned.into_inner().drain().collect(),
        };
        for (id, tx) in drained {
            let _ = tx.send(ApprovalDecision::Deny);
            self.events.emit(AgentEvent::ApprovalResolved {
                id,
                decision: "cancelled".to_string(),
            });
        }
    }
}

#[async_trait]
impl ApprovalHandler for UiApprovalHandler {
    async fn request(&self, request: &ApprovalRequest, cancel: &CancellationToken) -> ApprovalDecision {
        let (tx, rx) = oneshot::channel();
        match self.waiters.lock() {
            Ok(mut map) => {
                map.insert(request.id.clone(), tx);
            }
            Err(_) => return ApprovalDecision::Deny,
        }
        self.events.emit(AgentEvent::ApprovalRequested {
            request: request.clone(),
        });
        tokio::select! {
            answer = rx => match answer {
                Ok(decision) => decision,
                Err(_) => {
                    // Answered by cancel_all (task cancel or emergency stop).
                    self.events.emit(AgentEvent::ApprovalResolved {
                        id: request.id.clone(),
                        decision: "cancelled".to_string(),
                    });
                    ApprovalDecision::Deny
                }
            },
            _ = cancel.cancelled() => {
                if let Ok(mut map) = self.waiters.lock() {
                    map.remove(&request.id);
                }
                self.events.emit(AgentEvent::ApprovalResolved {
                    id: request.id.clone(),
                    decision: "cancelled".to_string(),
                });
                ApprovalDecision::Deny
            }
        }
    }
}
